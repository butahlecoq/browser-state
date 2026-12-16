//! A minimal MCP server over stdio.
//!
//! The server implements `initialize`, `ping`, `tools/list`, and `tools/call`.
//! Protocol messages go to stdout; diagnostics go to stderr. The tool surface
//! names only canonical state operations, never a site or a selector.

use std::io::{BufRead, Write};

use serde_json::{Value, json};
mod delivery;
mod interaction;
use delivery::Delivery;
use thiserror::Error;

use adapter_api::EvalWorld;
use state_core::expectation::Expectation;
use state_core::projection::{FactSet, ProjectionActionKind};
use state_engine::action::ActionOperation;

use crate::session::{
    ActRequest, BatchItemRequest, BrowserSession, ObservedState, PlanView, SessionError, UrlMatch,
    WaitRequest,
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
    delivery: Delivery,
    session: BrowserSession,
    compat: crate::compat::Compat,
    browse_compat: bool,
    trace_material: bool,
}

impl ToolServer {
    /// Wraps an existing session.
    #[must_use]
    pub fn new(session: BrowserSession) -> Self {
        Self {
            delivery: Delivery::default(),
            session,
            compat: crate::compat::Compat::default(),
            browse_compat: false,
            trace_material: false,
        }
    }

    /// Adds the browse-shaped tools to the catalog.
    ///
    /// The default product surface is state-first. The compat surface is for a
    /// harness that already speaks browse; it must be requested explicitly so
    /// the agent does not drift into browse-style calls by default.
    pub fn enable_browse_compat(&mut self) {
        self.browse_compat = true;
    }

    /// Include stored binding evidence for the local recording host only.
    pub fn enable_trace_material(&mut self) {
        self.trace_material = true;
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
            "tools/list" => Some(json!({ "tools": tool_definitions_for(self.browse_compat) })),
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
            Ok(value) => {
                let content = if name == "state_screenshot" {
                    json!({"type":"image","mimeType":"image/png","data":value})
                } else {
                    json!({ "type": "text", "text": value.to_string() })
                };
                let mut result = json!({
                    "content": [content],
                    "isError": false,
                });
                if self.trace_material {
                    let stored = matches!(
                        name,
                        "state_read"
                            | "state_expand"
                            | "state_entities"
                            | "state_find"
                            | "state_plan"
                            | "state_screenshot"
                    );
                    result["_meta"] = self.session.trace_material(stored).unwrap_or(Value::Null);
                }
                result
            }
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
        let view = self.render_view(observed, compact, cap)?;
        Ok(self.delivery.send(view, None, None))
    }

    fn render_view(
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

    fn call_tool(&mut self, name: &str, arguments: &Value) -> Result<Value, String> {
        if let Some(tool) = STATE_TOOLS.iter().find(|tool| tool.named(name)) {
            let run = tool.handler(arguments)?;
            // Only declared pins reach this point. Reject before entering any
            // handler: a failure after dispatch must never look unsent.
            if arguments.get("state_id").is_some() {
                let id = required_u64(arguments, "state_id")?;
                let actions = matches!(name, "state_act" | "state_act_batch" | "state_interact");
                if let Some(error) = self.session.pin_error(id, actions) {
                    return Err(error);
                }
            }
            return run(self, arguments);
        }
        if let Some(tool) = crate::compat::BROWSE_TOOLS
            .iter()
            .find(|tool| tool.named(name))
        {
            if !self.browse_compat {
                return Err(format!(
                    "{name} is a browse-compatible tool; start the server with --browse-compat"
                ));
            }
            let run = tool.handler(arguments)?;
            return run(&mut self.compat, &mut self.session, arguments);
        }
        Err(format!("unknown tool {name}"))
    }

    fn state_navigate(&mut self, arguments: &Value) -> Result<Value, String> {
        let url = required_string(arguments, "url")?;
        let cap = cap_argument(arguments, DEFAULT_CAP)?.min(MAX_OBSERVE_CAP);
        let compact = optional_bool(arguments, "compact")?.unwrap_or(false);
        let observed = self
            .session
            .navigate_state(&url)
            .map_err(|error| session_error(&error))?;
        self.render(&observed, compact, cap)
    }

    fn state_tabs(&mut self, arguments: &Value) -> Result<Value, String> {
        let action = required_string(arguments, "action")?;
        match action.as_str() {
            "list" => to_value(&self.session.tabs().map_err(|error| session_error(&error))?),
            "open" => {
                let url = required_string(arguments, "url")?;
                to_value(
                    &self
                        .session
                        .open_tab(&url)
                        .map_err(|error| session_error(&error))?,
                )
            }
            "switch" => {
                let tab = required_u64(arguments, "tab")?;
                to_value(
                    &self
                        .session
                        .switch_tab(tab)
                        .map_err(|error| session_error(&error))?,
                )
            }
            "close" => {
                let tab = required_u64(arguments, "tab")?;
                to_value(
                    &self
                        .session
                        .close_tab(tab)
                        .map_err(|error| session_error(&error))?,
                )
            }
            other => Err(format!("unknown state_tabs action {other}")),
        }
    }

    fn state_snapshot(&mut self, _arguments: &Value) -> Result<Value, String> {
        let observed = self
            .session
            .observe_state()
            .map_err(|error| session_error(&error))?;
        self.render(&observed, false, DEFAULT_CAP)
    }

    fn state_observe(&mut self, arguments: &Value) -> Result<Value, String> {
        let cap = cap_argument(arguments, DEFAULT_CAP)?.min(MAX_OBSERVE_CAP);
        let refresh = optional_bool(arguments, "refresh")?.unwrap_or(true);
        let base_observation_id = optional_u64(arguments, "base_observation_id")?;
        let applied = delivery::applied(arguments, base_observation_id)?;
        if applied.is_some() && !refresh {
            return Err("applied_observation_id requires refresh".into());
        }
        let mut view = if refresh {
            let (observed, delta) = self
                .session
                .observe_with_delta(base_observation_id.or(applied))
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
        let proof = if applied.is_some() {
            view.delta.take()
        } else {
            None
        };
        let value = self.attach_plan(to_value(&view)?);
        Ok(self.delivery.send(value, applied, proof.as_ref()))
    }

    fn state_scroll(&mut self, arguments: &Value) -> Result<Value, String> {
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

    fn state_expand(&mut self, arguments: &Value) -> Result<Value, String> {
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

    fn state_find(&mut self, arguments: &Value) -> Result<Value, String> {
        if arguments.get("child_label").is_some() {
            required_u64(arguments, "state_id")?;
            if ["role", "name", "controlled_by"]
                .iter()
                .any(|k| arguments.get(*k).is_some())
                || optional_string(arguments, "action")?.is_some_and(|a| a != "click")
            {
                return Err(
                    "child_label needs state_id and allows only click, region and cap".into(),
                );
            }
            let label = required_string(arguments, "child_label")?;
            let view = self
                .session
                .find_children(
                    &label,
                    optional_u32(arguments, "region")?,
                    cap_argument(arguments, 32)?.min(32),
                )
                .map_err(|e| session_error(&e))?;
            return Ok(self.attach_plan(view));
        }
        let role = optional_string(arguments, "role")?;
        let name = optional_string(arguments, "name")?;
        let region = optional_u32(arguments, "region")?;
        let action = optional_string(arguments, "action")?;
        let cap = cap_argument(arguments, DEFAULT_EXPAND_CAP)?.min(32);
        if arguments.get("controlled_by").is_some() {
            required_u64(arguments, "state_id")?;
            let controller = required_u32(arguments, "controlled_by")?;
            if region.is_some()
                || role.as_deref().is_some_and(|r| r != "option")
                || action.as_deref().is_some_and(|k| k != "click")
            {
                return Err("controlled_by requires option clicks without a region".into());
            }
            let view = self
                .session
                .find_options(controller, name.as_deref(), cap)
                .map_err(|e| session_error(&e))?;
            let mut result = to_value(&view)?;
            result["controlled_by"] = json!(controller);
            return Ok(result);
        }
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
        let mut result = to_value(&view)?;
        if role.is_none()
            && action.as_deref().is_none_or(|k| k == "click")
            && let Some(label) = name.as_deref()
            && let Ok(children) = self.session.find_children(label.trim(), region, cap)
            && children["matched"] != 0
        {
            result["delegated"] = children;
            result["hint"] = json!(
                "Check delegated.candidates too. For those use both action_id and child_label with state_id; never click the parent alone."
            );
        }
        let needle = name.map(|n| n.trim().to_lowercase());
        self.attach_links(
            result,
            view.candidates.iter().flat_map(|c| &c.actions).filter(|a| {
                needle
                    .as_ref()
                    .is_none_or(|n| a.name.to_lowercase().contains(n))
                    && role.as_ref().is_none_or(|r| a.role.eq_ignore_ascii_case(r))
                    && action
                        .as_ref()
                        .is_none_or(|k| a.kind.eq_ignore_ascii_case(k))
            }),
        )
    }

    fn attach_links<'a>(
        &self,
        mut value: Value,
        actions: impl Iterator<Item = &'a crate::session::ActionView>,
    ) -> Result<Value, String> {
        if let Some(links) = self.session.link_destinations(actions) {
            value["link_evidence"] = to_value(&links)?;
        }
        Ok(self.attach_plan(value))
    }

    fn state_entities(&mut self, arguments: &Value) -> Result<Value, String> {
        let region = optional_u32(arguments, "region")?;
        let query = optional_string(arguments, "query")?;
        let entity_ids = optional_u32_array(arguments, "entity_ids")?;
        let include_fields = optional_bool(arguments, "include_fields")?.unwrap_or(false);
        let offset = optional_u32(arguments, "offset")?.unwrap_or_default() as usize;
        if offset > 0 {
            required_u64(arguments, "state_id")?;
        }
        let cap = cap_argument(arguments, DEFAULT_EXPAND_CAP)?;
        let plan = self.attach_plan(json!({}));
        // Merging two nonempty JSON objects replaces two braces with one comma.
        let budget = crate::session::ENTITY_PAGE_BYTES.saturating_sub(plan.to_string().len() - 1);
        let view = self
            .session
            .entity_page(
                region,
                query.as_deref(),
                entity_ids.as_deref(),
                include_fields,
                offset..offset.saturating_add(cap),
                budget,
            )
            .map_err(|error| session_error(&error))?;
        Ok(self.attach_plan(to_value(&view)?))
    }

    fn state_plan(&mut self, arguments: &Value) -> Result<Value, String> {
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

    fn state_read(&mut self, arguments: &Value) -> Result<Value, String> {
        if let Some(value) = arguments.get("expect") {
            if arguments.get("entity_id").is_some() || arguments.get("entity_ids").is_some() {
                return Err("use state_id + expect alone; put entity inside each property check, or omit expect to read entity_ids".into());
            }
            let check = self
                .session
                .check(required_u64(arguments, "state_id")?, &parse_expect(value)?)
                .map_err(|e| session_error(&e))?;
            return to_value(&check);
        }
        let entity_id = optional_u32(arguments, "entity_id")?;
        let entity_ids = optional_u32_array(arguments, "entity_ids")?;
        match (entity_id, entity_ids) {
            (Some(entity_id), None) => {
                let view = self
                    .session
                    .read(entity_id)
                    .map_err(|error| session_error(&error))?;
                self.attach_links(to_value(&view)?, view.actions.iter())
            }
            (None, Some(entity_ids)) if !entity_ids.is_empty() && entity_ids.len() <= 32 => {
                let mut views = Vec::with_capacity(entity_ids.len());
                for entity_id in entity_ids {
                    let view = self
                        .session
                        .read(entity_id)
                        .map_err(|error| session_error(&error))?;
                    views.push(view);
                }
                self.attach_links(
                    json!({ "entities": views }),
                    views.iter().flat_map(|v| &v.actions),
                )
            }
            _ => Err("state_read needs exactly one of entity_id or entity_ids (1..32)".to_owned()),
        }
    }

    fn state_eval(&mut self, arguments: &Value) -> Result<Value, String> {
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

    fn state_wait(&mut self, arguments: &Value) -> Result<Value, String> {
        let cap = cap_argument(arguments, DEFAULT_CAP)?.min(MAX_OBSERVE_CAP);
        let compact = optional_bool(arguments, "compact")?.unwrap_or(false);
        let result = if arguments.get("document_of").is_some() {
            if ["expect", "url", "url_match", "settle"]
                .iter()
                .any(|k| arguments.get(k).is_some())
            {
                return Err("document_of is only for text waits".into());
            }
            self.session.wait_document(
                required_u64(arguments, "state_id")?,
                required_u32(arguments, "document_of")?,
                &required_string(arguments, "text")?,
                optional_bool(arguments, "text_disappears")?.unwrap_or(false),
                wait_budget(arguments, "timeout_ms")?.unwrap_or(5000),
            )
        } else if let Some(value) = arguments.get("expect") {
            if ["text", "text_disappears", "url", "url_match", "settle"]
                .iter()
                .any(|key| arguments.get(key).is_some())
            {
                return Err("expect replaces text, url and settle".into());
            }
            self.session.wait_checked(
                required_u64(arguments, "state_id")?,
                &parse_expect(value)?,
                wait_budget(arguments, "timeout_ms")?.unwrap_or(5000),
            )
        } else {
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
            self.session.wait_for(&request)
        }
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

    fn state_act_batch(&mut self, arguments: &Value) -> Result<Value, String> {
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

    fn state_act(&mut self, arguments: &Value) -> Result<Value, String> {
        let wait_ms = wait_budget(arguments, "wait_ms")?;
        if wait_ms.is_some() && arguments.get("expect").is_none() {
            return Err("wait_ms requires expect".into());
        }
        let expect = arguments.get("expect").map(parse_expect).transpose()?;
        let state_id = required_u64(arguments, "state_id")?;
        let action_id = required_u32(arguments, "action_id")?;
        let base_observation_id = optional_u64(arguments, "base_observation_id")?;
        let applied = delivery::applied(arguments, base_observation_id)?;
        let value = if arguments.get("value_from").is_some() {
            if arguments.get("value").is_some() {
                return Err("choose value or value_from, not both".into());
            }
            Some(
                self.session
                    .source_value(required_u32(arguments, "value_from")?)?,
            )
        } else {
            action_string(arguments, "value")?
        };
        let request = ActRequest {
            operation: action_operation(arguments)?,
            state_id,
            action_id,
            value,
            key: action_string(arguments, "key")?,
            code: action_string(arguments, "code")?,
        };
        let cap = cap_argument(arguments, DEFAULT_CAP)?.min(MAX_OBSERVE_CAP);
        let compact = optional_bool(arguments, "compact")?.unwrap_or(false);
        let mut result = self
            .session
            .act_checked(
                &request,
                base_observation_id.or(applied),
                expect.as_ref(),
                wait_ms,
                arguments
                    .get("controlled_by")
                    .map(|_| required_u32(arguments, "controlled_by"))
                    .transpose()?,
                arguments
                    .get("child_label")
                    .map(|_| required_string(arguments, "child_label"))
                    .transpose()?
                    .as_deref(),
            )
            .map_err(|error| self.session.action_error(&error, state_id, action_id))?;
        let proof = if applied.is_some() {
            result.delta.take()
        } else {
            None
        };
        let next = match result.next.as_ref() {
            Some(observed) => {
                let view = self.render_view(observed, compact, cap)?;
                Some(self.delivery.send(view, applied, proof.as_ref()))
            }
            None => None,
        };
        let mut value = to_value(&result)?;
        if let Value::Object(fields) = &mut value {
            fields.insert("next".to_owned(), next.unwrap_or(Value::Null));
        }
        Ok(value)
    }
}

/// Default state-first catalog.
#[must_use]
pub fn tool_definitions() -> Vec<Value> {
    tool_definitions_for(false)
}

/// Catalog for the selected mode.
#[must_use]
pub fn tool_definitions_for(browse_compat: bool) -> Vec<Value> {
    let mut tools: Vec<_> = STATE_TOOLS.iter().map(StateTool::definition).collect();
    if browse_compat {
        tools.extend(
            crate::compat::BROWSE_TOOLS
                .iter()
                .map(crate::tools::ToolDeclaration::definition),
        );
    }
    tools
}

type StateTool =
    crate::tools::ToolDeclaration<fn(&mut ToolServer, &Value) -> Result<Value, String>>;
static STATE_TOOLS: std::sync::LazyLock<Vec<StateTool>> = std::sync::LazyLock::new(|| {
    vec![
        StateTool::new(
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
            ToolServer::state_navigate,
        ),
        StateTool::new(
            json!({
                "name": "state_tabs",
                "description": "List, open (url: about:blank for an empty tab), switch, or close page tabs. Switch activates the tab but does not restore a minimized window. Current means session selection, not visibility. Open and switch return fresh state_id and observation_id. Closing the current tab unbinds the session; switch to a remaining tab or observe to open a fresh one. Refs never cross tabs.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "action": { "type": "string", "enum": ["list", "open", "switch", "close"] },
                        "tab": { "type": "integer", "minimum": 0 },
                        "url": { "type": "string" }
                    },
                    "required": ["action"],
                    "additionalProperties": false
                }
            }),
            ToolServer::state_tabs,
        ),
        StateTool::new(
            json!({
                "name": "state_snapshot",
                "description": "Capture the current page and return the full regions, entities, and opaque action ids.",
                "inputSchema": {
                    "type": "object",
                    "properties": {},
                    "additionalProperties": false
                }
            }),
            ToolServer::state_snapshot,
        ),
        StateTool::new(
            json!({
                "name": "state_observe",
                "description": "Capture the current page and return a compact structural view: region counts and a bounded page-order sample of actions (default 24, max 32). Use state_expand for a region, query, or larger page. Set refresh=false to format the stored state without capturing again. Pass base_observation_id to receive a delta from that observation, or an explicit checkpoint_required result when the base is stale or the epoch changed.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "cap": { "type": "integer", "minimum": 1, "maximum": 300 },
                        "refresh": { "type": "boolean" },
                        "applied_observation_id":delivery::schema(),
                        "base_observation_id": { "type": "integer", "minimum": 0 }
                    },
                    "additionalProperties": false
                }
            }),
            ToolServer::state_observe,
        ),
        StateTool::new(
            json!({
                "name":"state_screenshot",
                "description":"Capture the current tab viewport as a PNG image. Live pixels, not a stored observation.",
                "inputSchema":{"type":"object","properties":{"state_id":{"type":"integer","minimum":0}},"required":["state_id"],"additionalProperties":false}
            }),
            ToolServer::state_screenshot,
        ),
        StateTool::new(
            json!({
                "name":"state_interact",
                "description":"Hover a control, pointer-drag it to destination_id (another action ID), or upload one file by basename from the configured upload directory to an input of type file. Returns dispatch and a new observation, not proof of application success.",
                "inputSchema":{"type":"object","properties":{
                    "state_id":{"type":"integer","minimum":0},"action_id":{"type":"integer","minimum":0},
                    "operation":{"type":"string","enum":["hover","drag","upload"]},
                    "destination_id":{"type":"integer","minimum":0},"file":{"type":"string"},
                    "sha256":{"type":"string","description":"Optional expected file digest; required to match on replay."}
                },"required":["state_id","action_id","operation"],"additionalProperties":false}
            }),
            ToolServer::state_interact,
        ),
        StateTool::new(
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
            ToolServer::state_scroll,
        ),
        StateTool::new(
            json!({
                "name": "state_expand",
                "description": "Search stored actions by substring, expand a region, or resume a cursor. A query with zero matches can still return rendered_text excerpts. No browser access. Pass exactly one of region, query, or cursor.",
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
            ToolServer::state_expand,
        ),
        StateTool::new(
            json!({
                "name": "state_find",
                "description": "Find stored candidates by role, name, region or action kind. Check action name and nearby heading. For select_arguments use the matching action_id and exact choice value. Narrow by name for omitted lists. link_evidence can include destination paragraphs for same-page links.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "state_id":{"type":"integer","minimum":0},
                        "controlled_by":{"type":"integer","minimum":0,"description":"Expanded ARIA combobox action_id. Requires state_id. Search only its declared listbox options, without region. Repeat controlled_by on state_act."},
                        "child_label":{"type":"string","description":"Search only direct list items or focusable named children by exact text or aria-label. Requires state_id. Repeat the returned child_label on state_act."},
                        "role": { "type": "string" },
                        "name": { "type": "string" },
                        "region": { "type": "integer", "minimum": 0 },
                        "action": { "type": "string", "enum": ["click", "fill", "select", "press"] },
                        "cap": { "type": "integer", "minimum": 1, "maximum": 32 }
                    },
                    "additionalProperties": false
                }
            }),
            ToolServer::state_find,
        ),
        StateTool::new(
            json!({
                "name": "state_entities",
                "description": "Search stored entities including text-only rows. Pass one of region, query, entity_ids. Set include_fields for header-keyed cells. Pages fit 16 KiB; repeat the same selection with state_id and offset=next_offset. Use state_read for oversized_entity_id. Zero matches may include rendered_text excerpts. No browser access.",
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
                        "state_id": { "type": "integer", "minimum": 0 },
                        "offset": { "type": "integer", "minimum": 0 },
                        "cap": { "type": "integer", "minimum": 1, "maximum": 300 }
                    },
                    "additionalProperties": false
                }
            }),
            ToolServer::state_entities,
        ),
        StateTool::new(
            json!({
                "name": "state_plan",
                "description": "Maintain a short harness checklist. The current checklist is repeated in every observation so it survives long runs. Use set with items, update one id, clear, or show. Statuses are pending, in_progress, and done.",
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
                                    "status": { "type": "string", "enum": ["pending", "in_progress", "done"] }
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
            ToolServer::state_plan,
        ),
        StateTool::new(
            json!({
                "name": "state_read",
                "description": "Read stored facts and same-page link_evidence via entity_id or entity_ids (1..32), optionally pinned by state_id, OR use state_id + expect alone. No browser access; changed/unchanged need a pair from state_act or state_wait.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "state_id":{"type":"integer","minimum":0},
                        "expect":expect_schema(),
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
            ToolServer::state_read,
        ),
        StateTool::new(
            json!({
                "name": "state_act",
                "description": "Use current state_id + action_id (# on surface). Omit operation for click (no input), fill (value replaces text) or select (value). operation=type inserts value at selection on fill. operation=press needs key: Enter, Escape, Tab, Backspace, Delete, ArrowLeft/Right/Up/Down, Home, End, PageUp/Down, Space. No chords. For fill then Enter use separate calls with next.state_id and its action_id. Before reading again check observed_value, evidence.selection (selected label and context), selection_changes (other selects), control_changes (transitions and focused_action) and content_changes (rendered excerpts). Effect tests a predicate at capture, not task completion. Never blindly retry unknown dispatch. Pass base_observation_id for delta or checkpoint_required; compact=true bounds output.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "child_label":{"type":"string","description":"Click the exact child address from state_find inside the given parent action_id."},
                        "operation": operation_schema(),
                        "controlled_by":{"type":"integer","minimum":0,"description":"For an option click, recheck this expanded combobox action_id and its declared listbox before sending. Verify the field afterward."},
                        "expect":expect_schema(),
                        "wait_ms":{"type":"integer","minimum":1,"maximum":10000,"description":"Only for delayed conditions in the same document. Omit for one sample. Partial coverage cannot prove absence. Check expectation.wait.status."},
                        "state_id": { "type": "integer", "minimum": 0 },
                        "action_id": { "type": "integer", "minimum": 0 },
                        "value": value_schema(),
                        "value_from": {"type":"integer","minimum":0,"description":"Instead of value, copy the observed value of this source control action ID in the same pinned state. Semantic replay reads the new value."},
                        "key": { "type": "string" },
                        "code": { "type": "string" },
                        "compact": { "type": "boolean" },
                        "cap": { "type": "integer", "minimum": 1, "maximum": 300 },
                        "applied_observation_id":delivery::schema(),
                        "base_observation_id": { "type": "integer", "minimum": 0 }
                    },
                    "required": ["state_id", "action_id"],
                    "additionalProperties": false
                }
            }),
            ToolServer::state_act,
        ),
        StateTool::new(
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
            ToolServer::state_eval,
        ),
        StateTool::new(
            json!({
                "name": "state_wait",
                "description": "Text and URL default to the top document. For rendered text in a same-origin iframe use text + state_id + document_of (a current action ID inside it); optional text_disappears checks absence there. No click. Lost or hidden document: inconclusive. Alternatively state_id + expect checks projected facts, not visibility. Only satisfied confirms a condition. Settle checks 120 ms DOM stability once per document, not application completeness.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "expect":expect_schema(),
                        "state_id":{"type":"integer","minimum":0},
                        "text": { "type": "string" },
                        "text_disappears": { "type": "boolean" },
                        "document_of": { "type": "integer", "minimum": 0 },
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
            ToolServer::state_wait,
        ),
        StateTool::new(
            json!({
                "name": "state_act_batch",
                "description": "Use distinct action_id values from one state. Omit operation for click, fill and select. Fill/select need value. For repeated actions on one target use separate state_act calls with next.state_id. Field failures can leave a partially applied batch; unknown dispatch stops later items. Inspect per-item evidence.selection, observed_value and verified. Shared selection_changes, control_changes and content_changes report other selects, controls and rendered text at final capture, not per-item proof. Never replay a batch blindly.",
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
                                    "operation": operation_schema(),
                                    "value": value_schema(),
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
            ToolServer::state_act_batch,
        ),
    ]
});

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
fn plan_items(arguments: &Value) -> Result<Vec<(Option<u32>, String, String)>, String> {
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
            Ok((id, text, status))
        })
        .collect()
}

const MAX_BATCH_ITEMS: usize = 32;

fn wait_budget(args: &Value, key: &str) -> Result<Option<u64>, String> {
    args.get(key)
        .map(|v| {
            v.as_u64()
                .filter(|n| (1..=10000).contains(n))
                .ok_or_else(|| format!("{key} must be an integer in 1..10000"))
        })
        .transpose()
}

fn parse_expect(value: &Value) -> Result<Expectation, String> {
    Expectation::parse(value).map_err(|error| {
        if value["op"] == "contains" {
            format!(
                "{error}; contains requires entity, field and value; \
                 for projected text use {{\"op\":\"exists\",\"text\":\"...\"}}"
            )
        } else {
            error
        }
    })
}

fn expect_schema() -> Value {
    json!({"type":"object","required":["op"],
        "description":"True/False/Unknown for projected facts only. A control value does not verify generated output. basis indexes leaves from 0: decisive or unresolved (missing baseline vs observation). Text search: {op:exists,text:...}; exists also accepts role/name. Count: {op:count,filter:{role?,name?,text?},at_least:N}. Property: {op:equals|contains,entity:id,field,value}, not text. visible|enabled need entity; changed|unchanged need entity and field. Use original entity IDs. Compose and/or with args, not with arg. On act/wait, group equals/contains/visible/enabled in one flat and to detect resets: obligations indexes prior_true, current conflicts and unknown gaps. Max 16 nodes, depth 6.",
        "properties":{
            "op":{"type":"string","enum":["exists","count","visible","enabled","equals","contains","same_value","changed","unchanged","and","or","not"]},
            "other":{"type":"integer","minimum":0,"description":"same_value compares live strings of distinct entity and other IDs now. Act/wait history lists same_value leaves, sampled conflicts and gaps since input (wait: including pin). A satisfied wait may have earlier conflicts."},
            "role":{"type":"string"},"name":{"type":"string"},"text":{"type":"string"},
            "filter":{"type":"object"},"at_least":{"type":"integer","minimum":1},
            "entity":{"type":"integer","minimum":0},"field":{"type":"string"},
            "value":{"type":["string","boolean","integer"]},
            "args":{"type":"array","items":{"type":"object"},"minItems":1,"maxItems":15},
            "arg":{"type":"object"}
        },"additionalProperties":false})
}

const OPERATIONS: [(&str, ActionOperation); 6] = [
    ("default", ActionOperation::Default),
    ("press", ActionOperation::Press),
    ("type", ActionOperation::Type),
    (
        "click",
        ActionOperation::Assert(ProjectionActionKind::Click),
    ),
    ("fill", ActionOperation::Assert(ProjectionActionKind::Fill)),
    (
        "select",
        ActionOperation::Assert(ProjectionActionKind::Select),
    ),
];

fn operation_schema() -> Value {
    json!({"type":"string","enum":OPERATIONS.map(|(name,_)|name),"default":"default",
        "description":"Omit for the default. click/fill/select only assert the matching kind. press requires key; type requires value on a fill action."})
}

fn value_schema() -> Value {
    json!({"type":"string","description":"Required for fill, select or type. For select use a unique exact label or value; missing options can arrive within 1 s on the same control. Never combine with key or code."})
}

fn action_operation(args: &Value) -> Result<ActionOperation, String> {
    match args.get("operation") {
        None => Ok(ActionOperation::Default),
        Some(value) => OPERATIONS
            .into_iter()
            .find(|(name, _)| value.as_str() == Some(*name))
            .map(|(_, operation)| operation)
            .ok_or_else(|| {
                "operation must be default, press, type or a matching click, fill or select"
                    .to_owned()
            }),
    }
}

fn action_string(args: &Value, key: &str) -> Result<Option<String>, String> {
    args.get(key)
        .map(|value| {
            value
                .as_str()
                .map(str::to_owned)
                .ok_or_else(|| format!("argument {key} must be a string or omitted"))
        })
        .transpose()
}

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
            let context = |message: String| format!("batch item {index} {message}");
            Ok(BatchItemRequest {
                operation: action_operation(item).map_err(context)?,
                action_id,
                value: action_string(item, "value").map_err(context)?,
                key: action_string(item, "key").map_err(context)?,
                code: action_string(item, "code").map_err(context)?,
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

fn required_u64(arguments: &Value, key: &str) -> Result<u64, String> {
    arguments
        .get(key)
        .and_then(Value::as_u64)
        .ok_or_else(|| if key == "state_id" {
            "missing integer argument state_id; use the latest state_id (not observation_id) or state_observe(refresh=false)".to_owned()
        } else { format!("missing integer argument {key}") })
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
