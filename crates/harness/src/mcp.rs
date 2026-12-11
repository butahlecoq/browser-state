//! A minimal MCP server over stdio.
//!
//! The server implements `initialize`, `ping`, `tools/list`, and `tools/call`.
//! Protocol messages go to stdout; diagnostics go to stderr. The tool surface
//! names only canonical state operations, never a site or a selector.

use std::io::{BufRead, Write};

use serde_json::{Value, json};
use thiserror::Error;

use adapter_api::EvalWorld;
use state_core::projection::FactSet;
use state_engine::action::ActionOperation;

use crate::session::{
    ActRequest, BatchItemRequest, BrowserSession, ObservedState, PlanStep, PlanView, SessionError,
    UrlMatch, WaitRequest,
};
use crate::surface::{DEFAULT_CAP, DEFAULT_EXPAND_CAP, MAX_OBSERVE_CAP};

/// The stdio server could not start or read its input.
#[derive(Debug, Error)]
pub enum ServerError {
    /// The browser session could not start.
    #[error(transparent)]
    Session(#[from] SessionError),
    /// Standard input or output failed.
    #[error("stdio failure: {0}")]
    Io(#[from] std::io::Error),
}

/// Owns one browser session and answers MCP requests.
pub struct ToolServer {
    session: BrowserSession,
}

impl ToolServer {
    /// Wraps an existing session.
    #[must_use]
    pub const fn new(session: BrowserSession) -> Self {
        Self { session }
    }

    /// Launches headless Chromium and wraps it with the full fact set.
    pub fn launch() -> Result<Self, SessionError> {
        Self::launch_with_fact_set(FactSet::Full)
    }

    /// Launches headless Chromium and delivers the selected fact set.
    pub fn launch_with_fact_set(fact_set: FactSet) -> Result<Self, SessionError> {
        let mut session = BrowserSession::launch()?;
        session.set_fact_set(fact_set);
        Ok(Self::new(session))
    }

    /// Runs the newline-delimited JSON loop until standard input closes.
    pub fn run_stdio(&mut self) -> Result<(), ServerError> {
        let stdin = std::io::stdin();
        let stdout = std::io::stdout();
        self.serve(stdin.lock(), stdout.lock())
    }

    /// Serves one input stream. Used by the stdio loop and by tests.
    pub fn serve<R: BufRead, W: Write>(
        &mut self,
        input: R,
        mut output: W,
    ) -> Result<(), ServerError> {
        for line in input.lines() {
            let line = line?;
            if line.trim().is_empty() {
                continue;
            }
            let response = match serde_json::from_str::<Value>(&line) {
                Ok(request) => self.handle(&request),
                Err(error) => Some(json!({
                    "jsonrpc": "2.0",
                    "id": Value::Null,
                    "error": { "code": -32700, "message": error.to_string() },
                })),
            };
            if let Some(response) = response {
                writeln!(output, "{response}")?;
                output.flush()?;
            }
        }
        Ok(())
    }

    /// Handles one JSON-RPC request. Notifications produce no response.
    pub fn handle(&mut self, request: &Value) -> Option<Value> {
        let id = request.get("id").cloned();
        let method = request.get("method").and_then(Value::as_str);
        let Some(method) = method else {
            return id.map(|id| error(&id, -32600, "invalid request"));
        };
        let result = match method {
            "initialize" => Some(initialize(request)),
            "ping" => Some(json!({})),
            "tools/list" => Some(json!({ "tools": tool_definitions() })),
            "tools/call" => Some(self.call(request)),
            "notifications/initialized" | "notifications/cancelled" => None,
            _ => {
                return id.map(|id| error(&id, -32601, format!("unknown method {method}")));
            }
        };
        result.and_then(|result| id.map(|id| success(&id, &result)))
    }

    fn call(&mut self, request: &Value) -> Value {
        let params = request.get("params").cloned().unwrap_or(Value::Null);
        let Some(name) = params.get("name").and_then(Value::as_str) else {
            return tool_error("missing tool name");
        };
        let arguments = params
            .get("arguments")
            .cloned()
            .unwrap_or_else(|| json!({}));
        match self.call_tool(name, &arguments) {
            Ok(value) => json!({
                "content": [{ "type": "text", "text": value.to_string() }],
                "isError": false,
            }),
            Err(message) => tool_error(&message),
        }
    }

    fn attach_plan(&self, value: Value) -> Value {
        let Value::Object(mut fields) = value else {
            return value;
        };
        match self.session.plan_view() {
            Some(plan) => {
                fields.insert(
                    "plan".to_owned(),
                    serde_json::to_value(plan).unwrap_or(Value::Null),
                );
            }
            None => {
                fields.insert(
                    "plan_hint".to_owned(),
                    Value::String(
                        "For multi-page tasks, use state_plan set to keep a checklist that is repeated in every observation."
                            .to_owned(),
                    ),
                );
            }
        }
        Value::Object(fields)
    }

    fn render(
        &mut self,
        observed: &ObservedState,
        compact: bool,
        cap: usize,
    ) -> Result<Value, String> {
        if compact {
            let view = self
                .session
                .compact_view(observed, cap)
                .map_err(|error| session_error(&error))?;
            Ok(self.attach_plan(to_value(&view)?))
        } else {
            let view = self
                .session
                .full_view(observed, cap)
                .map_err(|error| session_error(&error))?;
            Ok(self.attach_plan(to_value(&view)?))
        }
    }

    #[allow(
        clippy::too_many_lines,
        reason = "the MCP tool dispatch is one explicit table"
    )]
    fn call_tool(&mut self, name: &str, arguments: &Value) -> Result<Value, String> {
        match name {
            "state_navigate" => {
                let url = required_string(arguments, "url")?;
                let cap = cap_argument(arguments, DEFAULT_CAP)?.min(MAX_OBSERVE_CAP);
                let compact = optional_bool(arguments, "compact")?.unwrap_or(false);
                let observed = self
                    .session
                    .navigate_state(&url)
                    .map_err(|error| session_error(&error))?;
                self.render(&observed, compact, cap)
            }
            "state_snapshot" => {
                let observed = self
                    .session
                    .observe_state()
                    .map_err(|error| session_error(&error))?;
                self.render(&observed, false, DEFAULT_CAP)
            }
            "state_observe" => {
                let cap = cap_argument(arguments, DEFAULT_CAP)?.min(MAX_OBSERVE_CAP);
                let refresh = optional_bool(arguments, "refresh")?.unwrap_or(true);
                let base_observation_id = optional_u64(arguments, "base_observation_id")?;
                let view = if refresh {
                    let (observed, delta) = self
                        .session
                        .observe_with_delta(base_observation_id)
                        .map_err(|error| session_error(&error))?;
                    let mut view = self
                        .session
                        .compact_view(&observed, cap)
                        .map_err(|error| session_error(&error))?;
                    view.delta = delta;
                    view
                } else {
                    let observed = self
                        .session
                        .stored_state()
                        .map_err(|error| session_error(&error))?;
                    self.session
                        .compact_view(&observed, cap)
                        .map_err(|error| session_error(&error))?
                };
                Ok(self.attach_plan(to_value(&view)?))
            }
            "state_scroll" => {
                let state_id = required_u64(arguments, "state_id")?;
                let action_id = optional_u32(arguments, "action_id")?;
                let entity_id = optional_u32(arguments, "entity_id")?;
                let delta_x = optional_f64(arguments, "delta_x")?.unwrap_or(0.0);
                let delta_y = optional_f64(arguments, "delta_y")?.unwrap_or(600.0);
                let cap = cap_argument(arguments, DEFAULT_CAP)?.min(MAX_OBSERVE_CAP);
                let compact = optional_bool(arguments, "compact")?.unwrap_or(false);
                let observed = if action_id.is_some() || entity_id.is_some() {
                    self.session
                        .scroll_to(state_id, action_id, entity_id)
                        .map_err(|error| session_error(&error))?
                } else {
                    self.session
                        .scroll(state_id, delta_x, delta_y)
                        .map_err(|error| session_error(&error))?
                };
                self.render(&observed, compact, cap)
            }
            "state_expand" => {
                let region = optional_u32(arguments, "region")?;
                let query = optional_string(arguments, "query")?;
                let cursor = optional_string(arguments, "cursor")?;
                let cap = cap_argument(arguments, DEFAULT_EXPAND_CAP)?;
                let view = self
                    .session
                    .expand(region, query.as_deref(), cursor.as_deref(), cap)
                    .map_err(|error| session_error(&error))?;
                Ok(self.attach_plan(to_value(&view)?))
            }
            "state_find" => {
                let role = optional_string(arguments, "role")?;
                let name = optional_string(arguments, "name")?;
                let region = optional_u32(arguments, "region")?;
                let action = optional_string(arguments, "action")?;
                let cap = cap_argument(arguments, DEFAULT_EXPAND_CAP)?.min(32);
                let view = self
                    .session
                    .find(
                        role.as_deref(),
                        name.as_deref(),
                        region,
                        action.as_deref(),
                        cap,
                    )
                    .map_err(|error| session_error(&error))?;
                Ok(self.attach_plan(to_value(&view)?))
            }
            "state_entities" => {
                let region = optional_u32(arguments, "region")?;
                let query = optional_string(arguments, "query")?;
                let entity_ids = optional_u32_array(arguments, "entity_ids")?;
                let include_fields = optional_bool(arguments, "include_fields")?.unwrap_or(false);
                let cap = cap_argument(arguments, DEFAULT_EXPAND_CAP)?;
                let view = self
                    .session
                    .entities(
                        region,
                        query.as_deref(),
                        entity_ids.as_deref(),
                        include_fields,
                        cap,
                    )
                    .map_err(|error| session_error(&error))?;
                Ok(self.attach_plan(to_value(&view)?))
            }
            "state_plan" => {
                let action = required_string(arguments, "action")?;
                match action.as_str() {
                    "set" => {
                        let items = plan_items(arguments)?;
                        let view = self
                            .session
                            .plan_set(items)
                            .map_err(|error| session_error(&error))?;
                        Ok(to_value(&view)?)
                    }
                    "update" => {
                        let id = required_u32(arguments, "id")?;
                        let status = required_string(arguments, "status")?;
                        let view = self
                            .session
                            .plan_update(id, &status)
                            .map_err(|error| session_error(&error))?;
                        Ok(to_value(&view)?)
                    }
                    "clear" => Ok(to_value(&self.session.plan_clear())?),
                    "show" => Ok(to_value(&self.session.plan_view().unwrap_or(PlanView {
                        items: Vec::new(),
                        remaining: 0,
                        complete: true,
                    }))?),
                    other => Err(format!("unknown plan action {other}")),
                }
            }
            "state_read" => {
                let entity_id = optional_u32(arguments, "entity_id")?;
                let entity_ids = optional_u32_array(arguments, "entity_ids")?;
                match (entity_id, entity_ids) {
                    (Some(entity_id), None) => {
                        let view = self
                            .session
                            .read(entity_id)
                            .map_err(|error| session_error(&error))?;
                        Ok(self.attach_plan(to_value(&view)?))
                    }
                    (None, Some(entity_ids))
                        if !entity_ids.is_empty() && entity_ids.len() <= 32 =>
                    {
                        let mut views = Vec::with_capacity(entity_ids.len());
                        for entity_id in entity_ids {
                            let view = self
                                .session
                                .read(entity_id)
                                .map_err(|error| session_error(&error))?;
                            views.push(to_value(&view)?);
                        }
                        Ok(self.attach_plan(json!({ "entities": views })))
                    }
                    _ => Err(
                        "state_read needs exactly one of entity_id or entity_ids (1..32)"
                            .to_owned(),
                    ),
                }
            }
            "state_eval" => {
                if let Some(fields) = arguments.as_object() {
                    for field in fields.keys() {
                        if ![
                            "state_id",
                            "expression",
                            "world",
                            "timeout_ms",
                            "observe",
                            "compact",
                            "cap",
                        ]
                        .contains(&field.as_str())
                        {
                            return Err(format!("unknown state_eval argument {field}"));
                        }
                    }
                }
                let state_id = required_u64(arguments, "state_id")?;
                let expression = required_string(arguments, "expression")?;
                let world = match optional_string(arguments, "world")?.as_deref() {
                    None | Some("isolated") => EvalWorld::Isolated,
                    Some("main") => EvalWorld::Main,
                    Some(other) => {
                        return Err(format!("world must be isolated or main, not {other}"));
                    }
                };
                let timeout_ms = optional_u64(arguments, "timeout_ms")?.unwrap_or(5_000);
                let observe = optional_bool(arguments, "observe")?.unwrap_or(false);
                let cap = cap_argument(arguments, DEFAULT_CAP)?.min(MAX_OBSERVE_CAP);
                let compact = optional_bool(arguments, "compact")?.unwrap_or(false);
                let result = self
                    .session
                    .eval(state_id, &expression, world, timeout_ms, observe)
                    .map_err(|error| session_error(&error))?;
                let next = match result.next.as_ref() {
                    Some(observed) => Some(self.render(observed, compact, cap)?),
                    None => None,
                };
                let mut value = to_value(&result)?;
                if let Value::Object(fields) = &mut value {
                    fields.insert("next".to_owned(), next.unwrap_or(Value::Null));
                }
                Ok(value)
            }
            "state_wait" => {
                if let Some(fields) = arguments.as_object() {
                    for field in fields.keys() {
                        if ![
                            "text",
                            "text_disappears",
                            "url",
                            "url_match",
                            "settle",
                            "timeout_ms",
                            "compact",
                            "cap",
                        ]
                        .contains(&field.as_str())
                        {
                            return Err(format!("unknown state_wait argument {field}"));
                        }
                    }
                }
                let text = optional_string(arguments, "text")?;
                let url = optional_string(arguments, "url")?;
                let url_match = match optional_string(arguments, "url_match")?.as_deref() {
                    None | Some("contains") => UrlMatch::Contains,
                    Some("regex") => UrlMatch::Regex,
                    Some(other) => {
                        return Err(format!("url_match must be contains or regex, not {other}"));
                    }
                };
                let request = WaitRequest {
                    text: text.as_deref(),
                    text_disappears: optional_bool(arguments, "text_disappears")?.unwrap_or(false),
                    url: url.as_deref(),
                    url_match,
                    settle: optional_bool(arguments, "settle")?.unwrap_or(false),
                    timeout_ms: optional_u64(arguments, "timeout_ms")?.unwrap_or(5_000),
                };
                let cap = cap_argument(arguments, DEFAULT_CAP)?.min(MAX_OBSERVE_CAP);
                let compact = optional_bool(arguments, "compact")?.unwrap_or(false);
                let result = self
                    .session
                    .wait_for(&request)
                    .map_err(|error| session_error(&error))?;
                let next = match result.next.as_ref() {
                    Some(observed) => Some(self.render(observed, compact, cap)?),
                    None => None,
                };
                let mut value = to_value(&result)?;
                if let Value::Object(fields) = &mut value {
                    fields.insert("next".to_owned(), next.unwrap_or(Value::Null));
                }
                Ok(value)
            }
            "state_act_batch" => {
                if let Some(fields) = arguments.as_object() {
                    for field in fields.keys() {
                        if !["state_id", "items", "compact", "cap"].contains(&field.as_str()) {
                            return Err(format!("unknown state_act_batch argument {field}"));
                        }
                    }
                }
                let state_id = required_u64(arguments, "state_id")?;
                let items = batch_items(arguments)?;
                let cap = cap_argument(arguments, DEFAULT_CAP)?.min(MAX_OBSERVE_CAP);
                let compact = optional_bool(arguments, "compact")?.unwrap_or(false);
                let result = self
                    .session
                    .act_batch(state_id, &items)
                    .map_err(|error| session_error(&error))?;
                let next = match result.next.as_ref() {
                    Some(observed) => Some(self.render(observed, compact, cap)?),
                    None => None,
                };
                let mut value = to_value(&result)?;
                if let Value::Object(fields) = &mut value {
                    fields.insert("next".to_owned(), next.unwrap_or(Value::Null));
                }
                Ok(value)
            }
            "state_run_plan" => {
                if let Some(fields) = arguments.as_object() {
                    for field in fields.keys() {
                        if field != "plan" {
                            return Err(format!("unknown state_run_plan argument {field}"));
                        }
                    }
                }
                let plan = arguments
                    .get("plan")
                    .cloned()
                    .ok_or_else(|| "state_run_plan needs a plan array".to_owned())?;
                let steps: Vec<PlanStep> = serde_json::from_value(plan)
                    .map_err(|error| format!("invalid plan: {error}"))?;
                let run = self.session.run_plan(&steps);
                Ok(to_value(&run)?)
            }
            "state_step" => {
                if let Some(fields) = arguments.as_object() {
                    for field in fields.keys() {
                        if ![
                            "state_id",
                            "step_id",
                            "action_id",
                            "operation",
                            "value",
                            "key",
                            "code",
                            "compact",
                            "cap",
                        ]
                        .contains(&field.as_str())
                        {
                            return Err(format!("unknown state_step argument {field}"));
                        }
                    }
                }
                let state_id = required_u64(arguments, "state_id")?;
                let step_id = required_u32(arguments, "step_id")?;
                let action_id = required_u32(arguments, "action_id")?;
                let plan = self.session.plan_view().ok_or_else(|| {
                    "state_step needs a plan; call state_plan set first".to_owned()
                })?;
                let expected = plan
                    .items
                    .iter()
                    .find(|item| item.id == step_id)
                    .ok_or_else(|| format!("unknown plan step {step_id}"))?
                    .expected
                    .clone();
                let request = ActRequest {
                    operation: match optional_string(arguments, "operation")?.as_deref() {
                        None | Some("default") => ActionOperation::Default,
                        Some("press") => ActionOperation::Press,
                        Some("type") => ActionOperation::Type,
                        Some(_) => {
                            return Err("operation must be default, press, or type".to_owned());
                        }
                    },
                    state_id,
                    action_id,
                    value: optional_string(arguments, "value")?,
                    key: optional_string(arguments, "key")?,
                    code: optional_string(arguments, "code")?,
                };
                let cap = cap_argument(arguments, DEFAULT_CAP)?.min(MAX_OBSERVE_CAP);
                let compact = optional_bool(arguments, "compact")?.unwrap_or(false);
                let result = self
                    .session
                    .act_with_delta(&request, None)
                    .map_err(|error| session_error(&error))?;
                let expected_observed = expected
                    .as_ref()
                    .map(|expected| self.session.page_matches(expected));
                let next = match result.next.as_ref() {
                    Some(observed) => Some(self.render(observed, compact, cap)?),
                    None => None,
                };
                let mut value = to_value(&result)?;
                if let Value::Object(fields) = &mut value {
                    fields.insert("next".to_owned(), next.unwrap_or(Value::Null));
                    fields.insert("step_id".to_owned(), json!(step_id));
                    fields.insert(
                        "expected_observed".to_owned(),
                        expected_observed.map_or(Value::Null, Value::Bool),
                    );
                }
                Ok(self.attach_plan(value))
            }
            "state_act" => {
                if let Some(fields) = arguments.as_object() {
                    for field in fields.keys() {
                        if ![
                            "state_id",
                            "action_id",
                            "operation",
                            "value",
                            "key",
                            "code",
                            "compact",
                            "cap",
                            "base_observation_id",
                        ]
                        .contains(&field.as_str())
                        {
                            return Err(format!("unknown state_act argument {field}"));
                        }
                    }
                }
                let state_id = required_u64(arguments, "state_id")?;
                let action_id = required_u32(arguments, "action_id")?;
                let base_observation_id = optional_u64(arguments, "base_observation_id")?;
                let request = ActRequest {
                    operation: match optional_string(arguments, "operation")?.as_deref() {
                        None | Some("default") => ActionOperation::Default,
                        Some("press") => ActionOperation::Press,
                        Some("type") => ActionOperation::Type,
                        Some(_) => {
                            return Err("operation must be default, press, or type".to_owned());
                        }
                    },
                    state_id,
                    action_id,
                    value: optional_string(arguments, "value")?,
                    key: optional_string(arguments, "key")?,
                    code: optional_string(arguments, "code")?,
                };
                let cap = cap_argument(arguments, DEFAULT_CAP)?.min(MAX_OBSERVE_CAP);
                let compact = optional_bool(arguments, "compact")?.unwrap_or(false);
                let result = self
                    .session
                    .act_with_delta(&request, base_observation_id)
                    .map_err(|error| session_error(&error))?;
                let next = match result.next.as_ref() {
                    Some(observed) => Some(self.render(observed, compact, cap)?),
                    None => None,
                };
                let mut value = to_value(&result)?;
                if let Value::Object(fields) = &mut value {
                    fields.insert("next".to_owned(), next.unwrap_or(Value::Null));
                }
                Ok(value)
            }
            _ => Err(format!("unknown tool {name}")),
        }
    }
}

#[must_use]
/// The tool definitions advertised by `tools/list`.
#[allow(
    clippy::too_many_lines,
    reason = "the MCP catalog is one explicit table"
)]
pub fn tool_definitions() -> Vec<Value> {
    vec![
        json!({
            "name": "state_navigate",
            "description": "Navigate the page target, wait for the document, and return the captured state. Set compact=true for the bounded structural view (default 24, max 32 actions); use state_expand for more.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "url": { "type": "string" },
                    "compact": { "type": "boolean" },
                    "cap": { "type": "integer", "minimum": 1, "maximum": 300 }
                },
                "required": ["url"],
                "additionalProperties": false
            }
        }),
        json!({
            "name": "state_snapshot",
            "description": "Capture the current page and return the full regions, entities, and opaque action ids.",
            "inputSchema": {
                "type": "object",
                "properties": {},
                "additionalProperties": false
            }
        }),
        json!({
            "name": "state_observe",
            "description": "Capture the current page and return a compact structural view: region counts and a bounded page-order sample of actions (default 24, max 32). Use state_expand for a region, query, or larger page. Set refresh=false to format the stored state without capturing again. Pass base_observation_id to receive a delta from that observation, or an explicit checkpoint_required result when the base is stale or the epoch changed.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "cap": { "type": "integer", "minimum": 1, "maximum": 300 },
                    "refresh": { "type": "boolean" },
                    "base_observation_id": { "type": "integer", "minimum": 0 }
                },
                "additionalProperties": false
            }
        }),
        json!({
            "name": "state_scroll",
            "description": "Scroll a specific action or entity into the viewport, or scroll the page by delta. Returns the recaptured state; act with an id from the new observation. Pass action_id or entity_id for element scrolling, or delta_x/delta_y for a page scroll.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "state_id": { "type": "integer", "minimum": 0 },
                    "action_id": { "type": "integer", "minimum": 0 },
                    "entity_id": { "type": "integer", "minimum": 0 },
                    "delta_x": { "type": "number" },
                    "delta_y": { "type": "number" },
                    "compact": { "type": "boolean" },
                    "cap": { "type": "integer", "minimum": 1, "maximum": 300 }
                },
                "required": ["state_id"],
                "additionalProperties": false
            }
        }),
        json!({
            "name": "state_expand",
            "description": "Expand one region, search the stored state by a case-insensitive substring, or continue from a cursor. This does not touch the browser. Pass exactly one of region, query, or cursor.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "region": { "type": "integer", "minimum": 0 },
                    "query": { "type": "string" },
                    "cursor": { "type": "string" },
                    "cap": { "type": "integer", "minimum": 1, "maximum": 300 }
                },
                "additionalProperties": false
            }
        }),
        json!({
            "name": "state_find",
            "description": "Find ranked target candidates by role, visible name, region, or action kind. Reads the stored state; never touches the browser. Use it before state_act to ground one semantic step.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "role": { "type": "string" },
                    "name": { "type": "string" },
                    "region": { "type": "integer", "minimum": 0 },
                    "action": { "type": "string", "enum": ["click", "fill", "select", "press"] },
                    "cap": { "type": "integer", "minimum": 1, "maximum": 32 }
                },
                "additionalProperties": false
            }
        }),
        json!({
            "name": "state_entities",
            "description": "List stored entities by region, search them by text, or read explicit entity ids. This includes text-only table/list rows that have no action and does not touch the browser. Set include_fields=true for header-keyed table cells. Pass exactly one of region, query, or entity_ids.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "region": { "type": "integer", "minimum": 0 },
                    "query": { "type": "string" },
                    "entity_ids": {
                        "type": "array",
                        "items": { "type": "integer", "minimum": 0 }
                    },
                    "include_fields": { "type": "boolean" },
                    "cap": { "type": "integer", "minimum": 1, "maximum": 300 }
                },
                "additionalProperties": false
            }
        }),
        json!({
            "name": "state_plan",
            "description": "Maintain a short harness checklist. The current checklist is repeated in every observation so it survives long runs. Use set with items, update one id, clear, or show. Statuses are pending, in_progress, and done. An optional expected text is checked informationally by state_step, never as a hard assertion.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "action": { "type": "string", "enum": ["set", "update", "clear", "show"] },
                    "items": {
                        "type": "array",
                        "items": {
                            "type": "object",
                            "properties": {
                                "id": { "type": "integer", "minimum": 0 },
                                "text": { "type": "string" },
                                "status": { "type": "string", "enum": ["pending", "in_progress", "done"] },
                                "expected": { "type": "string" }
                            },
                            "required": ["text", "status"],
                            "additionalProperties": false
                        }
                    },
                    "id": { "type": "integer", "minimum": 0 },
                    "status": { "type": "string", "enum": ["pending", "in_progress", "done"] }
                },
                "required": ["action"],
                "additionalProperties": false
            }
        }),
        json!({
            "name": "state_read",
            "description": "Read one entity's facts and actions from the current state, or several in one call with entity_ids (1..32). This does not touch the browser.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "entity_id": { "type": "integer", "minimum": 0 },
                    "entity_ids": {
                        "type": "array",
                        "items": { "type": "integer", "minimum": 0 },
                        "minItems": 1,
                        "maxItems": 32
                    }
                },
                "additionalProperties": false
            }
        }),
        json!({
            "name": "state_run_plan",
            "description": "Execute a known QA plan of semantic steps. Each action step resolves its target by role/name/region/action; a missing or ambiguous target stops the plan instead of guessing. Expected text is informational and never a hard assertion. No selectors or site names.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "plan": {
                        "type": "array",
                        "items": {
                            "type": "object",
                            "properties": {
                                "navigate": { "type": "string" },
                                "target": {
                                    "type": "object",
                                    "properties": {
                                        "role": { "type": "string" },
                                        "name": { "type": "string" },
                                        "region": { "type": "integer", "minimum": 0 },
                                        "action": { "type": "string", "enum": ["click", "fill", "select", "press"] }
                                    },
                                    "additionalProperties": false
                                },
                                "value": { "type": "string" },
                                "key": { "type": "string" },
                                "code": { "type": "string" },
                                "expected": { "type": "string" },
                                "skip_if_expected": { "type": "boolean" }
                            },
                            "additionalProperties": false
                        }
                    }
                },
                "required": ["plan"],
                "additionalProperties": false
            }
        }),
        json!({
            "name": "state_step",
            "description": "Execute one action as a plan step. Resolve the target with state_find first. The plan item's optional expected text is checked informationally against the resulting state; this never auto-fails the step. Same arguments as state_act plus step_id.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "state_id": { "type": "integer", "minimum": 0 },
                    "step_id": { "type": "integer", "minimum": 0 },
                    "action_id": { "type": "integer", "minimum": 0 },
                    "operation": { "type": "string", "enum": ["default", "press", "type"], "default": "default" },
                    "value": { "type": "string" },
                    "key": { "type": "string" },
                    "code": { "type": "string" },
                    "compact": { "type": "boolean" },
                    "cap": { "type": "integer", "minimum": 1, "maximum": 300 }
                },
                "required": ["state_id", "step_id", "action_id"],
                "additionalProperties": false
            }
        }),
        json!({
            "name": "state_act",
            "description": "Validate and execute an opaque action from the current state, then capture the next state. Default uses the projected kind (Fill replaces text). operation=type inserts value at the current selection on a Fill target, without per-character key events. operation=press focuses the target and presses key: Enter, Escape, Tab, Backspace, Delete, ArrowLeft/Right/Up/Down, Home, End, PageUp/Down, Space. No modifier chords. Do not combine value with key/code; use separate calls and the returned state_id. Pass base_observation_id to receive a delta or an explicit checkpoint_required result. Set compact=true for bounded output.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "operation": { "type": "string", "enum": ["default", "press", "type"], "default": "default" },
                    "state_id": { "type": "integer", "minimum": 0 },
                    "action_id": { "type": "integer", "minimum": 0 },
                    "value": { "type": "string" },
                    "key": { "type": "string" },
                    "code": { "type": "string" },
                    "compact": { "type": "boolean" },
                    "cap": { "type": "integer", "minimum": 1, "maximum": 300 },
                    "base_observation_id": { "type": "integer", "minimum": 0 }
                },
                "required": ["state_id", "action_id"],
                "additionalProperties": false
            }
        }),
        json!({
            "name": "state_eval",
            "description": "Evaluate explicit JavaScript against the current state. The default world is isolated; world=main is an explicit opt-in. Returns the serialized value or exception, a timeout flag, and dispatch/effect status. Set observe=true to also capture the next state; the default is false because eval is a fallback and a full capture is expensive. A timed-out evaluation is unknown, not success, and is never retried automatically. Do not use this as the primary page-reading path.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "state_id": { "type": "integer", "minimum": 0 },
                    "expression": { "type": "string" },
                    "world": { "type": "string", "enum": ["isolated", "main"], "default": "isolated" },
                    "timeout_ms": { "type": "integer", "minimum": 1, "maximum": 10000 },
                    "observe": { "type": "boolean" },
                    "compact": { "type": "boolean" },
                    "cap": { "type": "integer", "minimum": 1, "maximum": 300 }
                },
                "required": ["state_id", "expression"],
                "additionalProperties": false
            }
        }),
        json!({
            "name": "state_wait",
            "description": "Wait for page text to appear or disappear, or for the URL to match a substring or regular expression. Optionally run a bounded per-document settle after the condition: it reports DOM stability for 120 ms, does not claim application completeness, and runs at most once per document. A timeout is not success. Pass at least one of text, url, or settle.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "text": { "type": "string" },
                    "text_disappears": { "type": "boolean" },
                    "url": { "type": "string" },
                    "url_match": { "type": "string", "enum": ["contains", "regex"], "default": "contains" },
                    "settle": { "type": "boolean" },
                    "timeout_ms": { "type": "integer", "minimum": 1, "maximum": 10000 },
                    "compact": { "type": "boolean" },
                    "cap": { "type": "integer", "minimum": 1, "maximum": 300 }
                },
                "additionalProperties": false
            }
        }),
        json!({
            "name": "state_act_batch",
            "description": "Validate and execute an ordered batch of opaque actions against one state. Each item has action_id plus optional operation, value, key, and code. A normal field failure is reported and the batch continues; a possible send with an unknown outcome stops it and later items are not attempted. The batch returns per-item dispatch/effect/observed value/verified status and a final capture. Use distinct action ids.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "state_id": { "type": "integer", "minimum": 0 },
                    "items": {
                        "type": "array",
                        "minItems": 1,
                        "maxItems": 32,
                        "items": {
                            "type": "object",
                            "properties": {
                                "action_id": { "type": "integer", "minimum": 0 },
                                "operation": { "type": "string", "enum": ["default", "press", "type"], "default": "default" },
                                "value": { "type": "string" },
                                "key": { "type": "string" },
                                "code": { "type": "string" }
                            },
                            "required": ["action_id"],
                            "additionalProperties": false
                        }
                    },
                    "compact": { "type": "boolean" },
                    "cap": { "type": "integer", "minimum": 1, "maximum": 300 }
                },
                "required": ["state_id", "items"],
                "additionalProperties": false
            }
        }),
    ]
}

fn initialize(request: &Value) -> Value {
    let version = request
        .get("params")
        .and_then(|params| params.get("protocolVersion"))
        .and_then(Value::as_str)
        .unwrap_or("2024-11-05");
    json!({
        "protocolVersion": version,
        "capabilities": { "tools": { "listChanged": false } },
        "serverInfo": { "name": "browser-state-harness", "version": env!("CARGO_PKG_VERSION") }
    })
}

fn success(id: &Value, result: &Value) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "result": result })
}

fn error(id: &Value, code: i64, message: impl Into<String>) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message.into() } })
}

fn tool_error(message: &str) -> Value {
    json!({
        "content": [{ "type": "text", "text": message }],
        "isError": true,
    })
}

fn to_value<T: serde::Serialize>(value: &T) -> Result<Value, String> {
    serde_json::to_value(value).map_err(|error| error.to_string())
}

fn session_error(error: &SessionError) -> String {
    error.to_string()
}

#[allow(
    clippy::type_complexity,
    reason = "plan items mirror the JSON tuple without a parallel struct"
)]
fn plan_items(
    arguments: &Value,
) -> Result<Vec<(Option<u32>, String, String, Option<String>)>, String> {
    let items = arguments
        .get("items")
        .and_then(Value::as_array)
        .ok_or_else(|| "plan set needs an items array".to_owned())?;
    items
        .iter()
        .map(|item| {
            let text = item
                .get("text")
                .and_then(Value::as_str)
                .ok_or_else(|| "plan item needs text".to_owned())?
                .to_owned();
            let status = item
                .get("status")
                .and_then(Value::as_str)
                .ok_or_else(|| "plan item needs status".to_owned())?
                .to_owned();
            let id = item
                .get("id")
                .and_then(Value::as_u64)
                .map(|id| u32::try_from(id).map_err(|_| "plan item id is too large".to_owned()));
            let id = match id {
                Some(Ok(id)) => Some(id),
                Some(Err(error)) => return Err(error),
                None => None,
            };
            let expected = item
                .get("expected")
                .and_then(Value::as_str)
                .map(ToOwned::to_owned);
            Ok((id, text, status, expected))
        })
        .collect()
}

const MAX_BATCH_ITEMS: usize = 32;

fn batch_items(arguments: &Value) -> Result<Vec<BatchItemRequest>, String> {
    let items = arguments
        .get("items")
        .and_then(Value::as_array)
        .ok_or_else(|| "state_act_batch needs an items array".to_owned())?;
    if items.is_empty() {
        return Err("state_act_batch needs at least one item".to_owned());
    }
    if items.len() > MAX_BATCH_ITEMS {
        return Err(format!(
            "state_act_batch accepts at most {MAX_BATCH_ITEMS} items"
        ));
    }
    items
        .iter()
        .enumerate()
        .map(|(index, item)| {
            let fields = item
                .as_object()
                .ok_or_else(|| format!("batch item {index} must be an object"))?;
            for field in fields.keys() {
                if !["action_id", "operation", "value", "key", "code"].contains(&field.as_str()) {
                    return Err(format!("unknown batch item {index} argument {field}"));
                }
            }
            let action_id = item
                .get("action_id")
                .and_then(Value::as_u64)
                .and_then(|value| u32::try_from(value).ok())
                .ok_or_else(|| format!("batch item {index} needs a non-negative action_id"))?;
            let operation = match item.get("operation").and_then(Value::as_str) {
                None | Some("default") => ActionOperation::Default,
                Some("press") => ActionOperation::Press,
                Some("type") => ActionOperation::Type,
                Some(other) => {
                    return Err(format!(
                        "batch item {index} operation must be default, press, or type, not {other}"
                    ));
                }
            };
            Ok(BatchItemRequest {
                operation,
                action_id,
                value: optional_string(item, "value")?,
                key: optional_string(item, "key")?,
                code: optional_string(item, "code")?,
            })
        })
        .collect()
}

fn required_string(arguments: &Value, key: &str) -> Result<String, String> {
    arguments
        .get(key)
        .and_then(Value::as_str)
        .map(ToOwned::to_owned)
        .ok_or_else(|| format!("missing string argument {key}"))
}

fn optional_string(arguments: &Value, key: &str) -> Result<Option<String>, String> {
    match arguments.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(value)) => Ok(Some(value.clone())),
        Some(_) => Err(format!("argument {key} must be a string")),
    }
}

fn optional_u64(arguments: &Value, key: &str) -> Result<Option<u64>, String> {
    match arguments.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(value) => value
            .as_u64()
            .map(Some)
            .ok_or_else(|| format!("argument {key} must be a non-negative integer")),
    }
}

fn required_u64(arguments: &Value, key: &str) -> Result<u64, String> {
    arguments
        .get(key)
        .and_then(Value::as_u64)
        .ok_or_else(|| format!("missing integer argument {key}"))
}

fn required_u32(arguments: &Value, key: &str) -> Result<u32, String> {
    let value = required_u64(arguments, key)?;
    u32::try_from(value).map_err(|_| format!("argument {key} is too large"))
}

fn optional_u32_array(arguments: &Value, key: &str) -> Result<Option<Vec<u32>>, String> {
    match arguments.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Array(values)) => values
            .iter()
            .map(|value| {
                value
                    .as_u64()
                    .and_then(|value| u32::try_from(value).ok())
                    .ok_or_else(|| format!("argument {key} must contain non-negative integers"))
            })
            .collect::<Result<Vec<_>, _>>()
            .map(Some),
        Some(_) => Err(format!("argument {key} must be an array")),
    }
}

fn optional_u32(arguments: &Value, key: &str) -> Result<Option<u32>, String> {
    match arguments.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(value) => {
            let value = value
                .as_u64()
                .ok_or_else(|| format!("argument {key} must be an integer"))?;
            u32::try_from(value)
                .map(Some)
                .map_err(|_| format!("argument {key} is too large"))
        }
    }
}

fn optional_bool(arguments: &Value, key: &str) -> Result<Option<bool>, String> {
    match arguments.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Bool(value)) => Ok(Some(*value)),
        Some(_) => Err(format!("argument {key} must be a boolean")),
    }
}

fn optional_f64(arguments: &Value, key: &str) -> Result<Option<f64>, String> {
    match arguments.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Number(value)) => value
            .as_f64()
            .map(Some)
            .ok_or_else(|| format!("argument {key} must be a number")),
        Some(_) => Err(format!("argument {key} must be a number")),
    }
}

fn cap_argument(arguments: &Value, default: usize) -> Result<usize, String> {
    let fallback = u32::try_from(default).unwrap_or(u32::MAX);
    let cap = optional_u32(arguments, "cap")?.unwrap_or(fallback);
    Ok(usize::try_from(cap).unwrap_or(default).clamp(1, 300))
}
