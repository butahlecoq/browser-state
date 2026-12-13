//! Sparse witnesses, not a patch or proof that an input caused a transition.
use super::evidence::{Attempt, Selection, VALUE_LIMIT};
use serde::Serialize;
use state_core::content::ContentChanges;
use state_core::coverage::Coverage;
use state_core::ids::NodeRef;
use state_core::projection::{ProjectedAction, ProjectionActionKind, live_control_value};
use state_core::state::{AxNode, CanonicalState};
use std::collections::BTreeSet;

use super::{ActionCapture, DispatchStatus, ObservationRecord, epoch_key};
mod summary;
pub use summary::ChangeSummary;

const LIMIT: usize = 6;
const NAME_LIMIT: usize = 48;

/// Shared observation endpoints for rendered content evidence.
#[derive(Clone, PartialEq, Eq, Debug, Serialize)]
pub struct ContentView {
    from_observation_id: u64,
    to_observation_id: u64,
    source: &'static str,
    #[serde(flatten)]
    changes: ContentChanges,
}

#[derive(Default)]
pub(super) struct Changes {
    pub controls: Option<ControlChanges>,
    pub content: Option<ContentView>,
    pub selections: Option<SelectionChanges>,
}

/// Other surviving selects with different known scalar values.
#[derive(Clone, PartialEq, Eq, Debug, Serialize)]
pub struct SelectionChanges {
    from_observation_id: u64,
    to_observation_id: u64,
    source: &'static str,
    items: Vec<SelectionChange>,
    omitted: usize,
}

#[derive(Clone, PartialEq, Eq, Debug, Serialize)]
struct SelectionChange {
    #[serde(flatten)]
    selection: Selection,
    from: String,
    to: String,
}

impl SelectionChanges {
    fn compare(
        old: &ObservationRecord,
        new: &ObservationRecord,
        targets: &BTreeSet<u32>,
    ) -> Option<Self> {
        let peers: BTreeSet<_> = old
            .projection
            .actions
            .iter()
            .filter(|a| a.kind == ProjectionActionKind::Select && !targets.contains(&a.id.get()))
            .map(|a| a.node_ref)
            .collect();
        let mut items = Vec::new();
        let mut omitted = 0;
        for action in &new.projection.actions {
            if action.kind != ProjectionActionKind::Select || !peers.contains(&action.node_ref) {
                continue;
            }
            let Some((before, after)) = old
                .state
                .node(action.node_ref)
                .zip(new.state.node(action.node_ref))
            else {
                continue;
            };
            if !after.node_name.eq_ignore_ascii_case("select")
                || before.node_name != after.node_name
            {
                continue;
            }
            let Some(((from, _), (to, _))) =
                live_control_value(before).zip(live_control_value(after))
            else {
                continue;
            };
            if from == to {
                continue;
            }
            // Never show two indistinguishable clipped values as a transition.
            if items.len() >= 3
                || from.chars().nth(VALUE_LIMIT).is_some()
                || to.chars().nth(VALUE_LIMIT).is_some()
            {
                omitted += 1;
                continue;
            }
            items.push(SelectionChange {
                selection: Selection::observed(action, action.selected_label(after)),
                from: from.to_owned(),
                to: to.to_owned(),
            });
        }
        (!items.is_empty() || omitted > 0).then_some(Self {
            from_observation_id: old.handle.observation_id,
            to_observation_id: new.handle.observation_id,
            source: "current-value",
            items,
            omitted,
        })
    }
}

/// Known changes on controls addressable in the returned state.
#[derive(Clone, PartialEq, Eq, Debug, Serialize)]
pub struct ControlChanges {
    from_observation_id: u64,
    to_observation_id: u64,
    source: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    focused_action: Option<ActionHint>,
    items: Vec<Transition>,
    omitted: usize,
}

#[derive(Clone, PartialEq, Eq, Debug, Serialize)]
struct ActionHint {
    next_action_id: u32,
    #[serde(skip_serializing_if = "String::is_empty")]
    name: String,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    name_truncated: bool,
}

impl ActionHint {
    fn new(action: &ProjectedAction) -> Self {
        // The corresponding action can fall outside the next view's cap.
        let mut name = action.name.chars();
        Self {
            next_action_id: action.id.get(),
            name: name.by_ref().take(NAME_LIMIT).collect(),
            name_truncated: name.next().is_some(),
        }
    }
}

#[derive(Clone, PartialEq, Eq, Debug, Serialize)]
struct Transition {
    #[serde(flatten)]
    action: ActionHint,
    property: &'static str,
    from: &'static str,
    to: &'static str,
}

pub(super) fn observed(record: &ObservationRecord) -> bool {
    record.context.freshness.is_observed()
        && record.handle.dirty_scopes.is_empty()
        && matches!(
            record.context.coverage,
            Coverage::CompleteInScope | Coverage::Partial
        )
}

pub(super) fn comparable(old: &ObservationRecord, new: &ObservationRecord) -> bool {
    observed(old)
        && observed(new)
        && !new.checkpoint_required
        && old.context.scope == new.context.scope
        && old.projection.algorithm == new.projection.algorithm
        && epoch_key(&old.state) == epoch_key(&new.state)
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
    pub(super) fn changes<'a>(&self, attempts: impl IntoIterator<Item = &'a Attempt>) -> Changes {
        let mut acknowledged = false;
        let mut targets = BTreeSet::new();
        for attempt in attempts {
            targets.insert(attempt.action_id);
            match attempt.dispatch {
                DispatchStatus::Unknown => return Changes::default(),
                DispatchStatus::Acknowledged => acknowledged = true,
                DispatchStatus::NotSent | DispatchStatus::Sent => {}
            }
        }
        let Some((old, new)) = self.before().zip(self.after()) else {
            return Changes::default();
        };
        if !acknowledged || !comparable(old, new) {
            return Changes::default();
        }
        let mut changes = ContentChanges::default();
        for doc in new.state.documents() {
            if let Some(previous) = old.state.document(doc.target(), doc.frame()) {
                changes.compare(previous, doc);
            }
        }
        Changes {
            selections: SelectionChanges::compare(old, new, &targets),
            controls: ControlChanges::compare(old, new),
            content: (!changes.is_empty()).then_some(ContentView {
                from_observation_id: old.handle.observation_id,
                to_observation_id: new.handle.observation_id,
                source: "rendered-text",
                changes,
            }),
        }
    }
}

impl ControlChanges {
    fn compare(old: &ObservationRecord, new: &ObservationRecord) -> Option<Self> {
        let mut items = Vec::new();
        let mut omitted = 0;
        let mut focused = None;
        let mut ambiguous = false;
        let mut seen = std::collections::BTreeSet::new();
        for action in &new.projection.actions {
            let id = action.node_ref;
            if !seen.insert(id) {
                continue;
            }
            let Some(after) = control(&new.state, id) else {
                continue;
            };
            // AX commonly omits focused=false. Report only a positive observation,
            // never a fabricated transition. Multiple actions may share one node.
            if flag(after, "focused") == Some("true") {
                ambiguous |= focused.replace(action).is_some();
            }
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
                    items.push(Transition {
                        action: ActionHint::new(action),
                        property,
                        from,
                        to,
                    });
                }
            }
        }
        let focused_action = focused.filter(|_| !ambiguous).map(ActionHint::new);
        (!items.is_empty() || focused_action.is_some()).then_some(ControlChanges {
            from_observation_id: old.handle.observation_id,
            to_observation_id: new.handle.observation_id,
            source: "accessibility-property",
            focused_action,
            items,
            omitted,
        })
    }
}
