//! Sparse AX witnesses, not a patch or proof that an input caused a transition.
use serde::Serialize;
use state_core::coverage::Coverage;
use state_core::ids::NodeRef;
use state_core::state::{AxNode, CanonicalState};

use super::{ActionCapture, DispatchStatus, ObservationRecord, epoch_key};

const LIMIT: usize = 6;
const NAME_LIMIT: usize = 48;

/// Known changes on controls addressable in the returned state.
#[derive(Clone, PartialEq, Eq, Debug, Serialize)]
pub struct ControlChanges {
    from_observation_id: u64,
    to_observation_id: u64,
    source: &'static str,
    items: Vec<Transition>,
    omitted: usize,
}

#[derive(Clone, PartialEq, Eq, Debug, Serialize)]
struct Transition {
    next_action_id: u32,
    #[serde(skip_serializing_if = "String::is_empty")]
    name: String,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    name_truncated: bool,
    property: &'static str,
    from: &'static str,
    to: &'static str,
}

fn observed(record: &ObservationRecord) -> bool {
    record.context.freshness.is_observed()
        && record.handle.dirty_scopes.is_empty()
        && matches!(
            record.context.coverage,
            Coverage::CompleteInScope | Coverage::Partial
        )
}

fn control(state: &CanonicalState, id: NodeRef) -> Option<&AxNode> {
    let doc = state.document(id.target(), id.frame())?;
    let node = doc.node(doc.index_of(id)?)?;
    let ax = state
        .ax()
        .by_id_in(id.target(), id.frame(), node.ax_node_id.as_ref()?)?;
    (!ax.ignored && ax.backend_node_id == Some(id.backend_node_id())).then_some(ax)
}

fn flag(ax: &AxNode, key: &str) -> Option<&'static str> {
    match ax.properties.get(key)?.as_str() {
        "true" => Some("true"),
        "false" => Some("false"),
        "mixed" if matches!(key, "checked" | "pressed") => Some("mixed"),
        _ => None,
    }
}

impl ActionCapture<'_> {
    pub(super) fn control_changes(
        &self,
        dispatches: impl IntoIterator<Item = DispatchStatus>,
    ) -> Option<ControlChanges> {
        let mut acknowledged = false;
        for dispatch in dispatches {
            match dispatch {
                DispatchStatus::Unknown => return None,
                DispatchStatus::Acknowledged => acknowledged = true,
                DispatchStatus::NotSent | DispatchStatus::Sent => {}
            }
        }
        let (old, new) = self.before().zip(self.after())?;
        if !acknowledged
            || !observed(old)
            || !observed(new)
            || new.checkpoint_required
            || epoch_key(&old.state) != epoch_key(&new.state)
        {
            return None;
        }
        let mut items = Vec::new();
        let mut omitted = 0;
        let mut seen = std::collections::BTreeSet::new();
        for action in &new.projection.actions {
            let id = action.node_ref;
            if !seen.insert(id) {
                continue;
            }
            let Some(after) = control(&new.state, id) else {
                continue;
            };
            let Some(before) = control(&old.state, id) else {
                continue;
            };
            if before.role.is_none() || before.role != after.role {
                continue;
            }
            for property in ["checked", "selected", "expanded", "pressed"] {
                let Some((from, to)) = flag(before, property).zip(flag(after, property)) else {
                    continue;
                };
                if from == to {
                    continue;
                }
                if items.len() == LIMIT {
                    omitted += 1;
                } else {
                    // The corresponding action can fall outside the next view's cap.
                    let mut name = action.name.chars();
                    items.push(Transition {
                        next_action_id: action.id.get(),
                        name: name.by_ref().take(NAME_LIMIT).collect(),
                        name_truncated: name.next().is_some(),
                        property,
                        from,
                        to,
                    });
                }
            }
        }
        (!items.is_empty()).then_some(ControlChanges {
            from_observation_id: old.handle.observation_id,
            to_observation_id: new.handle.observation_id,
            source: "accessibility-property",
            items,
            omitted,
        })
    }
}
