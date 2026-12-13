//! Browse-compatible tool surface over the state engine.
//!
//! The names and arguments mirror the granular `browse_*` calls used by the
//! harness: navigate, snapshot, click, fill, select, eval, tabs, status.
//! `ref` is a snapshot-scoped handle; it is never a selector and never survives
//! a state change. This is the interchange surface, not a second engine.

use std::collections::BTreeMap;

use serde_json::{Value, json};

use adapter_api::EvalWorld;
use state_engine::action::ActionOperation;

use crate::session::{ActRequest, BatchItemRequest, BrowserSession, UrlMatch, WaitRequest};
use crate::snapshot::{BrowseRef, SnapshotRenderer};

/// Snapshot-scoped refs and the state they were minted from.
#[derive(Default)]
pub struct Compat {
    refs: BTreeMap<String, BrowseRef>,
    renderer: SnapshotRenderer,
}

impl Compat {
    fn status(session: &mut BrowserSession) -> Result<Value, String> {
        let tabs = session.tabs().map_err(|error| error.to_string())?;
        Ok(json!({
            "ok": true,
            "tabs": tabs.tabs,
            "tab": tabs.current,
        }))
    }

    fn tabs(session: &mut BrowserSession) -> Result<Value, String> {
        let tabs = session.tabs().map_err(|error| error.to_string())?;
        Ok(json!({ "tabs": tabs.tabs, "current": tabs.current }))
    }

    fn navigate(
        &mut self,
        session: &mut BrowserSession,
        url: &str,
        tab: Option<u64>,
        settle: bool,
    ) -> Result<Value, String> {
        self.bind_tab(session, tab)?;
        let mut observed = session
            .navigate_state(url)
            .map_err(|error| error.to_string())?;
        self.refs.clear();
        let mut wait_status = None;
        if settle {
            let waited = session
                .wait_for(&WaitRequest {
                    text: None,
                    text_disappears: false,
                    url: None,
                    url_match: UrlMatch::Contains,
                    settle: true,
                    timeout_ms: 5000,
                })
                .map_err(|error| error.to_string())?;
            wait_status = Some(waited.status);
            observed = waited.next.ok_or("settle did not produce an observation")?;
        }
        let tabs = session.tabs().map_err(|error| error.to_string())?;
        let mut result = json!({
            "tab": tabs.current,
            "url": observed.url,
            "title": observed.title,
            "state_id": observed.state_id,
            "observation_id": observed.observation_id,
        });
        if let Some(status) = wait_status {
            result["wait_status"] = Value::String(status);
        }
        Ok(result)
    }

    fn snapshot(
        &mut self,
        session: &mut BrowserSession,
        tab: Option<u64>,
        cap: usize,
    ) -> Result<Value, String> {
        self.bind_tab(session, tab)?;
        let observed = session.observe_state().map_err(|error| error.to_string())?;
        let view = session
            .full_view(&observed, cap)
            .map_err(|error| error.to_string())?;
        let rendered = self.renderer.render(&view)?;
        self.refs = rendered.refs;
        let tabs = session.tabs().map_err(|error| error.to_string())?;
        Ok(json!({
            "tab": tabs.current,
            "url": view.url,
            "title": view.title,
            "state_id": view.state_id,
            "observation_id": view.observation_id,
            "snapshot": rendered.lines,
            "refs": self.refs.keys().cloned().collect::<Vec<_>>(),
        }))
    }

    fn click(
        &mut self,
        session: &mut BrowserSession,
        reference: &str,
        tab: Option<u64>,
    ) -> Result<Value, String> {
        self.bind_tab(session, tab)?;
        let entry = self.resolve(session, reference)?;
        let action = action_of(&entry, "click")?;
        let result = session
            .act_with_delta(
                &ActRequest {
                    operation: ActionOperation::Default,
                    state_id: entry.state_id,
                    action_id: action,
                    value: None,
                    key: None,
                    code: None,
                },
                None,
            )
            .map_err(|error| error.to_string())?;
        self.refs.clear();
        Ok(json!({
            "ok": result.dispatch == "acknowledged",
            "dispatch": result.dispatch,
            "effect": result.effect,
            "detail": result.detail,
        }))
    }

    fn fill(&mut self, session: &mut BrowserSession, arguments: &Value) -> Result<Value, String> {
        let tab = optional_u64(arguments, "tab")?;
        self.bind_tab(session, tab)?;
        let fields = arguments
            .get("fields")
            .and_then(Value::as_array)
            .ok_or_else(|| "browse_fill needs a fields array".to_owned())?;
        let mut state_id = None;
        let mut items = Vec::new();
        for field in fields {
            if field.get("selector").is_some() {
                return Err(
                    "selector is unsupported; call browse_snapshot and use a ref".to_owned(),
                );
            }
            let reference = field
                .get("ref")
                .and_then(Value::as_str)
                .ok_or_else(|| "browse_fill field needs ref".to_owned())?;
            let entry = self.resolve(session, reference)?;
            if let Some(expected) = field.get("checked").and_then(Value::as_bool) {
                let view = session
                    .read(entry.entity)
                    .map_err(|error| error.to_string())?;
                let current = view
                    .facts
                    .get("checked")
                    .and_then(|fact| fact.get("value"))
                    .and_then(Value::as_bool);
                if current == Some(expected) {
                    continue;
                }
                let action = action_of(&entry, "click")?;
                state_id.get_or_insert(entry.state_id);
                items.push(BatchItemRequest {
                    operation: ActionOperation::Default,
                    action_id: action,
                    value: None,
                    key: None,
                    code: None,
                });
                continue;
            }
            let value = field
                .get("value")
                .and_then(Value::as_str)
                .ok_or_else(|| "browse_fill field needs value or checked".to_owned())?;
            let action = action_of(&entry, "fill")?;
            state_id.get_or_insert(entry.state_id);
            items.push(BatchItemRequest {
                operation: ActionOperation::Default,
                action_id: action,
                value: Some(value.to_owned()),
                key: None,
                code: None,
            });
        }
        let Some(state_id) = state_id else {
            return Ok(json!({ "ok": true, "items": [] }));
        };
        let result = session
            .act_batch(state_id, &items)
            .map_err(|error| error.to_string())?;
        self.refs.clear();
        let ok = result
            .items
            .iter()
            .all(|item| item.attempted && item.dispatch == "acknowledged");
        Ok(json!({
            "ok": ok,
            "state_id": result.state_id,
            "status": result.status,
            "items": result.items,
            "capture_error": result.capture_error,
        }))
    }

    fn select(&mut self, session: &mut BrowserSession, arguments: &Value) -> Result<Value, String> {
        let tab = optional_u64(arguments, "tab")?;
        self.bind_tab(session, tab)?;
        let reference = required_str(arguments, "ref")?;
        let entry = self.resolve(session, &reference)?;
        let value = arguments
            .get("values")
            .and_then(Value::as_array)
            .and_then(|values| values.first())
            .and_then(Value::as_str)
            .or_else(|| arguments.get("value").and_then(Value::as_str))
            .ok_or_else(|| "browse_select needs values or value".to_owned())?;
        let action = action_of(&entry, "select")?;
        let result = session
            .act_with_delta(
                &ActRequest {
                    operation: ActionOperation::Default,
                    state_id: entry.state_id,
                    action_id: action,
                    value: Some(value.to_owned()),
                    key: None,
                    code: None,
                },
                None,
            )
            .map_err(|error| error.to_string())?;
        self.refs.clear();
        Ok(json!({
            "ok": result.dispatch == "acknowledged",
            "dispatch": result.dispatch,
            "effect": result.effect,
            "detail": result.detail,
        }))
    }

    fn eval(
        &mut self,
        session: &mut BrowserSession,
        expression: &str,
        tab: Option<u64>,
    ) -> Result<Value, String> {
        self.bind_tab(session, tab)?;
        let state_id = match session.current_state_id() {
            Some(id) => id,
            None => {
                session
                    .observe_state()
                    .map_err(|error| error.to_string())?
                    .state_id
            }
        };
        let result = session
            .eval(
                state_id,
                &wrap_expression(expression),
                EvalWorld::Main,
                5_000,
                true,
            )
            .map_err(|error| error.to_string())?;
        self.refs.clear();
        serde_json::to_value(&result).map_err(|error| error.to_string())
    }

    fn bind_tab(&mut self, session: &mut BrowserSession, tab: Option<u64>) -> Result<(), String> {
        let Some(tab) = tab else {
            return Ok(());
        };
        let current = session.tabs().map_err(|error| error.to_string())?.current;
        if current != Some(tab) {
            session.switch_tab(tab).map_err(|error| error.to_string())?;
            self.refs.clear();
        }
        Ok(())
    }

    fn resolve(&self, session: &BrowserSession, reference: &str) -> Result<BrowseRef, String> {
        self.refs
            .get(reference)
            .filter(|entry| Some(entry.state_id) == session.current_state_id())
            .cloned()
            .ok_or_else(|| format!("unknown ref {reference}; call browse_snapshot before acting"))
    }
}

fn action_of(entry: &BrowseRef, kind: &str) -> Result<u32, String> {
    entry
        .actions
        .iter()
        .find(|(_, candidate)| candidate == kind)
        .map(|(id, _)| *id)
        .ok_or_else(|| format!("ref has no {kind} action"))
}

fn wrap_expression(expression: &str) -> String {
    let trimmed = expression.trim();
    if trimmed.starts_with('(') && (trimmed.contains("=>") || trimmed.starts_with("(function")) {
        format!("({trimmed})()")
    } else {
        trimmed.to_owned()
    }
}

fn required_str(arguments: &Value, key: &str) -> Result<String, String> {
    arguments
        .get(key)
        .and_then(Value::as_str)
        .map(ToOwned::to_owned)
        .ok_or_else(|| format!("missing string argument {key}"))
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

pub(crate) type BrowseTool = crate::tools::ToolDeclaration<
    fn(&mut Compat, &mut BrowserSession, &Value) -> Result<Value, String>,
>;
pub(crate) static BROWSE_TOOLS: std::sync::LazyLock<Vec<BrowseTool>> = std::sync::LazyLock::new(
    || {
        vec![
            BrowseTool::new(
                json!({
                    "name": "browse_status",
                    "description": "Browse-compatible status: tabs and the current tab.",
                    "inputSchema": { "type": "object", "properties": {}, "additionalProperties": false }
                }),
                |_, session, _| Compat::status(session),
            ),
            BrowseTool::new(
                json!({
                    "name": "browse_navigate",
                    "description": "Navigate and wait for document load. waitUntil=settle also runs the bounded state wait and returns wait_status.",
                    "inputSchema": {
                        "type": "object",
                        "properties": {
                            "url": { "type": "string" },
                            "tab": { "type": "integer", "minimum": 0 },
                            "waitUntil": { "type": "string", "enum": ["load", "settle"] }
                        },
                        "required": ["url"],
                        "additionalProperties": false
                    }
                }),
                |compat, session, arguments| {
                    let url = required_str(arguments, "url")?;
                    let tab = optional_u64(arguments, "tab")?;
                    compat.navigate(session, &url, tab, arguments["waitUntil"] == "settle")
                },
            ),
            BrowseTool::new(
                json!({
                    "name": "browse_snapshot",
                    "description": "Bounded page snapshot with [ref=eN] handles. Only whole-page scope (body) is supported. Refs die on the next snapshot or action.",
                    "inputSchema": {
                        "type": "object",
                        "properties": {
                            "tab": { "type": "integer", "minimum": 0 },
                            "within": { "type": "string", "enum": ["body"] },
                            "maxItems": { "type": "integer", "minimum": 1, "maximum": 300 }
                        },
                        "additionalProperties": false
                    }
                }),
                |compat, session, arguments| {
                    let tab = optional_u64(arguments, "tab")?;
                    let cap = usize::try_from(optional_u64(arguments, "maxItems")?.unwrap_or(150))
                        .unwrap_or(300)
                        .min(300);
                    compat.snapshot(session, tab, cap)
                },
            ),
            BrowseTool::new(
                json!({
                    "name": "browse_click",
                    "description": "Browse-compatible click by a ref from the latest browse_snapshot.",
                    "inputSchema": {
                        "type": "object",
                        "properties": {
                            "tab": { "type": "integer", "minimum": 0 },
                            "ref": { "type": "string" }
                        },
                        "required": ["ref"],
                        "additionalProperties": false
                    }
                }),
                |compat, session, arguments| {
                    let reference = required_str(arguments, "ref")?;
                    let tab = optional_u64(arguments, "tab")?;
                    compat.click(session, &reference, tab)
                },
            ),
            BrowseTool::new(
                json!({
                    "name": "browse_fill",
                    "description": "Browse-compatible fill: fields with ref plus value or checked. Selector fields are unsupported; use refs.",
                    "inputSchema": {
                        "type": "object",
                        "properties": {
                            "tab": { "type": "integer", "minimum": 0 },
                            "fields": {
                                "type": "array",
                                "minItems": 1,
                                "items": {
                                    "type": "object",
                                    "properties": {
                                        "ref": { "type": "string" },
                                        "value": { "type": "string" },
                                        "checked": { "type": "boolean" },
                                        "selector": { "type": "string" }
                                    },
                                    "additionalProperties": false
                                }
                            }
                        },
                        "required": ["fields"],
                        "additionalProperties": false
                    }
                }),
                Compat::fill,
            ),
            BrowseTool::new(
                json!({
                    "name": "browse_select",
                    "description": "Browse-compatible select by ref with values or value.",
                    "inputSchema": {
                        "type": "object",
                        "properties": {
                            "tab": { "type": "integer", "minimum": 0 },
                            "ref": { "type": "string" },
                            "values": { "type": "array", "items": { "type": "string" } },
                            "value": { "type": "string" }
                        },
                        "required": ["ref"],
                        "additionalProperties": false
                    }
                }),
                Compat::select,
            ),
            BrowseTool::new(
                json!({
                    "name": "browse_eval",
                    "description": "Browse-compatible evaluation in the page main world. Arrow functions are called; plain expressions are evaluated as-is.",
                    "inputSchema": {
                        "type": "object",
                        "properties": {
                            "tab": { "type": "integer", "minimum": 0 },
                            "expression": { "type": "string" }
                        },
                        "required": ["expression"],
                        "additionalProperties": false
                    }
                }),
                |compat, session, arguments| {
                    let expression = required_str(arguments, "expression")?;
                    let tab = optional_u64(arguments, "tab")?;
                    compat.eval(session, &expression, tab)
                },
            ),
            BrowseTool::new(
                json!({
                    "name": "browse_tabs",
                    "description": "Browse-compatible tab list.",
                    "inputSchema": { "type": "object", "properties": {}, "additionalProperties": false }
                }),
                |_, session, _| Compat::tabs(session),
            ),
        ]
    },
);
