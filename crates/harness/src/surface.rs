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
use state_core::delivery::{FactPolicy, deliver_entity};
use state_core::projection::{EntityId, ProjectedAction, Projection, ProjectionActionKind};

use crate::session::{
    DeltaView, EntitySummary, EntityView, MAX_ENTITY_ACTIONS, ObservedState, RegionView,
    SnapshotView, action_view,
};

/// Default number of actions on the first observation.
pub const DEFAULT_CAP: usize = 24;
/// Largest initial/next compact observation; expansions can be larger.
pub const MAX_OBSERVE_CAP: usize = 32;
/// Default number of actions in one expansion.
pub const DEFAULT_EXPAND_CAP: usize = 120;
/// Largest run shown in full before it is collapsed.
const MAX_RUN: usize = 4;
/// Largest omission ledger kept in one delivery.
///
/// Ledgers account for every hidden item, but one entry per hidden action is
/// itself an unbounded payload: a page with 3,000 omitted actions produced a
/// 489 KB ledger. Above this limit entries are grouped by reason and count.
const MAX_LEDGER_ENTRIES: usize = 24;

/// A region summary in a compact observation.
pub type RegionSummary = RegionDelivery;

/// References only: an owning entity's facts need not describe its children.
#[derive(Clone, PartialEq, Eq, Debug, Serialize)]
pub struct GroupTarget {
    /// State-local address for dispatch.
    pub action_id: u32,
    /// Operation offered on this target.
    pub operation: ProjectionActionKind,
    /// Role of the target, not its owner.
    pub role: String,
    /// Observed action name. Equal names need not denote the same target.
    pub name: String,
    /// Disambiguating structural context, when observed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub heading: Option<String>,
}

/// Controls sharing one projected owner. No independence or order is implied.
#[derive(Clone, PartialEq, Eq, Debug, Serialize)]
pub struct ControlGroup {
    /// Read address, not a dispatch address.
    pub owner_entity: u32,
    /// Same-state action references.
    pub targets: Vec<GroupTarget>,
}

/// A separate preview budget, independent of the page-order action cursor.
#[derive(Clone, PartialEq, Eq, Debug, Default, Serialize)]
pub struct ControlGroups {
    /// Projected groups in action order.
    pub groups: Vec<ControlGroup>,
    /// Matching targets without a name or beyond the item/text budget.
    pub omitted_targets: usize,
}

impl ControlGroups {
    pub(crate) fn is_empty(&self) -> bool {
        self.groups.is_empty() && self.omitted_targets == 0
    }

    fn from_actions(actions: &[ProjectedAction]) -> Self {
        let mut result = Self::default();
        let mut slots = 20;
        let mut bytes = 1024;
        // A shared owner does not make every button a field's suggestion.
        // Only include input-like targets, in projection order.
        for owner in actions.chunk_by(|a, b| a.entity == b.entity) {
            if owner.len() < 2 {
                continue;
            }
            let mut targets = Vec::new();
            for a in owner.iter().filter(|a| is_field(a)) {
                let size = a.name.len() + a.role.len() + a.heading.as_ref().map_or(0, String::len);
                if slots == 0 || size > bytes || a.name.trim().is_empty() {
                    result.omitted_targets += 1;
                    continue;
                }
                slots -= 1;
                bytes -= size;
                targets.push(GroupTarget {
                    action_id: a.id.get(),
                    operation: a.kind,
                    role: a.role.clone(),
                    name: a.name.clone(),
                    heading: a.heading.clone(),
                });
            }
            if !targets.is_empty() {
                result.groups.push(ControlGroup {
                    owner_entity: owner[0].entity.get(),
                    targets,
                });
            }
        }
        result
    }
}

fn is_field(action: &ProjectedAction) -> bool {
    matches!(
        action.kind,
        ProjectionActionKind::Fill | ProjectionActionKind::Select
    ) || (action.kind == ProjectionActionKind::Click
        && matches!(action.role.as_str(), "radio" | "checkbox" | "switch"))
}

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

/// A choice as observed, without inferring actionability.
#[derive(Clone, PartialEq, Eq, Debug, Serialize)]
pub struct ChoicePreview {
    /// Positive live identity and value match, never a markup default.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub current: bool,
    /// The same value occurs on multiple options in this control.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub repeated_value: bool,
    /// Observed option label.
    pub label: String,
    /// Exact projected argument, never clipped.
    pub value: String,
    /// Positive disabled evidence only.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub marked_disabled: bool,
}

/// One form-control state preview.
#[derive(Clone, PartialEq, Eq, Debug, Serialize)]
pub struct ControlPreview {
    /// Cross-reference to a unique action on the control itself, not a descendant.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub action_id: Option<u32>,
    /// Projected operation for this reference.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub operation: Option<&'static str>,
    /// Observed option count when a nonempty domain was captured.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub option_count: Option<usize>,
    /// All observed label/value pairs or none when over the preview budget.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub choices: Vec<ChoicePreview>,
    /// Owning entity.
    pub entity: u32,
    /// Owning region.
    pub region: u32,
    /// Accessible role.
    pub role: String,
    /// Action name or entity label.
    pub name: String,
    /// Structural heading of the named action, if repeated.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub heading: Option<String>,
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

/// The unit counted by one omission ledger.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum LedgerUnit {
    /// Actions selected by an action read.
    Actions,
    /// Entities selected by an entity read.
    Entities,
    /// Facts selected by an entity read.
    Facts,
}

/// Whether a ledger covers one page or the whole read.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum LedgerScope {
    /// Counts and entries are for this page only.
    Page,
    /// Counts and entries accumulate across pages.
    Cumulative,
}

/// Why a read is empty or incomplete.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ReadStatus {
    /// The read delivered every selected item.
    Complete,
    /// The query or region selected no items.
    NoMatch,
    /// Selected items exist but were not delivered.
    NotDelivered,
    /// Coverage or freshness cannot support an absence claim.
    ScopeUnknown,
    /// The budget could not fit the requested read.
    BudgetTooSmall,
}

/// One explicit omission, truncation, or hidden entity.
#[derive(Clone, PartialEq, Eq, Debug, Serialize)]
pub struct OmissionEntry {
    /// `action`, `entity`, `fact`, or `truncation`.
    pub kind: String,
    /// Stable key for the hidden item, when one is known.
    pub key: String,
    /// Why the item was hidden or shortened.
    pub reason: String,
    /// How to fetch the item, when the read can name a path.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fetch: Option<String>,
    /// Number of items represented by this entry.
    pub count: usize,
    /// Whether the entry is relevant to the current query.
    pub query_relevant: bool,
}

impl OmissionEntry {
    fn new(
        kind: &str,
        key: impl Into<String>,
        reason: impl Into<String>,
        fetch: Option<String>,
        count: usize,
        query_relevant: bool,
    ) -> Self {
        Self {
            kind: kind.to_owned(),
            key: key.into(),
            reason: reason.into(),
            fetch,
            count,
            query_relevant,
        }
    }
}

/// One accounting ledger for a read.
///
/// `captured = delivered + omitted` for the ledger's unit. `remaining` counts
/// selected items after this page, so a page-local ledger never hides the next
/// page. Truncations are a subset of delivered values and never count as
/// omissions.
#[derive(Clone, PartialEq, Eq, Debug, Serialize)]
pub struct OmissionLedger {
    /// Unit counted by `captured`, `delivered`, and `omitted`.
    pub unit: LedgerUnit,
    /// Whether this ledger is page-local or cumulative.
    pub scope: LedgerScope,
    /// Items selected for this read or page.
    pub captured: usize,
    /// Items delivered to the caller.
    pub delivered: usize,
    /// Items selected but not delivered.
    pub omitted: usize,
    /// Selected items after this page.
    pub remaining: usize,
    /// Explicit omissions, including cap and query omissions.
    pub entries: Vec<OmissionEntry>,
    /// Delivered values whose text was shortened.
    pub truncated: Vec<OmissionEntry>,
    /// Omission entries relevant to the current query.
    pub matched_omitted: Vec<OmissionEntry>,
    /// Why the read is empty or incomplete.
    pub status: ReadStatus,
}

impl OmissionLedger {
    fn finish(mut self) -> Self {
        if self.entries.len() > MAX_LEDGER_ENTRIES {
            let mut grouped: BTreeMap<(String, String), (usize, Option<String>, bool)> =
                BTreeMap::new();
            for entry in std::mem::take(&mut self.entries) {
                let slot = grouped
                    .entry((entry.kind, entry.reason))
                    .or_insert_with(|| (0, None, false));
                slot.0 += entry.count;
                slot.2 |= entry.query_relevant;
                if slot.1.is_none() {
                    slot.1 = entry.fetch;
                }
            }
            let mut grouped: Vec<_> = grouped.into_iter().collect();
            grouped.sort_by(|a, b| b.1.0.cmp(&a.1.0).then_with(|| a.0.cmp(&b.0)));
            for ((kind, reason), (count, fetch, query_relevant)) in grouped {
                self.entries.push(OmissionEntry::new(
                    &kind,
                    "",
                    reason,
                    fetch,
                    count,
                    query_relevant,
                ));
            }
        }
        if self.entries.len() > MAX_LEDGER_ENTRIES {
            let tail = self.entries.split_off(MAX_LEDGER_ENTRIES - 1);
            let mut by_kind: BTreeMap<String, (usize, bool)> = BTreeMap::new();
            for entry in tail {
                let slot = by_kind.entry(entry.kind).or_insert((0, false));
                slot.0 += entry.count;
                slot.1 |= entry.query_relevant;
            }
            for (kind, (count, query_relevant)) in by_kind {
                self.entries.push(OmissionEntry::new(
                    &kind,
                    "",
                    "additional omissions",
                    None,
                    count,
                    query_relevant,
                ));
            }
        }
        self.matched_omitted = self
            .entries
            .iter()
            .filter(|entry| entry.query_relevant)
            .cloned()
            .collect();
        self
    }
}

/// A compact observation of the current state.
#[derive(Clone, PartialEq, Eq, Debug, Serialize)]
pub struct ObserveView {
    /// Additional select targets not already represented by controls.
    #[serde(skip_serializing_if = "crate::session::SelectArguments::is_empty")]
    pub select_arguments: crate::session::SelectArguments,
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
    /// Individually addressable targets inside composite entities.
    #[serde(skip_serializing_if = "ControlGroups::is_empty")]
    pub control_groups: ControlGroups,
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
    /// Accounting for delivered, omitted, and truncated items.
    pub ledger: OmissionLedger,
    /// Optional delta from a caller-held observation.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub delta: Option<DeltaView>,
    /// How to see more.
    pub hint: String,
}

/// The result of expanding one region or searching the surface.
#[derive(Clone, PartialEq, Eq, Debug, Serialize)]
pub struct ExpandView {
    /// Separate positive text evidence when no action matched.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rendered_text: Option<crate::session::RenderedText>,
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
    /// Text/entity matches for a query, best first (at most three).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub entities: Vec<EntitySummary>,
    /// Every hidden action or fact, with a reason and a count.
    pub omissions: Vec<OmissionView>,
    /// Accounting for delivered, omitted, and truncated items.
    pub ledger: OmissionLedger,
    /// How to narrow or widen the result.
    pub hint: String,
}

/// Render the full compatibility snapshot for a pinned handle.
///
/// This is the full form; [`observe`] is the compact form. Both render the
/// same captured state and never re-capture.
pub(crate) fn full(observed: &ObservedState, projection: &Projection, cap: usize) -> SnapshotView {
    let entities_omitted = projection.entities.len().saturating_sub(cap);
    let actions_omitted = projection.actions.len().saturating_sub(cap);
    SnapshotView {
        select_arguments: crate::session::SelectArguments::default(),
        control_groups: ControlGroups::from_actions(&projection.actions),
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
            .take(cap)
            .map(|entity| EntitySummary {
                id: entity.id.get(),
                region: entity.region.get(),
                role: entity.role.clone(),
                label: entity.label.clone(),
                actions: entity
                    .actions
                    .iter()
                    .take(MAX_ENTITY_ACTIONS)
                    .map(|id| id.get())
                    .collect(),
                actions_omitted: entity.actions.len().saturating_sub(MAX_ENTITY_ACTIONS),
            })
            .collect(),
        actions: projection
            .actions
            .iter()
            .take(cap)
            .map(action_view)
            .collect(),
        actions_omitted,
        entities_omitted,
        hint: if entities_omitted == 0 && actions_omitted == 0 {
            String::new()
        } else {
            format!(
                "{entities_omitted} entities and {actions_omitted} actions omitted; use state_expand or state_entities to narrow."
            )
        },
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
    let display_omissions = omissions.clone();
    add_cap_omission(&bounded, &mut omissions);
    let ledger = action_ledger(&bounded, context, None, shown, &display_omissions);
    let mut envelope = bounded.envelope;
    mark_collapsed(&mut envelope, collapsed > 0);
    let data = data_previews(projection, policy);
    let controls = control_previews(projection, policy);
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
        select_arguments: crate::session::SelectArguments::default(),
        control_groups: ControlGroups::from_actions(&projection.actions),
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
        ledger,
        delta: None,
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
    let ledger = action_ledger(&bounded, context, selected_query.as_deref(), shown, &[]);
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
        rendered_text: None,
        state_id: envelope.state_id.get(),
        observation_id: envelope.observation_id.get(),
        envelope,
        region: selected_region,
        query: selected_query,
        cursor: cursor.map(ToOwned::to_owned),
        matched: bounded.total_actions,
        entities: Vec::new(),
        shown,
        surface,
        omissions,
        ledger,
        hint,
    })
}

fn control_previews(projection: &Projection, policy: FactPolicy) -> Vec<ControlPreview> {
    const LIMIT: usize = 20;
    let mut previews = Vec::new();
    for entity in &projection.entities {
        let delivered = deliver_entity(projection, entity, policy);
        let stateful = delivered.contains("value")
            || delivered.contains("checked")
            || delivered.contains("selected")
            || delivered.contains("expanded")
            || delivered.contains("aria-expanded");
        let role_stateful = matches!(
            entity.role.as_str(),
            "textbox" | "combobox" | "searchbox" | "select" | "checkbox" | "radio"
        );
        if !stateful && !role_stateful {
            continue;
        }
        let mut roots = projection
            .actions
            .iter()
            .filter(|a| a.entity == entity.id && a.node_ref == entity.node_ref);
        let action = roots.next().filter(|_| roots.next().is_none());
        let name = action
            .map(|action| action.name.clone())
            .or_else(|| delivered.label.clone())
            .unwrap_or_default();
        if name.trim().is_empty() && !stateful {
            continue;
        }
        let value = delivered
            .display("value")
            .filter(|value| !value.trim().is_empty() && value != "unknown");
        let expanded = delivered
            .bool_fact("expanded")
            .or_else(|| delivered.bool_fact("aria-expanded"));
        let selected = delivered
            .bool_fact("selected")
            .or_else(|| delivered.bool_fact("checked"));
        let disabled = delivered.bool_fact("disabled");
        let visibility = delivered
            .display("visibility")
            .filter(|value| value != "unknown");
        let reference = action.filter(|a| {
            matches!(
                a.kind,
                ProjectionActionKind::Click
                    | ProjectionActionKind::Fill
                    | ProjectionActionKind::Select
            )
        });
        let options = reference
            .filter(|a| a.kind == ProjectionActionKind::Select && delivered.contains("options"))
            .map_or(&[][..], |a| a.options.as_slice());
        previews.push(ControlPreview {
            action_id: reference.map(|a| a.id.get()),
            operation: reference.map(|a| a.kind.as_str()),
            option_count: (!options.is_empty()).then_some(options.len()),
            choices: Vec::new(),
            entity: entity.id.get(),
            region: entity.region.get(),
            role: entity.role.clone(),
            name: clip(&name, 120),
            heading: action.and_then(|a| a.heading.clone()),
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

fn data_previews(projection: &Projection, policy: FactPolicy) -> Vec<DataPreview> {
    const LIMIT: usize = 12;
    let mut previews = Vec::new();
    for entity in &projection.entities {
        if matches!(
            entity.role.as_str(),
            "button" | "textbox" | "checkbox" | "radio" | "combobox" | "select" | "option"
        ) {
            continue;
        }
        let delivered = deliver_entity(projection, entity, policy);
        let rank = if delivered.contains("price") || delivered.contains("prices") {
            0
        } else if delivered.contains("cells") {
            1
        } else if delivered.contains("text") {
            2
        } else {
            continue;
        };
        let Some(text) = ["price", "prices", "cells", "text"]
            .iter()
            .find_map(|name| delivered.display(name))
        else {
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
                label: delivered.label.clone(),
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

fn read_status(context: &ReadContext, captured: usize, omitted: usize) -> ReadStatus {
    if !context.coverage.is_complete() || !context.freshness.is_observed() {
        ReadStatus::ScopeUnknown
    } else if captured == 0 {
        ReadStatus::NoMatch
    } else if omitted > 0 {
        ReadStatus::NotDelivered
    } else {
        ReadStatus::Complete
    }
}

fn action_ledger(
    bounded: &BoundedObservation,
    context: &ReadContext,
    query: Option<&str>,
    delivered: usize,
    collapse: &[OmissionView],
) -> OmissionLedger {
    let captured = bounded.total_actions.saturating_sub(bounded.offset);
    let omitted = captured.saturating_sub(delivered);
    let remaining = captured.saturating_sub(bounded.shown);
    let query_relevant = query.is_some();
    let fetch_all = match query {
        Some(query) => format!(
            "state_expand query={query} cap={}",
            captured.max(bounded.cap).max(1)
        ),
        None => format!("state_observe cap={}", captured.max(bounded.cap).max(1)),
    };
    let mut entries = Vec::new();
    let mut truncated = Vec::new();

    for (key, reason) in &bounded.omitted_actions {
        entries.push(OmissionEntry::new(
            "action",
            key.clone(),
            reason.clone(),
            Some(fetch_all.clone()),
            1,
            query_relevant,
        ));
    }
    for omission in collapse.iter().filter(|entry| entry.kind == "action") {
        entries.push(OmissionEntry::new(
            "action",
            "",
            omission.reason.clone(),
            Some(fetch_all.clone()),
            omission.count,
            query_relevant,
        ));
    }
    for action in &bounded.actions {
        let fetch = format!("state_read entity_id={}", action.entity);
        for omission in &action.omitted_facts {
            entries.push(OmissionEntry::new(
                "fact",
                format!("action:{}:fact:{}", action.id, omission.name),
                omission.reason.clone(),
                Some(fetch.clone()),
                1,
                query_relevant,
            ));
        }
        for truncation in &action.truncated_facts {
            truncated.push(OmissionEntry::new(
                "truncation",
                format!("action:{}:fact:{}", action.id, truncation.name),
                truncation.reason.clone(),
                Some(fetch.clone()),
                1,
                query_relevant,
            ));
        }
    }
    for region in &bounded.regions {
        let fetch = format!("state_entities region={}", region.id);
        for omission in &region.omitted_facts {
            entries.push(OmissionEntry::new(
                "fact",
                format!("region:{}:fact:{}", region.id, omission.name),
                omission.reason.clone(),
                Some(fetch.clone()),
                1,
                false,
            ));
        }
    }

    OmissionLedger {
        unit: LedgerUnit::Actions,
        scope: LedgerScope::Page,
        captured,
        delivered,
        omitted,
        remaining,
        entries,
        truncated,
        matched_omitted: Vec::new(),
        status: read_status(context, captured, omitted),
    }
    .finish()
}

pub(crate) fn entity_ledger(
    context: &ReadContext,
    matched: usize,
    query_relevant: bool,
    fetch: &str,
    first_omitted: Option<EntityId>,
    oversized: Option<u32>,
    entities: &[EntityView],
) -> OmissionLedger {
    let shown = entities.len();
    let omitted = matched.saturating_sub(shown);
    let remaining = omitted - usize::from(oversized.is_some());
    let mut entries = Vec::new();
    let mut truncated = Vec::new();

    if let Some(id) = oversized {
        entries.push(OmissionEntry::new(
            "entity",
            format!("entity:{id}"),
            "single entity exceeds page budget",
            Some(format!("state_read entity_id={id}")),
            1,
            query_relevant,
        ));
    }
    if remaining > 0 {
        let key = first_omitted
            .filter(|_| remaining == 1 && oversized.is_none())
            .map_or_else(String::new, |id| format!("entity:{id}"));
        entries.push(OmissionEntry::new(
            "entity",
            key,
            "entity count or byte budget reached",
            Some(fetch.to_owned()),
            remaining,
            query_relevant,
        ));
    }
    // The per-entity records already name every omitted fact. Don't repeat
    // the same reason twice more per row in entries and matched_omitted.
    let mut fact_counts = BTreeMap::new();
    for entity in entities {
        let fetch = format!("state_read entity_id={}", entity.id);
        for omission in &entity.omitted_facts {
            let entry = fact_counts.entry(&omission.reason).or_insert_with(|| {
                OmissionEntry::new(
                    "fact",
                    format!("entity:{}:fact:{}", entity.id, omission.name),
                    omission.reason.clone(),
                    Some(fetch.clone()),
                    0,
                    query_relevant,
                )
            });
            entry.count += 1;
            if entry.count == 2 {
                entry.key.clear();
                entry.fetch =
                    Some("state_read entity_id=<id> from entities[].omitted_facts".into());
            }
        }
        for truncation in &entity.truncated_facts {
            truncated.push(OmissionEntry::new(
                "truncation",
                format!("entity:{}:fact:{}", entity.id, truncation.name),
                truncation.reason.clone(),
                Some(fetch.clone()),
                1,
                query_relevant,
            ));
        }
        if entity.actions_omitted > 0 {
            entries.push(OmissionEntry::new(
                "action",
                format!("entity:{}:actions", entity.id),
                format!(
                    "entity action cap {MAX_ENTITY_ACTIONS} reached; {} actions omitted",
                    entity.actions_omitted
                ),
                Some(format!("state_expand region={}", entity.region)),
                entity.actions_omitted,
                query_relevant,
            ));
        }
    }

    entries.extend(fact_counts.into_values());
    OmissionLedger {
        unit: LedgerUnit::Entities,
        scope: LedgerScope::Page,
        captured: matched,
        delivered: shown,
        omitted,
        remaining,
        entries,
        truncated,
        matched_omitted: Vec::new(),
        status: read_status(context, matched, omitted),
    }
    .finish()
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
    if let Some(argument) = action.kind.required_input() {
        parts.push(format!("requires={argument}"));
    }
    let mut printed = vec![action.name.clone()];
    if let Some(heading) = &action.heading {
        parts.push(format!("heading={}", json_string(heading)));
    }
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
    use state_core::api::{BudgetEstimate, Envelope, ReadContext};
    use state_core::bounded::{FactOmission, FactTruncation};
    use state_core::coverage::{Coverage, Freshness, ScopeId, Timestamp};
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
            heading: None,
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
    fn a_large_omission_ledger_is_grouped_and_stays_bounded() {
        let entries = (0..100)
            .map(|id| {
                OmissionEntry::new(
                    "action",
                    format!("action:{id}"),
                    "outside the page window",
                    Some("state_expand".to_owned()),
                    1,
                    false,
                )
            })
            .collect();
        let ledger = OmissionLedger {
            unit: LedgerUnit::Actions,
            scope: LedgerScope::Page,
            captured: 101,
            delivered: 1,
            omitted: 100,
            remaining: 100,
            entries,
            truncated: Vec::new(),
            matched_omitted: Vec::new(),
            status: ReadStatus::NotDelivered,
        }
        .finish();
        assert_eq!(ledger.entries.len(), 1, "{:?}", ledger.entries);
        assert_eq!(
            ledger
                .entries
                .iter()
                .map(|entry| entry.count)
                .sum::<usize>(),
            100
        );

        let entries = (0..60)
            .map(|id| {
                OmissionEntry::new(
                    "fact",
                    format!("fact:{id}"),
                    format!("reason {id}"),
                    None,
                    1,
                    false,
                )
            })
            .collect();
        let ledger = OmissionLedger {
            unit: LedgerUnit::Facts,
            scope: LedgerScope::Page,
            captured: 60,
            delivered: 0,
            omitted: 60,
            remaining: 60,
            entries,
            truncated: Vec::new(),
            matched_omitted: Vec::new(),
            status: ReadStatus::NotDelivered,
        }
        .finish();
        assert!(
            ledger.entries.len() <= MAX_LEDGER_ENTRIES + 4,
            "{} entries",
            ledger.entries.len()
        );
        assert_eq!(
            ledger
                .entries
                .iter()
                .map(|entry| entry.count)
                .sum::<usize>(),
            60
        );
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
            offset: 0,
            cap: 64,
        }
    }

    fn ledger_context() -> ReadContext {
        ReadContext {
            state_id: StateId::new(1),
            observation_id: ObservationId::new(2),
            scope: ScopeId::from("page"),
            coverage: Coverage::CompleteInScope,
            freshness: Freshness::Observed {
                checked_at: Timestamp::from_millis(10),
            },
            projection: "test".to_owned(),
        }
    }

    #[test]
    fn ledger_accounts_for_cap_facts_and_truncation() {
        let mut bounded = empty_bounded();
        bounded.total_actions = 3;
        bounded.shown = 1;
        bounded
            .omitted_actions
            .insert("action:2".to_owned(), "action cap 1 reached".to_owned());
        bounded
            .omitted_actions
            .insert("action:3".to_owned(), "action cap 1 reached".to_owned());
        let mut delivered = action(1, 10, 1, ProjectionActionKind::Click);
        delivered.omitted_facts.push(FactOmission {
            name: "text".to_owned(),
            reason: "omitted by the selected fact set".to_owned(),
        });
        delivered.truncated_facts.push(FactTruncation {
            name: "value".to_owned(),
            reason: "value clipped to 200 characters".to_owned(),
        });
        bounded.actions.push(delivered);

        let ledger = action_ledger(&bounded, &ledger_context(), Some("open"), 1, &[]);
        assert_eq!(ledger.captured, 3);
        assert_eq!(ledger.delivered, 1);
        assert_eq!(ledger.omitted, 2);
        assert_eq!(ledger.remaining, 2);
        assert_eq!(ledger.captured, ledger.delivered + ledger.omitted);
        assert_eq!(ledger.status, ReadStatus::NotDelivered);
        assert_eq!(
            ledger
                .entries
                .iter()
                .filter(|entry| entry.kind == "action")
                .count(),
            2
        );
        assert_eq!(
            ledger
                .entries
                .iter()
                .filter(|entry| entry.kind == "fact")
                .count(),
            1
        );
        assert_eq!(ledger.truncated.len(), 1);
        assert_eq!(ledger.matched_omitted.len(), 3);
        assert!(ledger.entries.iter().all(|entry| entry.fetch.is_some()));
    }

    #[test]
    fn a_cursor_page_ledger_counts_only_that_page() {
        let mut bounded = empty_bounded();
        bounded.total_actions = 5;
        bounded.offset = 2;
        bounded.shown = 2;
        bounded
            .omitted_actions
            .insert("action:5".to_owned(), "action cap 2 reached".to_owned());

        let ledger = action_ledger(&bounded, &ledger_context(), None, 2, &[]);
        assert_eq!(ledger.captured, 3);
        assert_eq!(ledger.delivered, 2);
        assert_eq!(ledger.omitted, 1);
        assert_eq!(ledger.remaining, 1);
        assert_eq!(ledger.captured, ledger.delivered + ledger.omitted);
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
