//! Pre-dispatch refusals can describe the stored page, never rebind the request.
use super::{
    ActionError, ActionView, BrowserSession, SessionError, action_view, changes::observed,
};
use serde::Serialize;
use state_core::coverage::Coverage;
use state_core::ids::NodeRef;
use state_core::projection::RegionKind;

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
    pub(crate) fn action_error(
        &self,
        error: &SessionError,
        state_id: u64,
        action_id: u32,
    ) -> String {
        let SessionError::Action(ActionError::Obstructed {
            node,
            hit,
            attempts,
        }) = error
        else {
            return error.to_string();
        };
        let context = self.hit_context(state_id, *node, *hit);
        serde_json::json!({
            "error":"target_obstructed",
            "detail":if context.is_some() {"point is covered by a different node"} else {"target hit not verified; unknown hit context"},
            "dispatch":"not_sent",
            "state_id":state_id,
            "action_id":action_id,
            "attempts":attempts,
            "stored_context":context
        })
        .to_string()
    }

    // The hit was sampled during preparation. Its ancestry and labels were
    // observed earlier: never describe them as live, or infer a dismissal.
    fn hit_context(&self, state_id: u64, node: NodeRef, hit: NodeRef) -> Option<serde_json::Value> {
        let record = self.observed_dom()?;
        if record.handle.state_id != state_id
            || node.target() != hit.target()
            || node.frame() != hit.frame()
            || node.document_epoch() != hit.document_epoch()
        {
            return None;
        }
        let doc = record.state.document(hit.target(), hit.frame())?;
        let mut index = doc.index_of(hit)?;
        let mut context = serde_json::json!({
            "observation_id":record.handle.observation_id,
            "hit_tag":doc.node(index)?.node_name.chars().take(48).collect::<String>()
        });
        loop {
            let ancestor = doc.node(index)?;
            if let Some(region) = record
                .projection
                .regions
                .iter()
                .find(|r| r.kind == RegionKind::Dialog && r.node_ref == ancestor.node_ref)
            {
                let name = region.name.as_deref();
                context["dialog"] = serde_json::json!({
                    "region":region.id.get(),
                    "name":name.map(|s| s.chars().take(120).collect::<String>()),
                    "clipped":name.is_some_and(|s|s.chars().nth(120).is_some()),
                    "aria_modal":ancestor.attributes.get("aria-modal").and_then(|v| v.parse::<bool>().ok()),
                });
                break;
            }
            let Some(parent) = doc.parents()[index as usize] else {
                break;
            };
            index = parent;
        }
        Some(context)
    }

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
