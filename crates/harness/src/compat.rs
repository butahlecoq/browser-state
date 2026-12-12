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

use crate::session::{ActRequest, BatchItemRequest, BrowserSession};

#[derive(Clone)]
struct RefEntry {
    state_id: u64,
    entity: u32,
    actions: Vec<(u32, String)>,
}

/// Snapshot-scoped refs and the state they were minted from.
#[derive(Default)]
pub struct Compat {
    refs: BTreeMap<String, RefEntry>,
    next_ref: u32,
    state_id: u64,
}

impl Compat {
    /// Dispatches one browse-shaped tool call.
    pub fn handle(
        &mut self,
        name: &str,
        arguments: &Value,
        session: &mut BrowserSession,
    ) -> Result<Value, String> {
        match name {
            "browse_status" => Self::status(session),
            "browse_navigate" => {
                let url = required_str(arguments, "url")?;
                let tab = optional_u64(arguments, "tab")?;
                self.navigate(session, &url, tab)
            }
            "browse_snapshot" => {
                let tab = optional_u64(arguments, "tab")?;
                let cap = usize::try_from(optional_u64(arguments, "maxItems")?.unwrap_or(150))
                    .unwrap_or(300)
                    .min(300);
                self.snapshot(session, tab, cap)
            }
            "browse_click" => {
                let reference = required_str(arguments, "ref")?;
                let tab = optional_u64(arguments, "tab")?;
                self.click(session, &reference, tab)
            }
            "browse_fill" => self.fill(session, arguments),
            "browse_select" => self.select(session, arguments),
            "browse_eval" => {
                let expression = required_str(arguments, "expression")?;
                let tab = optional_u64(arguments, "tab")?;
                self.eval(session, &expression, tab)
            }
            "browse_tabs" => Self::tabs(session),
            other => Err(format!("unknown browse tool {other}")),
        }
    }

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
    ) -> Result<Value, String> {
        self.bind_tab(session, tab)?;
        let observed = session
            .navigate_state(url)
            .map_err(|error| error.to_string())?;
        self.state_id = observed.state_id;
        self.refs.clear();
        let tabs = session.tabs().map_err(|error| error.to_string())?;
        Ok(json!({
            "tab": tabs.current,
            "url": observed.url,
            "title": observed.title,
            "state_id": observed.state_id,
            "observation_id": observed.observation_id,
        }))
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
        self.state_id = view.state_id;
        self.refs.clear();
        self.next_ref = 1;

        let mut lines = vec![format!("# {} — {}", view.title, view.url)];
        for entity in &view.entities {
            let label = entity.label.clone().unwrap_or_default();
            let actions = entity
                .actions
                .iter()
                .filter_map(|id| {
                    view.actions
                        .iter()
                        .find(|action| action.id == *id)
                        .map(|action| (action.id, action.kind.clone()))
                })
                .collect::<Vec<_>>();
            if actions.is_empty() {
                if !label.is_empty() {
                    lines.push(format!("- {} \"{}\"", entity.role, label));
                }
                continue;
            }
            let reference = format!("e{}", self.next_ref);
            self.next_ref += 1;
            self.refs.insert(
                reference.clone(),
                RefEntry {
                    state_id: view.state_id,
                    entity: entity.id,
                    actions,
                },
            );
            lines.push(format!(
                "- {} \"{}\" [ref={}]",
                entity.role, label, reference
            ));
        }
        let tabs = session.tabs().map_err(|error| error.to_string())?;
        Ok(json!({
            "tab": tabs.current,
            "url": view.url,
            "title": view.title,
            "state_id": view.state_id,
            "observation_id": view.observation_id,
            "snapshot": lines.join("\n"),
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
        let entry = self.resolve(reference)?;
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
        self.after_act(&result);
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
            let entry = self.resolve(reference)?;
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
        if let Some(next) = &result.next {
            self.state_id = next.state_id;
        }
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
        let entry = self.resolve(&reference)?;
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
        self.after_act(&result);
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
        let state_id = if self.state_id == 0 {
            let observed = session.observe_state().map_err(|error| error.to_string())?;
            self.state_id = observed.state_id;
            self.state_id
        } else {
            self.state_id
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
        self.state_id = result.state_id;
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
            self.state_id = 0;
        }
        Ok(())
    }

    fn resolve(&self, reference: &str) -> Result<RefEntry, String> {
        self.refs
            .get(reference)
            .cloned()
            .ok_or_else(|| format!("unknown ref {reference}; call browse_snapshot before acting"))
    }

    fn after_act(&mut self, result: &crate::session::ActResult) {
        if let Some(next) = &result.next {
            self.state_id = next.state_id;
        }
        self.refs.clear();
    }
}

fn action_of(entry: &RefEntry, kind: &str) -> Result<u32, String> {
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

/// Browse-shaped tool definitions, appended to the MCP catalog.
#[must_use]
#[allow(
    clippy::too_many_lines,
    reason = "the browse-compatible catalog is one explicit table"
)]
pub fn tool_definitions() -> Vec<Value> {
    vec![
        json!({
            "name": "browse_status",
            "description": "Browse-compatible status: tabs and the current tab.",
            "inputSchema": { "type": "object", "properties": {}, "additionalProperties": false }
        }),
        json!({
            "name": "browse_navigate",
            "description": "Browse-compatible navigation. Returns the tab, url, title, state_id, and observation_id.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "url": { "type": "string" },
                    "tab": { "type": "integer", "minimum": 0 },
                    "waitUntil": { "type": "string" }
                },
                "required": ["url"],
                "additionalProperties": false
            }
        }),
        json!({
            "name": "browse_snapshot",
            "description": "Browse-compatible snapshot: a bounded tree with snapshot-scoped [ref=eN] handles. Refs die on the next snapshot or action.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "tab": { "type": "integer", "minimum": 0 },
                    "within": { "type": "string" },
                    "maxItems": { "type": "integer", "minimum": 1, "maximum": 300 }
                },
                "additionalProperties": false
            }
        }),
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
        json!({
            "name": "browse_tabs",
            "description": "Browse-compatible tab list.",
            "inputSchema": { "type": "object", "properties": {}, "additionalProperties": false }
        }),
    ]
}
