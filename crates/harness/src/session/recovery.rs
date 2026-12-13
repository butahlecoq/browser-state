//! A rejected pin can describe the stored page, never rebind the request.
use super::{ActionView, BrowserSession, action_view, changes::observed};
use serde::Serialize;
use state_core::coverage::Coverage;

#[derive(Serialize)]
#[serde(tag = "mode", rename_all = "snake_case")]
enum Recovery {
    Refresh {
        reason: &'static str,
        next: &'static str,
    },
    Stored {
        state_id: u64,
        observation_id: u64,
        coverage: Coverage,
        #[serde(skip_serializing_if = "Vec::is_empty")]
        actions: Vec<ActionView>,
        omitted_actions: usize,
        next: &'static str,
    },
}

impl BrowserSession {
    pub(crate) fn pin_error(&self, requested: u64, include_actions: bool) -> Option<String> {
        let current = self.ledger.current();
        if current.is_some_and(|r| r.handle.state_id == requested) {
            return None;
        }
        let refresh = |reason| Recovery::Refresh {
            reason,
            next: "state_observe(refresh=true)",
        };
        let recovery = match current {
            None => refresh("no state is available"),
            Some(_) if self.ledger.capture_pending() => refresh("capture failed"),
            Some(r)
                if !observed(r) || r.checkpoint_required || r.handle.navigation_error.is_some() =>
            {
                refresh("unusable observation")
            }
            Some(r) => {
                let mut actions = Vec::new();
                if include_actions {
                    let mut remaining = 768;
                    for action in r.projection.actions.iter().take(3) {
                        let view = action_view(action);
                        let cost =
                            serde_json::to_vec(&view).map_or(usize::MAX, |bytes| bytes.len());
                        if cost > remaining {
                            break;
                        }
                        remaining -= cost;
                        actions.push(view);
                    }
                }
                Recovery::Stored {
                    state_id: r.handle.state_id,
                    observation_id: r.handle.observation_id,
                    coverage: r.context.coverage,
                    omitted_actions: r.projection.actions.len() - actions.len(),
                    actions,
                    next: "Recheck intent against the current page. Discard old IDs; use state_find for other targets.",
                }
            }
        };
        Some(
            serde_json::json!({
                "error":format!("state {requested} is not the current state"),
                "request_executed":false,
                "recovery":recovery
            })
            .to_string(),
        )
    }
}
