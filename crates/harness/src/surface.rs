//! Bounded structural delivery of one captured state.
//!
//! The full snapshot is the addressing contract: every region, entity, fact,
//! and action id stays available. `state_core::bounded` chooses which part of
//! that contract one compact delivery carries. This module only formats that
//! result: action lines, run collapse, and the human-readable hint.
//!
//! A hidden action or fact always has a reason and a count in `omissions`.
//! The caller can expand one region or search the stored projection by text;
//! `state_read` returns one entity's facts. Neither touches the browser.

use std::collections::BTreeMap;

use serde::Serialize;
use state_core::api::{Envelope, ReadBinding, ReadContext, ReadRegistry};
use state_core::bounded::{
    self, ActionDelivery, BoundedError, BoundedObservation, RegionDelivery, Selection,
};
use state_core::delivery::{FactPolicy, display_fact};
use state_core::projection::Projection;

use crate::session::{EntitySummary, ObservedState, RegionView, SnapshotView, action_view};

/// Default number of actions on the first observation.
pub const DEFAULT_CAP: usize = 24;
/// Largest initial/next compact observation; expansions can be larger.
pub const MAX_OBSERVE_CAP: usize = 32;
/// Default number of actions in one expansion.
pub const DEFAULT_EXPAND_CAP: usize = 120;
/// Largest run shown in full before it is collapsed.
const MAX_RUN: usize = 4;

/// A region summary in a compact observation.
pub type RegionSummary = RegionDelivery;

/// One readable, non-action fact preview.
#[derive(Clone, PartialEq, Eq, Debug, Serialize)]
pub struct DataPreview {
    /// Owning entity.
    pub entity: u32,
    /// Owning region.
    pub region: u32,
    /// Entity label, when known.
    pub label: Option<String>,
    /// Short readable value: cells, price, or text.
    pub text: String,
}

/// One form-control state preview.
#[derive(Clone, PartialEq, Eq, Debug, Serialize)]
pub struct ControlPreview {
    /// Owning entity.
    pub entity: u32,
    /// Owning region.
    pub region: u32,
    /// Accessible role.
    pub role: String,
    /// Action name or entity label.
    pub name: String,
    /// Current value, when known.
    pub value: Option<String>,
    /// Expanded state, when known.
    pub expanded: Option<bool>,
    /// Selected/checked state, when known.
    pub selected: Option<bool>,
    /// Disabled state, when known.
    pub disabled: Option<bool>,
    /// Visibility fact, when known.
    pub visibility: Option<String>,
}

/// One explicit omission from the delivered surface.
#[derive(Clone, PartialEq, Eq, Debug, Serialize)]
pub struct OmissionView {
    /// `action`, `fact`, or `truncation`.
    pub kind: String,
    /// Why the item was hidden.
    pub reason: String,
    /// How many items share this reason.
    pub count: usize,
}

/// A compact observation of the current state.
#[derive(Clone, PartialEq, Eq, Debug, Serialize)]
pub struct ObserveView {
    /// Mandatory state, observation, coverage, freshness, and truncation.
    pub envelope: Envelope,
    /// Opaque state id for `state_act`.
    pub state_id: u64,
    /// Delivery version, distinct from `state_id`.
    pub observation_id: u64,
    /// Current page URL.
    pub url: String,
    /// Current page title.
    pub title: String,
    /// Number of action lines in `surface`.
    pub shown: usize,
    /// Total actions in the captured state.
    pub total_actions: usize,
    /// Regions in document order.
    pub regions: Vec<RegionSummary>,
    /// A bounded preview of entities carrying readable data.
    pub data: Vec<DataPreview>,
    /// A bounded preview of form controls and their current state.
    pub controls: Vec<ControlPreview>,
    /// Page-order action lines. Newlines separate entries.
    pub surface: String,
    /// Explicit capture gaps.
    pub issues: Vec<String>,
    /// Scopes that were not fresh at capture time.
    pub dirty_scopes: Vec<String>,
    /// Navigation did not reach a complete document, if that is why this state
    /// exists.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub navigation_error: Option<String>,
    /// Every hidden action or fact, with a reason and a count.
    pub omissions: Vec<OmissionView>,
    /// How to see more.
    pub hint: String,
}

/// The result of expanding one region or searching the surface.
#[derive(Clone, PartialEq, Eq, Debug, Serialize)]
pub struct ExpandView {
    /// Mandatory state, observation, coverage, freshness, and truncation.
    pub envelope: Envelope,
    /// Opaque state id the expansion came from.
    pub state_id: u64,
    /// Delivery version, distinct from `state_id`.
    pub observation_id: u64,
    /// Expanded region, when the request named one.
    pub region: Option<u32>,
    /// Search text, when the request was a query.
    pub query: Option<String>,
    /// Continuation token this page resumed from.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cursor: Option<String>,
    /// Number of actions that matched.
    pub matched: usize,
    /// Number of action lines in `surface`.
    pub shown: usize,
    /// Matching action lines in page order.
    pub surface: String,
    /// Every hidden action or fact, with a reason and a count.
    pub omissions: Vec<OmissionView>,
    /// How to narrow or widen the result.
    pub hint: String,
}

/// Render the full compatibility snapshot for a pinned handle.
///
/// This is the full form; [`observe`] is the compact form. Both render the
/// same captured state and never re-capture.
pub(crate) fn full(observed: &ObservedState, projection: &Projection) -> SnapshotView {
    SnapshotView {
        state_id: observed.state_id,
        observation_id: observed.observation_id,
        url: observed.url.clone(),
        title: observed.title.clone(),
        regions: projection
            .regions
            .iter()
            .map(|region| RegionView {
                id: region.id.get(),
                kind: region.kind.as_str().to_owned(),
                name: region.name.clone(),
                entities: region.entities.iter().map(|id| id.get()).collect(),
            })
            .collect(),
        entities: projection
            .entities
            .iter()
            .map(|entity| EntitySummary {
                id: entity.id.get(),
                region: entity.region.get(),
                role: entity.role.clone(),
                label: entity.label.clone(),
                actions: entity.actions.iter().map(|id| id.get()).collect(),
            })
            .collect(),
        actions: projection.actions.iter().map(action_view).collect(),
        global: projection
            .global
            .iter()
            .map(|change| format!("{:?}: {}", change.kind, change.detail))
            .collect(),
        issues: observed.issues.clone(),
        dirty_scopes: observed.dirty_scopes.clone(),
        navigation_error: observed.navigation_error.clone(),
    }
}

/// Build a compact observation without touching the browser.
pub fn observe(
    observed: &ObservedState,
    projection: &Projection,
    context: &ReadContext,
    binding: &ReadBinding,
    policy: FactPolicy,
    cap: usize,
    registry: &mut ReadRegistry,
) -> Result<ObserveView, BoundedError> {
    let selected = bounded::select(projection, &Selection::All)?;
    let bounded = bounded::deliver(
        projection, context, binding, &selected, policy, cap, registry,
    )?;
    let (surface, shown, mut omissions, collapsed) = format_actions(&bounded.actions, true);
    add_cap_omission(&bounded, &mut omissions);
    let mut envelope = bounded.envelope;
    mark_collapsed(&mut envelope, collapsed > 0);
    let data = data_previews(projection);
    let controls = control_previews(projection);
    let hint = if bounded.total_actions > bounded.shown {
        "Use state_expand with region=<id> or query=<visible text> to see more. \
         Use state_entities for text-only table/list rows, and state_read \
         entity_id=<id> for one entity's facts."
            .to_owned()
    } else {
        "Use state_entities for text-only table/list rows, and state_read \
         entity_id=<id> for one entity's facts."
            .to_owned()
    };
    Ok(ObserveView {
        state_id: envelope.state_id.get(),
        observation_id: envelope.observation_id.get(),
        envelope,
        url: observed.url.clone(),
        title: observed.title.clone(),
        shown,
        total_actions: bounded.total_actions,
        regions: bounded.regions,
        data,
        controls,
        surface,
        issues: observed.issues.clone(),
        dirty_scopes: observed.dirty_scopes.clone(),
        navigation_error: observed.navigation_error.clone(),
        omissions,
        hint,
    })
}

/// One expansion request: a region, a text search, or a continuation cursor.
#[derive(Clone, Copy, Debug)]
pub struct ExpandRequest<'a> {
    /// Region to expand.
    pub region: Option<u32>,
    /// Substring to search for.
    pub query: Option<&'a str>,
    /// Continuation token from an earlier envelope.
    pub cursor: Option<&'a str>,
    /// Maximum actions on this page.
    pub cap: usize,
}

/// Expand one region, search the stored projection, or continue a cursor.
///
/// Exactly one of `region`, `query`, or `cursor` must be present. This function
/// reads the stored projection, so it never observes or mutates the browser.
pub fn expand(
    projection: &Projection,
    context: &ReadContext,
    binding: &ReadBinding,
    policy: FactPolicy,
    request: ExpandRequest<'_>,
    registry: &mut ReadRegistry,
) -> Result<ExpandView, BoundedError> {
    let ExpandRequest {
        region,
        query,
        cursor,
        cap,
    } = request;
    let modes = usize::from(region.is_some())
        + usize::from(query.is_some())
        + usize::from(cursor.is_some());
    if modes != 1 {
        return Err(BoundedError::Invalid(
            "expand needs exactly one of region, query, or cursor".to_owned(),
        ));
    }
    let (bounded, selected_region, selected_query) = if let Some(token) = cursor {
        let offset = registry.resume_str(token, binding)?;
        let selected = bounded::select(projection, &Selection::All)?;
        let bounded = bounded::deliver_from(
            projection, context, binding, &selected, policy, offset, cap, registry,
        )?;
        (bounded, None, None)
    } else {
        let selection = match (region, query) {
            (Some(region), None) => {
                Selection::Region(state_core::projection::RegionId::new(region))
            }
            (None, Some(query)) => Selection::Query(query.to_owned()),
            _ => unreachable!("exactly one of region or query was checked"),
        };
        let selected = bounded::select(projection, &selection)?;
        let bounded = bounded::deliver_window(
            projection,
            context,
            binding,
            &selected,
            policy,
            bounded::PageWindow::final_page(cap),
            registry,
        )?;
        (bounded, region, query.map(ToOwned::to_owned))
    };
    let (surface, shown, mut omissions, _) = format_actions(&bounded.actions, false);
    add_cap_omission(&bounded, &mut omissions);
    let hint = if bounded.envelope.next_cursor.is_some() {
        "More results remain; pass envelope.next_cursor to state_expand to continue.".to_owned()
    } else if bounded.total_actions == 0 {
        match selected_region {
            Some(region) => format!(
                "No actions in region {region}; use state_entities region={region} to read its text entities."
            ),
            None => {
                "No matching actions; use state_entities query=<text> for text entities.".to_owned()
            }
        }
    } else if bounded.total_actions > bounded.shown {
        format!(
            "{} more matches; narrow the query or raise cap.",
            bounded.total_actions - bounded.shown
        )
    } else {
        "Use state_observe to return to the bounded surface.".to_owned()
    };
    let envelope = bounded.envelope;
    Ok(ExpandView {
        state_id: envelope.state_id.get(),
        observation_id: envelope.observation_id.get(),
        envelope,
        region: selected_region,
        query: selected_query,
        cursor: cursor.map(ToOwned::to_owned),
        matched: bounded.total_actions,
        shown,
        surface,
        omissions,
        hint,
    })
}

fn control_previews(projection: &Projection) -> Vec<ControlPreview> {
    const LIMIT: usize = 20;
    let mut previews = Vec::new();
    for entity in &projection.entities {
        let stateful = entity.facts.contains_key("value")
            || entity.facts.contains_key("checked")
            || entity.facts.contains_key("selected")
            || entity.facts.contains_key("expanded")
            || entity.facts.contains_key("aria-expanded");
        let role_stateful = matches!(
            entity.role.as_str(),
            "textbox" | "combobox" | "searchbox" | "select" | "checkbox" | "radio"
        );
        if !stateful && !role_stateful {
            continue;
        }
        let action_name = projection
            .actions
            .iter()
            .find(|action| action.entity == entity.id)
            .map(|action| action.name.clone());
        let name = action_name
            .or_else(|| entity.label.clone())
            .unwrap_or_default();
        if name.trim().is_empty() && !stateful {
            continue;
        }
        let value = entity
            .facts
            .get("value")
            .and_then(|fact| display_fact(&fact.value))
            .filter(|value| !value.trim().is_empty() && value != "unknown");
        let expanded = bool_fact(entity, "expanded").or_else(|| bool_fact(entity, "aria-expanded"));
        let selected = bool_fact(entity, "selected").or_else(|| bool_fact(entity, "checked"));
        let disabled = bool_fact(entity, "disabled");
        let visibility = entity
            .facts
            .get("visibility")
            .and_then(|fact| display_fact(&fact.value))
            .filter(|value| value != "unknown");
        previews.push(ControlPreview {
            entity: entity.id.get(),
            region: entity.region.get(),
            role: entity.role.clone(),
            name: clip(&name, 120),
            value,
            expanded,
            selected,
            disabled,
            visibility,
        });
        if previews.len() >= LIMIT {
            break;
        }
    }
    previews
}

fn bool_fact(entity: &state_core::projection::Entity, name: &str) -> Option<bool> {
    match entity.facts.get(name).map(|fact| &fact.value) {
        Some(state_core::projection::FactValue::Bool(value)) => Some(*value),
        _ => None,
    }
}

fn data_previews(projection: &Projection) -> Vec<DataPreview> {
    const LIMIT: usize = 12;
    let mut previews = Vec::new();
    for entity in &projection.entities {
        if matches!(
            entity.role.as_str(),
            "button" | "textbox" | "checkbox" | "radio" | "combobox" | "select" | "option"
        ) {
            continue;
        }
        let rank = if entity.facts.contains_key("price") || entity.facts.contains_key("prices") {
            0
        } else if entity.facts.contains_key("cells") {
            1
        } else if entity.facts.contains_key("text") {
            2
        } else {
            continue;
        };
        let value = ["price", "prices", "cells", "text"]
            .iter()
            .find_map(|name| {
                entity
                    .facts
                    .get(*name)
                    .and_then(|fact| display_fact(&fact.value))
            });
        let Some(text) = value else {
            continue;
        };
        let text = text.trim();
        if text.is_empty() || text == "unknown" {
            continue;
        }
        previews.push((
            rank,
            DataPreview {
                entity: entity.id.get(),
                region: entity.region.get(),
                label: entity.label.clone(),
                text: clip(text, 160),
            },
        ));
    }
    previews.sort_by_key(|(rank, _)| *rank);
    previews
        .into_iter()
        .take(LIMIT)
        .map(|(_, preview)| preview)
        .collect()
}

fn mark_collapsed(envelope: &mut Envelope, collapsed: bool) {
    if !collapsed {
        return;
    }
    envelope.truncated = true;
    let reason = "long action runs collapsed in the delivered lines";
    envelope.omitted_reason = Some(match envelope.omitted_reason.take() {
        Some(existing) => format!("{existing}; {reason}"),
        None => reason.to_owned(),
    });
}

fn add_cap_omission(bounded: &BoundedObservation, omissions: &mut Vec<OmissionView>) {
    let mut actions = BTreeMap::<String, usize>::new();
    for reason in bounded.omitted_actions.values() {
        *actions.entry(reason.clone()).or_default() += 1;
    }
    for (reason, count) in actions {
        omissions.push(OmissionView {
            kind: "action".to_owned(),
            reason,
            count,
        });
    }
    let mut facts = BTreeMap::<String, usize>::new();
    for region in &bounded.regions {
        for omission in &region.omitted_facts {
            *facts.entry(omission.reason.clone()).or_default() += 1;
        }
    }
    for (reason, count) in facts {
        omissions.push(OmissionView {
            kind: "fact".to_owned(),
            reason,
            count,
        });
    }
}

fn format_actions(
    actions: &[ActionDelivery],
    collapse: bool,
) -> (String, usize, Vec<OmissionView>, usize) {
    let mut lines = Vec::new();
    let mut omissions = Vec::new();
    let mut shown = 0;
    let mut collapsed = 0;
    let mut last_entity = None;

    if collapse {
        type Run<'a> = ((u32, &'static str, String), Vec<&'a ActionDelivery>);
        let mut runs: Vec<Run<'_>> = Vec::new();
        for action in actions {
            let key = (action.region, action.kind.as_str(), action.role.clone());
            if let Some((last_key, run)) = runs.last_mut() {
                if *last_key == key {
                    run.push(action);
                    continue;
                }
            }
            runs.push((key, vec![action]));
        }
        for ((region, _kind, role), run) in runs {
            let (chosen, omitted): (Vec<&ActionDelivery>, usize) = if run.len() <= MAX_RUN {
                (run.clone(), 0)
            } else {
                let mut chosen = run[..3].to_vec();
                chosen.push(run[run.len() - 1]);
                (chosen, run.len() - 4)
            };
            for action in chosen {
                let same_entity = last_entity == Some(action.entity);
                lines.push(action_line(action, !same_entity));
                last_entity = Some(action.entity);
                shown += 1;
            }
            if omitted > 0 {
                let reason = format!("{omitted} more {role} actions in r{region}");
                lines.push(format!("  … {reason} (state_expand region={region})"));
                collapsed += omitted;
                omissions.push(OmissionView {
                    kind: "action".to_owned(),
                    reason,
                    count: omitted,
                });
            }
        }
    } else {
        for action in actions {
            let same_entity = last_entity == Some(action.entity);
            lines.push(action_line(action, !same_entity));
            last_entity = Some(action.entity);
            shown += 1;
        }
    }

    let mut facts = BTreeMap::<String, usize>::new();
    for action in actions {
        for omission in &action.omitted_facts {
            *facts.entry(omission.reason.clone()).or_default() += 1;
        }
    }
    for (reason, count) in facts {
        omissions.push(OmissionView {
            kind: "fact".to_owned(),
            reason,
            count,
        });
    }

    let mut truncations = BTreeMap::<String, usize>::new();
    for action in actions {
        for truncation in &action.truncated_facts {
            *truncations.entry(truncation.reason.clone()).or_default() += 1;
        }
    }
    for (reason, count) in truncations {
        omissions.push(OmissionView {
            kind: "truncation".to_owned(),
            reason,
            count,
        });
    }

    let surface = if lines.is_empty() {
        "(no matching actions)".to_owned()
    } else {
        lines.join("\n")
    };
    (surface, shown, omissions, collapsed)
}

fn action_line(action: &ActionDelivery, facts: bool) -> String {
    let mut parts = vec![
        format!("#{}", action.id),
        format!("e{}", action.entity),
        format!("r{}", action.region),
        action.kind.as_str().to_owned(),
        action.role.clone(),
        json_string(&action.name),
    ];
    let mut printed = vec![action.name.clone()];
    if let Some(label) = label_text(action) {
        printed.push(label.clone());
        parts.push(format!("label={}", json_string(&label)));
    }
    if facts {
        for (name, value) in &action.facts {
            if matches!(name.as_str(), "label" | "text")
                && printed.iter().any(|shown| shown == value)
            {
                continue;
            }
            parts.push(format!("{name}={}", json_string(value)));
        }
    }
    parts.join(" ")
}

fn label_text(action: &ActionDelivery) -> Option<String> {
    let structural = matches!(
        action.role.as_str(),
        "option"
            | "checkbox"
            | "radio"
            | "menuitem"
            | "menuitemradio"
            | "menuitemcheckbox"
            | "tab"
            | "row"
            | "gridcell"
            | "listitem"
            | "treeitem"
    );
    if structural {
        return None;
    }
    let label = action.entity_label.as_deref()?.trim();
    if label.is_empty()
        || !label.chars().any(char::is_alphabetic)
        || action.name.to_lowercase().contains(&label.to_lowercase())
    {
        return None;
    }
    Some(clip(label, 100))
}

fn json_string(value: &str) -> String {
    serde_json::to_string(value).unwrap_or_else(|_| "\"\"".to_owned())
}

fn clip(value: &str, limit: usize) -> String {
    if value.chars().count() <= limit {
        return value.to_owned();
    }
    let mut text = value
        .chars()
        .take(limit.saturating_sub(1))
        .collect::<String>();
    text.push('…');
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use state_core::api::{BudgetEstimate, Envelope};
    use state_core::bounded::FactOmission;
    use state_core::coverage::{Coverage, Freshness, ScopeId};
    use state_core::ids::{ObservationId, StateId};
    use state_core::projection::{ProjectionActionKind, RegionKind};

    fn action(id: u32, entity: u32, region: u32, kind: ProjectionActionKind) -> ActionDelivery {
        ActionDelivery {
            id,
            entity,
            region,
            kind,
            role: "button".to_owned(),
            name: format!("Action {id}"),
            entity_label: None,
            facts: BTreeMap::new(),
            omitted_facts: Vec::new(),
            truncated_facts: Vec::new(),
            fetch: format!("action:{id}"),
        }
    }

    #[test]
    fn a_label_or_text_fact_that_repeats_the_name_is_not_printed_twice() {
        let mut action = action(1, 1, 1, ProjectionActionKind::Click);
        action.name = "Select dates".to_owned();
        action
            .facts
            .insert("label".to_owned(), "Select dates".to_owned());
        action
            .facts
            .insert("text".to_owned(), "Select dates".to_owned());
        let line = action_line(&action, true);
        assert_eq!(line.matches("Select dates").count(), 1, "{line}");
        assert!(!line.contains("label="), "{line}");
        assert!(!line.contains("text="), "{line}");
    }

    #[test]
    fn long_runs_collapse_with_a_reason_and_count() {
        let actions = (0..6)
            .map(|id| action(id, id, 1, ProjectionActionKind::Click))
            .collect::<Vec<_>>();
        let (surface, shown, omissions, collapsed) = format_actions(&actions, true);
        assert_eq!(shown, 4);
        assert_eq!(collapsed, 2);
        assert!(surface.contains("2 more button actions in r1"), "{surface}");
        assert!(
            omissions
                .iter()
                .any(|omission| omission.kind == "action" && omission.count == 2),
            "{omissions:?}"
        );
    }

    fn empty_bounded() -> BoundedObservation {
        BoundedObservation {
            envelope: Envelope {
                state_id: StateId::new(1),
                observation_id: ObservationId::new(2),
                scope: ScopeId::from("page"),
                coverage: Coverage::CompleteInScope,
                freshness: Freshness::Unknown,
                truncated: false,
                omitted_reason: None,
                next_cursor: None,
                budget: BudgetEstimate {
                    tokens: 0,
                    approximate: true,
                    limit: None,
                },
            },
            regions: Vec::new(),
            actions: Vec::new(),
            omitted_actions: BTreeMap::new(),
            total_actions: 0,
            shown: 0,
            cap: 64,
        }
    }

    #[test]
    fn a_collapsed_line_is_not_reported_as_a_cap_omission() {
        let mut bounded = empty_bounded();
        bounded.total_actions = 1;
        bounded.shown = 1;
        let mut omissions = Vec::new();
        add_cap_omission(&bounded, &mut omissions);
        assert!(omissions.is_empty(), "{omissions:?}");

        bounded
            .omitted_actions
            .insert("action:9".to_owned(), "action cap 1 reached".to_owned());
        add_cap_omission(&bounded, &mut omissions);
        assert!(
            omissions.iter().any(|omission| {
                omission.kind == "action"
                    && omission.count == 1
                    && omission.reason.contains("cap 1")
            }),
            "{omissions:?}"
        );
    }

    #[test]
    fn region_fact_omissions_reach_the_surface() {
        let mut bounded = empty_bounded();
        bounded.regions.push(RegionDelivery {
            id: 0,
            kind: RegionKind::Form,
            name: None,
            entities: 0,
            actions: 0,
            data_entities: 0,
            omitted_facts: vec![FactOmission {
                name: "ax".to_owned(),
                reason: "omitted by the selected fact set".to_owned(),
            }],
        });
        let mut omissions = Vec::new();
        add_cap_omission(&bounded, &mut omissions);
        assert!(
            omissions.iter().any(|omission| {
                omission.kind == "fact"
                    && omission.count == 1
                    && omission.reason.contains("selected fact set")
            }),
            "{omissions:?}"
        );
    }

    #[test]
    fn collapsed_lines_mark_the_envelope_truncated() {
        let mut envelope = empty_bounded().envelope;
        mark_collapsed(&mut envelope, true);
        assert!(envelope.truncated);
        assert!(
            envelope
                .omitted_reason
                .as_deref()
                .is_some_and(|reason| reason.contains("collapsed"))
        );
    }

    #[test]
    fn fact_omissions_are_aggregated_with_a_reason() {
        let mut actions = vec![action(0, 0, 1, ProjectionActionKind::Click)];
        actions[0]
            .omitted_facts
            .push(state_core::bounded::FactOmission {
                name: "ax".to_owned(),
                reason: "omitted by the selected fact set".to_owned(),
            });
        let (_, _, omissions, collapsed) = format_actions(&actions, true);
        assert_eq!(collapsed, 0);
        assert!(
            omissions.iter().any(|omission| {
                omission.kind == "fact"
                    && omission.count == 1
                    && omission.reason.contains("selected fact set")
            }),
            "{omissions:?}"
        );
    }
}
