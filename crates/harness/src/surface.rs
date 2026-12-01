//! Bounded structural delivery of one captured state.
//!
//! The full snapshot is the addressing contract: every region, entity, fact,
//! and action id stays available. This module only chooses how much of that
//! contract to put in front of a model in one turn. It never changes ids or
//! validation material, and it never applies task keywords.
//!
//! The shape is deliberately simple: a region outline, then a page-order
//! sample of actions. Long runs of the same kind and role are collapsed with an
//! explicit count, and the caller can expand one region or search the current
//! surface by text. A model that needs a hidden control asks for it; a model
//! that needs one entity's facts calls `state_read`.

use std::collections::BTreeMap;

use serde::Serialize;
use state_core::projection::{
    Entity, Fact, FactValue, ProjectedAction, Projection, ProjectionActionKind,
};

use crate::session::SnapshotView;

/// Default number of actions on the first observation.
pub const DEFAULT_CAP: usize = 64;
/// Default number of actions in one expansion.
pub const DEFAULT_EXPAND_CAP: usize = 120;
/// Largest run shown in full before it is collapsed.
const MAX_RUN: usize = 4;

/// A region summary in a compact observation.
#[derive(Clone, PartialEq, Eq, Debug, Serialize)]
pub struct RegionSummary {
    /// Projection-local region id.
    pub id: u32,
    /// Region kind.
    pub kind: String,
    /// Region name, when known.
    pub name: Option<String>,
    /// Number of entities in the region.
    pub entities: usize,
    /// Number of actions owned by entities in the region.
    pub actions: usize,
}

/// A compact observation of the current state.
#[derive(Clone, PartialEq, Eq, Debug, Serialize)]
pub struct ObserveView {
    /// Opaque state id for `state_act`.
    pub state_id: u64,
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
    /// How to see more.
    pub hint: String,
}

/// The result of expanding one region or searching the surface.
#[derive(Clone, PartialEq, Eq, Debug, Serialize)]
pub struct ExpandView {
    /// Opaque state id the expansion came from.
    pub state_id: u64,
    /// Expanded region, when the request named one.
    pub region: Option<u32>,
    /// Search text, when the request was a query.
    pub query: Option<String>,
    /// Number of actions that matched.
    pub matched: usize,
    /// Number of action lines in `surface`.
    pub shown: usize,
    /// Matching action lines in page order.
    pub surface: String,
    /// How to narrow or widen the result.
    pub hint: String,
}

/// Build a compact observation without touching the browser.
#[must_use]
pub fn observe(snapshot: &SnapshotView, projection: &Projection, cap: usize) -> ObserveView {
    let cap = cap.max(1);
    let entities = entity_map(projection);
    let regions = region_summaries(projection, &entities);
    let (surface, shown) = surface_lines(projection, &entities, cap);
    let total_actions = projection.actions.len();
    let hint = if shown < total_actions {
        "Use state_expand with region=<id> or query=<visible text> to see more. \
         Use state_read entity_id=<id> for one entity's facts."
            .to_owned()
    } else {
        "Use state_read entity_id=<id> for one entity's facts.".to_owned()
    };
    ObserveView {
        state_id: snapshot.state_id,
        url: snapshot.url.clone(),
        title: snapshot.title.clone(),
        shown,
        total_actions,
        regions,
        surface,
        issues: snapshot.issues.clone(),
        dirty_scopes: snapshot.dirty_scopes.clone(),
        navigation_error: snapshot.navigation_error.clone(),
        hint,
    }
}

/// Expand one region or search the current projection by a substring.
///
/// Exactly one of `region` or `query` must be present. This function reads the
/// stored projection, so it never observes or mutates the browser.
pub fn expand(
    projection: &Projection,
    region: Option<u32>,
    query: Option<&str>,
    cap: usize,
) -> Result<ExpandView, String> {
    if region.is_some() == query.is_some() {
        return Err("expand needs exactly one of region or query".to_owned());
    }
    let cap = cap.max(1);
    let entities = entity_map(projection);
    let region_of = region_map(projection);
    let region_names = projection
        .regions
        .iter()
        .map(|region| (region.id.get(), region.name.clone().unwrap_or_default()))
        .collect::<BTreeMap<_, _>>();
    let mut selected: Vec<&ProjectedAction> = Vec::new();
    if let Some(region_id) = region {
        if !projection.regions.iter().any(|r| r.id.get() == region_id) {
            return Err(format!("region {region_id} is not in the current state"));
        }
        selected = projection
            .actions
            .iter()
            .filter(|action| region_of.get(&action.entity.get()) == Some(&region_id))
            .collect();
    } else if let Some(text) = query {
        let needle = text.trim().to_lowercase();
        if needle.is_empty() {
            return Err("query must not be empty".to_owned());
        }
        selected = projection
            .actions
            .iter()
            .filter(|action| {
                let entity = entities.get(&action.entity.get());
                let mut haystack = format!(
                    "{} {} {}",
                    action.name,
                    action.role,
                    action_kind_name(action.kind)
                );
                if let Some(entity) = entity {
                    if let Some(label) = &entity.label {
                        haystack.push(' ');
                        haystack.push_str(label);
                    }
                    if let Some(name) = region_names.get(&entity.region.get()) {
                        haystack.push(' ');
                        haystack.push_str(name);
                    }
                    for value in entity.facts.values() {
                        if let Some(text) = fact_text(value) {
                            haystack.push(' ');
                            haystack.push_str(&text);
                        }
                    }
                }
                haystack.to_lowercase().contains(&needle)
            })
            .collect();
    }
    let matched = selected.len();
    let shown = matched.min(cap);
    let mut lines = Vec::new();
    let mut last_entity = None;
    for action in selected.iter().take(cap) {
        let Some(entity) = entities.get(&action.entity.get()) else {
            continue;
        };
        let same_entity = last_entity == Some(action.entity.get());
        lines.push(action_line(
            action,
            entity,
            if same_entity {
                None
            } else {
                Some(&entity.facts)
            },
        ));
        last_entity = Some(action.entity.get());
    }
    let surface = if lines.is_empty() {
        "(no matching actions)".to_owned()
    } else {
        lines.join("\n")
    };
    let hint = if matched > shown {
        format!(
            "{} more matches; narrow the query or raise cap.",
            matched - shown
        )
    } else {
        "Use state_observe to return to the bounded surface.".to_owned()
    };
    Ok(ExpandView {
        state_id: projection.state_id.get(),
        region,
        query: query.map(ToOwned::to_owned),
        matched,
        shown,
        surface,
        hint,
    })
}

fn entity_map(projection: &Projection) -> BTreeMap<u32, &Entity> {
    projection
        .entities
        .iter()
        .map(|entity| (entity.id.get(), entity))
        .collect()
}

fn region_map(projection: &Projection) -> BTreeMap<u32, u32> {
    projection
        .entities
        .iter()
        .map(|entity| (entity.id.get(), entity.region.get()))
        .collect()
}

fn region_summaries(
    projection: &Projection,
    entities: &BTreeMap<u32, &Entity>,
) -> Vec<RegionSummary> {
    let mut counts = BTreeMap::<u32, usize>::new();
    for action in &projection.actions {
        if let Some(entity) = entities.get(&action.entity.get()) {
            *counts.entry(entity.region.get()).or_default() += 1;
        }
    }
    projection
        .regions
        .iter()
        .map(|region| RegionSummary {
            id: region.id.get(),
            kind: region_kind_name(region.kind),
            name: region.name.clone(),
            entities: region.entities.len(),
            actions: counts.get(&region.id.get()).copied().unwrap_or(0),
        })
        .collect()
}

/// A maximal run of actions sharing a region, kind, and role.
type ActionRun<'a> = ((u32, String, String), Vec<&'a ProjectedAction>);

fn surface_lines(
    projection: &Projection,
    entities: &BTreeMap<u32, &Entity>,
    cap: usize,
) -> (String, usize) {
    let region_of = region_map(projection);
    let mut runs: Vec<ActionRun<'_>> = Vec::new();
    for action in &projection.actions {
        let Some(region) = region_of.get(&action.entity.get()) else {
            continue;
        };
        let key = (
            *region,
            action_kind_name(action.kind).to_owned(),
            action.role.clone(),
        );
        if let Some((last_key, actions)) = runs.last_mut() {
            if *last_key == key {
                actions.push(action);
                continue;
            }
        }
        runs.push((key, vec![action]));
    }

    let mut lines = Vec::new();
    let mut shown = 0;
    let mut last_entity = None;
    'runs: for ((region, _kind, role), actions) in runs {
        let chosen: Vec<&ProjectedAction> = if actions.len() <= MAX_RUN {
            actions.clone()
        } else {
            let mut picked = actions[..3].to_vec();
            picked.push(actions[actions.len() - 1]);
            picked
        };
        for action in chosen {
            if shown >= cap {
                break 'runs;
            }
            let Some(entity) = entities.get(&action.entity.get()) else {
                continue;
            };
            let same_entity = last_entity == Some(action.entity.get());
            lines.push(action_line(
                action,
                entity,
                if same_entity {
                    None
                } else {
                    Some(&entity.facts)
                },
            ));
            last_entity = Some(action.entity.get());
            shown += 1;
        }
        if actions.len() > MAX_RUN {
            lines.push(format!(
                "  … {} more {role} actions in r{region} (state_expand region={region})",
                actions.len() - 4
            ));
        }
    }
    let remaining = projection.actions.len().saturating_sub(shown);
    if remaining > 0 {
        lines.push(format!(
            "  … {remaining} more actions not shown (state_expand a region or query a visible name)"
        ));
    }
    let surface = if lines.is_empty() {
        "(no actions captured)".to_owned()
    } else {
        lines.join("\n")
    };
    (surface, shown)
}

fn action_line(
    action: &ProjectedAction,
    entity: &Entity,
    facts: Option<&BTreeMap<String, Fact>>,
) -> String {
    let mut parts = vec![
        format!("#{}", action.id.get()),
        format!("e{}", action.entity.get()),
        format!("r{}", entity.region.get()),
        action_kind_name(action.kind).to_owned(),
        action.role.clone(),
        json_string(&action.name),
    ];
    if let Some(label) = label_text(action, entity) {
        parts.push(format!("label={}", json_string(&label)));
    }
    if let Some(facts) = facts {
        for (name, value) in printed_facts(facts) {
            parts.push(format!("{name}={}", json_string(&value)));
        }
    }
    parts.join(" ")
}

fn label_text(action: &ProjectedAction, entity: &Entity) -> Option<String> {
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
    let label = entity.label.as_deref()?.trim();
    if label.is_empty()
        || !label.chars().any(char::is_alphabetic)
        || action.name.to_lowercase().contains(&label.to_lowercase())
    {
        return None;
    }
    Some(clip(label, 100))
}

fn printed_facts(facts: &BTreeMap<String, Fact>) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for name in [
        "value",
        "price",
        "prices",
        "labels",
        "text",
        "checked",
        "selected",
        "expanded",
        "pressed",
        "aria-expanded",
        "aria-current",
        "disabled",
    ] {
        let Some(value) = facts.get(name).and_then(fact_text) else {
            continue;
        };
        if matches!(
            name,
            "checked" | "selected" | "expanded" | "pressed" | "aria-expanded" | "aria-current"
        ) && matches!(value.to_lowercase().as_str(), "false" | "0" | "none")
        {
            continue;
        }
        if name == "labels" && value.chars().count() > 80 {
            continue;
        }
        if name == "text" && value.chars().count() > 120 {
            continue;
        }
        if name == "prices"
            && facts.get("price").and_then(fact_text).as_deref() == Some(value.as_str())
        {
            continue;
        }
        out.push((name.to_owned(), value));
    }
    out
}

fn fact_text(fact: &Fact) -> Option<String> {
    match &fact.value {
        FactValue::Text(text) => {
            let text = text.trim();
            (!text.is_empty()).then(|| text.to_owned())
        }
        FactValue::Bool(true) => Some("true".to_owned()),
        FactValue::Number(value) => Some(value.to_string()),
        FactValue::Bool(false) | FactValue::Count(_) | FactValue::Unknown => None,
    }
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

fn region_kind_name(kind: state_core::projection::RegionKind) -> String {
    match kind {
        state_core::projection::RegionKind::Dialog => "dialog",
        state_core::projection::RegionKind::Form => "form",
        state_core::projection::RegionKind::Landmark => "landmark",
        state_core::projection::RegionKind::Table => "table",
        state_core::projection::RegionKind::List => "list",
        state_core::projection::RegionKind::Group => "group",
        state_core::projection::RegionKind::Residual => "residual",
    }
    .to_owned()
}

fn action_kind_name(kind: ProjectionActionKind) -> &'static str {
    match kind {
        ProjectionActionKind::Click => "click",
        ProjectionActionKind::Fill => "fill",
        ProjectionActionKind::Select => "select",
        ProjectionActionKind::Press => "press",
    }
}
