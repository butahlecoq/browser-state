//! Bounded structural delivery for compact observations.
//!
//! The full projection is the addressing contract. This module decides which
//! part of it a compact delivery carries: a page-order action sample, region
//! counts, delivered facts, and an explicit envelope for everything it hid.
//! Formatting, run collapse, and line rendering live above this module.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::api::{
    BudgetEstimate, Envelope, ReadBinding, ReadContext, ReadError, ReadRegistry, estimate_tokens,
};
use crate::delivery::{self, FactPolicy};
pub use crate::delivery::{FactOmission, FactTruncation};
use crate::projection::{
    Entity, ProjectedAction, Projection, ProjectionActionKind, RegionId, RegionKind,
};

/// Default number of actions in one compact observation.
pub const DEFAULT_CAP: usize = 64;

/// The actions a bounded delivery selected from the projection.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Selection {
    /// Every action in page order.
    All,
    /// Actions owned by entities in one region.
    Region(RegionId),
    /// Actions whose name, role, kind, label, region, or facts match a query.
    Query(String),
}

/// Why a bounded delivery failed.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum BoundedError {
    /// The selection was invalid.
    Invalid(String),
    /// The read envelope rejected the binding.
    Read(ReadError),
}

impl BoundedError {
    /// Stable error text for a tool response.
    #[must_use]
    pub fn message(&self) -> String {
        match self {
            Self::Invalid(message) => message.clone(),
            Self::Read(error) => error.code().to_owned(),
        }
    }
}

impl From<ReadError> for BoundedError {
    fn from(error: ReadError) -> Self {
        Self::Read(error)
    }
}

/// One region in a compact delivery.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct RegionDelivery {
    /// Projection-local region id.
    pub id: u32,
    /// Stable region kind.
    pub kind: RegionKind,
    /// Region name, when known.
    pub name: Option<String>,
    /// Number of entities in the region.
    pub entities: usize,
    /// Number of actions owned by entities in the region.
    pub actions: usize,
    /// Number of entities carrying readable data facts.
    pub data_entities: usize,
    /// Region facts omitted before delivery, each with a reason.
    pub omitted_facts: Vec<FactOmission>,
}

/// One action selected for compact delivery.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct ActionDelivery {
    /// Projection-local action id.
    pub id: u32,
    /// Owning entity.
    pub entity: u32,
    /// Owning region.
    pub region: u32,
    /// Action kind.
    pub kind: ProjectionActionKind,
    /// Accessible role.
    pub role: String,
    /// Accessible name.
    pub name: String,
    /// Entity label before any presentation decision.
    pub entity_label: Option<String>,
    /// Facts delivered with this action, already filtered and clipped.
    pub facts: BTreeMap<String, String>,
    /// Facts hidden from this action, each with a reason.
    pub omitted_facts: Vec<FactOmission>,
    /// Kept facts whose text was clipped, each with a truncation reason.
    pub truncated_facts: Vec<FactTruncation>,
    /// Opaque action key a read surface can use to fetch this action later.
    pub fetch: String,
}

/// The result of one bounded delivery.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct BoundedObservation {
    /// Mandatory envelope: state, observation, coverage, freshness, truncation.
    pub envelope: Envelope,
    /// Region summaries in document order.
    pub regions: Vec<RegionDelivery>,
    /// Delivered actions in page order.
    pub actions: Vec<ActionDelivery>,
    /// Actions beyond the cap, keyed by action id, with a reason.
    pub omitted_actions: BTreeMap<String, String>,
    /// Number of actions selected before the cap.
    pub total_actions: usize,
    /// Number of actions delivered.
    pub shown: usize,
    /// Offset of this page within the selection.
    pub offset: usize,
    /// Cap applied to this page.
    pub cap: usize,
}

/// One page of a bounded delivery.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct PageWindow {
    /// Number of selected actions to skip before this page.
    pub offset: usize,
    /// Maximum actions on this page.
    pub cap: usize,
    /// Whether a cursor may continue after this page.
    pub continuation: bool,
}

impl PageWindow {
    /// The first page of a selection.
    #[must_use]
    pub const fn first(cap: usize) -> Self {
        Self {
            offset: 0,
            cap,
            continuation: true,
        }
    }

    /// A page that does not offer a cursor, because the selection is not the
    /// one a cursor can resume.
    #[must_use]
    pub const fn final_page(cap: usize) -> Self {
        Self {
            offset: 0,
            cap,
            continuation: false,
        }
    }

    /// The page after a continuation cursor.
    #[must_use]
    pub const fn after(offset: usize, cap: usize) -> Self {
        Self {
            offset,
            cap,
            continuation: true,
        }
    }
}

/// Delivers the first `cap` actions of a selection.
pub fn deliver(
    projection: &Projection,
    context: &ReadContext,
    binding: &ReadBinding,
    selected: &[&ProjectedAction],
    policy: FactPolicy,
    cap: usize,
    registry: &mut ReadRegistry,
) -> Result<BoundedObservation, BoundedError> {
    deliver_window(
        projection,
        context,
        binding,
        selected,
        policy,
        PageWindow::first(cap),
        registry,
    )
}

/// Delivers at most `cap` actions starting at `offset`.
///
/// The offset comes from a continuation cursor, so a later page starts where
/// the earlier one stopped instead of repeating it.
#[allow(clippy::too_many_arguments)] // delivery inputs plus an explicit page window
pub fn deliver_from(
    projection: &Projection,
    context: &ReadContext,
    binding: &ReadBinding,
    selected: &[&ProjectedAction],
    policy: FactPolicy,
    offset: usize,
    cap: usize,
    registry: &mut ReadRegistry,
) -> Result<BoundedObservation, BoundedError> {
    deliver_window(
        projection,
        context,
        binding,
        selected,
        policy,
        PageWindow::after(offset, cap),
        registry,
    )
}

/// Delivers one page under an explicit window.
#[allow(clippy::too_many_arguments)] // delivery inputs plus an explicit page window
pub fn deliver_window(
    projection: &Projection,
    context: &ReadContext,
    binding: &ReadBinding,
    selected: &[&ProjectedAction],
    policy: FactPolicy,
    window: PageWindow,
    registry: &mut ReadRegistry,
) -> Result<BoundedObservation, BoundedError> {
    check_binding(projection, context, binding)?;
    let PageWindow {
        offset,
        cap,
        continuation,
    } = window;
    let cap = cap.max(1);
    let total_actions = selected.len();
    let offset = offset.min(total_actions);
    let entities = projection
        .entities
        .iter()
        .map(|entity| (entity.id.get(), entity))
        .collect::<BTreeMap<_, _>>();
    let regions = region_deliveries(projection, &entities);
    let mut actions = Vec::new();
    let mut omitted_actions = BTreeMap::new();
    let mut skipped = 0_usize;
    let mut action_fact_omissions = 0_usize;
    let mut action_fact_truncations = 0_usize;
    let mut spent = 0_u64;

    for action in selected.iter().skip(offset).take(cap) {
        let Some(entity) = entities.get(&action.entity.get()) else {
            skipped = skipped.saturating_add(1);
            omitted_actions.insert(
                format!("action:{}", action.id.get()),
                "owning entity is not in the projection".to_owned(),
            );
            continue;
        };
        let (facts, omitted_facts, truncated_facts) = deliver_facts(projection, entity, policy);
        action_fact_omissions = action_fact_omissions.saturating_add(omitted_facts.len());
        action_fact_truncations = action_fact_truncations.saturating_add(truncated_facts.len());
        let fetch = format!("entity:{}", entity.id.get());
        spent = spent.saturating_add(action_cost(action, entity, &facts, &fetch));
        actions.push(ActionDelivery {
            id: action.id.get(),
            entity: action.entity.get(),
            region: entity.region.get(),
            kind: action.kind,
            role: action.role.clone(),
            name: action.name.clone(),
            entity_label: entity.label.clone(),
            facts,
            omitted_facts,
            truncated_facts,
            fetch,
        });
    }

    for action in selected.iter().skip(offset.saturating_add(cap)) {
        omitted_actions.insert(
            format!("action:{}", action.id.get()),
            format!("action cap {cap} reached"),
        );
    }

    let remaining = total_actions.saturating_sub(offset.saturating_add(cap));
    let region_fact_omissions = regions
        .iter()
        .map(|region| region.omitted_facts.len())
        .sum::<usize>();
    let fact_omissions = action_fact_omissions.saturating_add(region_fact_omissions);
    let mut reasons = Vec::new();
    if remaining > 0 {
        reasons.push(format!(
            "action cap {cap} reached; {remaining} actions omitted"
        ));
    }
    if skipped > 0 {
        reasons.push(format!("{skipped} actions have no owning entity"));
    }
    if fact_omissions > 0 {
        reasons.push(format!("{fact_omissions} facts omitted"));
    }
    if action_fact_truncations > 0 {
        reasons.push(format!("{action_fact_truncations} facts truncated"));
    }
    let next_offset = offset.saturating_add(cap);
    let next_cursor = (continuation && next_offset < total_actions)
        .then(|| registry.mint(binding.clone(), next_offset));
    let envelope = envelope_for(context, &reasons, next_cursor, spent);
    let shown = actions.len();
    Ok(BoundedObservation {
        envelope,
        regions,
        actions,
        omitted_actions,
        total_actions,
        shown,
        offset,
        cap,
    })
}

fn check_binding(
    projection: &Projection,
    context: &ReadContext,
    binding: &ReadBinding,
) -> Result<(), BoundedError> {
    if binding.state_id != projection.state_id
        || context.state_id != projection.state_id
        || binding.scope != context.scope
        || binding.projection != projection.algorithm
    {
        return Err(ReadError::CursorMismatch {
            scope: context.scope.clone(),
        }
        .into());
    }
    Ok(())
}

fn envelope_for(
    context: &ReadContext,
    reasons: &[String],
    next_cursor: Option<crate::api::Cursor>,
    spent: u64,
) -> Envelope {
    let reason = reasons.join("; ");
    Envelope {
        state_id: context.state_id,
        observation_id: context.observation_id,
        scope: context.scope.clone(),
        coverage: context.coverage,
        freshness: context.freshness,
        truncated: !reasons.is_empty(),
        omitted_reason: (!reasons.is_empty()).then_some(reason.clone()),
        next_cursor,
        budget: BudgetEstimate {
            tokens: spent.saturating_add(estimate_tokens(&reason)),
            approximate: true,
            limit: None,
        },
    }
}

/// Longest field considered when matching a free-text query.
///
/// Aggregate entities carry the whole page as one label or text fact. A search
/// over such a field makes every descendant action match every query, so
/// fields above this bound are not search keys.
pub const MAX_QUERY_FIELD_CHARS: usize = 400;

/// Selects actions from the projection without touching the browser.
pub fn select<'a>(
    projection: &'a Projection,
    selection: &Selection,
) -> Result<Vec<&'a ProjectedAction>, BoundedError> {
    match selection {
        Selection::All => Ok(projection.actions.iter().collect()),
        Selection::Region(region) => {
            if !projection.regions.iter().any(|entry| entry.id == *region) {
                return Err(BoundedError::Invalid(format!(
                    "region {} is not in the current state",
                    region.get()
                )));
            }
            Ok(projection
                .actions
                .iter()
                .filter(|action| {
                    projection
                        .entity(action.entity)
                        .is_some_and(|entity| entity.region == *region)
                })
                .collect())
        }
        Selection::Query(text) => {
            let needle = text.trim().to_lowercase();
            if needle.is_empty() {
                return Err(BoundedError::Invalid("query must not be empty".to_owned()));
            }
            let entities = projection
                .entities
                .iter()
                .map(|entity| (entity.id.get(), entity))
                .collect::<BTreeMap<_, _>>();
            let region_names = projection
                .regions
                .iter()
                .map(|region| (region.id.get(), region.name.clone().unwrap_or_default()))
                .collect::<BTreeMap<_, _>>();
            Ok(projection
                .actions
                .iter()
                .filter(|action| {
                    let entity = entities.get(&action.entity.get());
                    let mut haystack =
                        format!("{} {} {}", action.name, action.role, action.kind.as_str());
                    if let Some(entity) = entity {
                        // A page-level container's label and text can contain
                        // the whole document. Searching those fields would make
                        // every descendant action match every query, so only
                        // bounded fields are searchable.
                        if let Some(label) = &entity.label
                            && label.chars().count() <= MAX_QUERY_FIELD_CHARS
                        {
                            haystack.push(' ');
                            haystack.push_str(label);
                        }
                        if let Some(name) = region_names.get(&entity.region.get()) {
                            haystack.push(' ');
                            haystack.push_str(name);
                        }
                        for value in entity.facts.values() {
                            if let Some(text) = delivery::searchable_fact(&value.value)
                                && text.chars().count() <= MAX_QUERY_FIELD_CHARS
                            {
                                haystack.push(' ');
                                haystack.push_str(&text);
                            }
                        }
                    }
                    haystack.to_lowercase().contains(&needle)
                })
                .collect())
        }
    }
}

fn region_deliveries(
    projection: &Projection,
    entities: &BTreeMap<u32, &Entity>,
) -> Vec<RegionDelivery> {
    let mut counts = BTreeMap::<u32, usize>::new();
    for action in &projection.actions {
        if let Some(entity) = entities.get(&action.entity.get()) {
            *counts.entry(entity.region.get()).or_default() += 1;
        }
    }
    projection
        .regions
        .iter()
        .map(|region| {
            let prefix = format!("region:{}:", region.id.get());
            let omitted_facts = projection
                .fact_omissions
                .iter()
                .filter_map(|(key, reason)| {
                    key.strip_prefix(&prefix).map(|name| FactOmission {
                        name: name.to_owned(),
                        reason: reason.clone(),
                    })
                })
                .collect();
            RegionDelivery {
                id: region.id.get(),
                kind: region.kind,
                name: region.name.clone(),
                entities: region.entities.len(),
                actions: counts.get(&region.id.get()).copied().unwrap_or(0),
                data_entities: region
                    .entities
                    .iter()
                    .filter_map(|id| entities.get(&id.get()))
                    .filter(|entity| {
                        ["text", "cells", "price", "prices"]
                            .iter()
                            .any(|name| entity.facts.contains_key(*name))
                    })
                    .count(),
                omitted_facts,
            }
        })
        .collect()
}

fn deliver_facts(
    projection: &Projection,
    entity: &Entity,
    policy: FactPolicy,
) -> (
    BTreeMap<String, String>,
    Vec<FactOmission>,
    Vec<FactTruncation>,
) {
    let delivery = delivery::deliver_entity_facts(projection, entity, policy);
    let mut delivered = BTreeMap::new();
    for (name, fact) in &delivery.facts {
        // The section digest belongs to an entity read, not to every action
        // line on that entity. Repeating it per action multiplies a bounded
        // entity fact by the action count.
        if name == "context" {
            continue;
        }
        if let Some(text) = delivery::display_fact(fact) {
            delivered.insert(name.clone(), text);
        }
    }
    (delivered, delivery.omissions, delivery.truncated)
}

fn action_cost(
    action: &ProjectedAction,
    entity: &Entity,
    facts: &BTreeMap<String, String>,
    fetch: &str,
) -> u64 {
    let mut cost = 8_u64;
    for value in [
        action.name.as_str(),
        action.role.as_str(),
        entity.label.as_deref().unwrap_or_default(),
        fetch,
    ] {
        cost = cost.saturating_add(estimate_tokens(value));
    }
    for (name, value) in facts {
        cost = cost
            .saturating_add(estimate_tokens(name))
            .saturating_add(estimate_tokens(value))
            .saturating_add(2);
    }
    cost
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::ENVELOPE_MIN_TOKENS;
    use crate::coverage::{Count, Coverage, Freshness};
    use crate::ids::{ObservationId, StateId};
    use crate::projection::{ActionId, Fact, FactValue, Provenance};

    fn fixture() -> (Projection, ReadContext, ReadBinding) {
        let projection = crate::api::tests::projection();
        let context = ReadContext {
            state_id: projection.state_id,
            observation_id: ObservationId::new(5),
            scope: crate::coverage::ScopeId::from("orders"),
            coverage: Coverage::CompleteInScope,
            freshness: Freshness::Observed {
                checked_at: crate::coverage::Timestamp::from_millis(10),
            },
            projection: projection.algorithm.clone(),
        };
        let binding = ReadBinding {
            state_id: projection.state_id,
            scope: crate::coverage::ScopeId::from("orders"),
            projection: projection.algorithm.clone(),
            query: "none".to_owned(),
            order: "page".to_owned(),
        };
        (projection, context, binding)
    }

    #[test]
    fn query_ignores_unbounded_aggregate_fields() {
        let (mut projection, _, _) = fixture();
        let entity_id = projection.actions[0].entity;
        {
            let entity = projection
                .entities
                .iter_mut()
                .find(|entity| entity.id == entity_id)
                .expect("entity");
            entity.label = Some(format!("push {}", "x".repeat(2_000)));
            entity.facts.insert(
                "text".to_owned(),
                Fact {
                    value: FactValue::Text("push ".repeat(1_000)),
                    provenance: Provenance::Rule("test".to_owned()),
                },
            );
        }
        projection.actions[0].name = "unrelated".to_owned();
        let mut named = projection.actions[0].clone();
        named.id = ActionId::new(named.id.get() + 1);
        named.name = "push".to_owned();
        projection.actions.push(named);
        let selected = select(&projection, &Selection::Query("push".to_owned())).expect("select");
        assert_eq!(selected.len(), 1, "{selected:?}");
        assert_eq!(selected[0].name, "push");
    }

    #[test]
    fn query_selection_on_a_large_projection_stays_fast() {
        let (mut projection, _, _) = fixture();
        let base_entity = projection.entities.first().expect("entity").clone();
        let base_action = projection.actions.first().expect("action").clone();
        for index in 0..20_000u32 {
            let mut entity = base_entity.clone();
            entity.id = crate::projection::EntityId::new(10_000 + index);
            entity.label = Some(format!("row {index}"));
            entity.facts.insert(
                "text".to_owned(),
                Fact {
                    value: FactValue::Text(format!("stable content {index}")),
                    provenance: Provenance::Rule("test".to_owned()),
                },
            );
            let mut action = base_action.clone();
            action.id = ActionId::new(100_000 + index);
            action.entity = entity.id;
            action.name = format!("button {index}");
            projection.actions.push(action);
            projection.entities.push(entity);
        }
        let started = std::time::Instant::now();
        let selected =
            select(&projection, &Selection::Query("no such phrase".to_owned())).expect("select");
        let elapsed = started.elapsed();
        eprintln!(
            "query selection over {} actions took {elapsed:?} ({} matched)",
            projection.actions.len(),
            selected.len()
        );
        assert!(elapsed < std::time::Duration::from_secs(3), "{elapsed:?}");
    }

    #[test]
    fn clean_bounded_surface_reports_the_envelope() {
        let (projection, context, binding) = fixture();
        let mut registry = ReadRegistry::new(4);
        let selected = select(&projection, &Selection::All).expect("all");
        let bounded = deliver(
            &projection,
            &context,
            &binding,
            &selected,
            FactPolicy::default(),
            64,
            &mut registry,
        )
        .expect("deliver");
        assert_eq!(bounded.envelope.state_id, projection.state_id);
        assert_eq!(bounded.envelope.observation_id, ObservationId::new(5));
        assert!(bounded.omitted_actions.is_empty());
        assert_eq!(bounded.total_actions, selected.len());
    }

    #[test]
    fn cap_reports_hidden_actions_and_a_cursor() {
        let (projection, context, binding) = fixture();
        let mut registry = ReadRegistry::new(4);
        let mut second = projection.actions[0].clone();
        second.id = ActionId::new(99);
        let selected = vec![&projection.actions[0], &second, &projection.actions[0]];
        let bounded = deliver(
            &projection,
            &context,
            &binding,
            &selected,
            FactPolicy::default(),
            1,
            &mut registry,
        )
        .expect("deliver");
        assert_eq!(bounded.shown, 1);
        assert!(bounded.envelope.truncated);
        assert!(bounded.envelope.next_cursor.is_some());
        assert_eq!(bounded.omitted_actions.len(), 2);
        assert!(
            bounded
                .envelope
                .omitted_reason
                .as_deref()
                .is_some_and(|reason| reason.contains("action cap 1"))
        );
    }

    #[test]
    fn a_cursor_resumes_after_the_previous_page() {
        let (projection, context, binding) = fixture();
        let mut second = projection.actions[0].clone();
        second.id = ActionId::new(99);
        let mut third = projection.actions[0].clone();
        third.id = ActionId::new(100);
        let selected = vec![&projection.actions[0], &second, &third];
        let mut registry = ReadRegistry::new(4);
        let first = deliver(
            &projection,
            &context,
            &binding,
            &selected,
            FactPolicy::default(),
            1,
            &mut registry,
        )
        .expect("first page");
        assert_eq!(first.cap, 1);
        let cursor = first.envelope.next_cursor.expect("continuation cursor");
        let offset = registry
            .resume_str(cursor.as_str(), &binding)
            .expect("same binding resumes");
        assert_eq!(offset, 1);
        let next = deliver_from(
            &projection,
            &context,
            &binding,
            &selected,
            FactPolicy::default(),
            offset,
            1,
            &mut registry,
        )
        .expect("second page");
        assert_eq!(next.shown, 1);
        assert_eq!(next.actions[0].id, 99);
        assert_eq!(next.omitted_actions.len(), 1);
    }

    #[test]
    fn a_cursor_does_not_cross_a_document_or_connection_epoch() {
        let (projection, context, binding) = fixture();
        let mut second = projection.actions[0].clone();
        second.id = ActionId::new(99);
        let selected = vec![&projection.actions[0], &second];
        let mut registry = ReadRegistry::new(4);
        let first = deliver(
            &projection,
            &context,
            &binding,
            &selected,
            FactPolicy::default(),
            1,
            &mut registry,
        )
        .expect("page");
        let cursor = first.envelope.next_cursor.expect("continuation cursor");
        let mut other = binding.clone();
        other.state_id = StateId::new(99);
        let error = registry
            .resume_str(cursor.as_str(), &other)
            .expect_err("new state must not resume");
        assert!(
            matches!(error, ReadError::CursorMismatch { .. }),
            "{error:?}"
        );
    }

    #[test]
    fn dirty_cap_one_reports_coverage_and_the_omission_count() {
        let (projection, mut context, binding) = fixture();
        context.coverage = Coverage::Partial;
        context.freshness = Freshness::Dirty {
            checked_at: crate::coverage::Timestamp::from_millis(20),
        };
        let mut second = projection.actions[0].clone();
        second.id = ActionId::new(99);
        let selected = vec![&projection.actions[0], &second, &projection.actions[0]];
        let mut registry = ReadRegistry::new(4);
        let bounded = deliver(
            &projection,
            &context,
            &binding,
            &selected,
            FactPolicy::default(),
            1,
            &mut registry,
        )
        .expect("deliver");
        assert_eq!(bounded.envelope.state_id, projection.state_id);
        assert_eq!(bounded.envelope.coverage, Coverage::Partial);
        assert!(matches!(
            bounded.envelope.freshness,
            Freshness::Dirty { .. }
        ));
        assert_eq!(bounded.shown, 1);
        assert_eq!(bounded.total_actions, 3);
        assert_eq!(bounded.omitted_actions.len(), 2);
        assert!(
            bounded
                .envelope
                .omitted_reason
                .as_deref()
                .is_some_and(|reason| reason.contains("2 actions omitted"))
        );
    }

    #[test]
    fn unknown_freshness_is_not_rendered_as_fresh() {
        let (projection, mut context, binding) = fixture();
        context.freshness = Freshness::Unknown;
        let mut registry = ReadRegistry::new(4);
        let selected = select(&projection, &Selection::All).expect("all");
        let bounded = deliver(
            &projection,
            &context,
            &binding,
            &selected,
            FactPolicy::default(),
            64,
            &mut registry,
        )
        .expect("deliver");
        assert_eq!(bounded.envelope.freshness, Freshness::Unknown);
    }

    #[test]
    fn binding_from_another_state_is_a_cursor_mismatch() {
        let (projection, context, mut binding) = fixture();
        binding.state_id = StateId::new(99);
        let mut registry = ReadRegistry::new(4);
        let selected = select(&projection, &Selection::All).expect("all");
        let error = deliver(
            &projection,
            &context,
            &binding,
            &selected,
            FactPolicy::default(),
            64,
            &mut registry,
        )
        .expect_err("mismatch");
        assert!(matches!(
            error,
            BoundedError::Read(ReadError::CursorMismatch { .. })
        ));
    }

    #[test]
    fn unknown_count_is_delivered_as_unknown() {
        let (mut projection, context, binding) = fixture();
        let entity_id = {
            let entity = projection
                .entities
                .iter_mut()
                .find(|entity| !entity.actions.is_empty())
                .expect("entity with an action");
            entity.facts.insert(
                "price".to_owned(),
                Fact {
                    value: FactValue::Count(Count::Unknown),
                    provenance: Provenance::Rule("test".to_owned()),
                },
            );
            entity.id.get()
        };
        let mut registry = ReadRegistry::new(4);
        let selected = select(&projection, &Selection::All).expect("all");
        let bounded = deliver(
            &projection,
            &context,
            &binding,
            &selected,
            FactPolicy::default(),
            64,
            &mut registry,
        )
        .expect("deliver");
        let action = bounded
            .actions
            .iter()
            .find(|action| action.entity == entity_id)
            .expect("delivered action");
        assert_eq!(
            action.facts.get("price").map(String::as_str),
            Some("unknown")
        );
        assert!(
            action
                .omitted_facts
                .iter()
                .all(|omission| omission.name != "price"),
            "{:?}",
            action.omitted_facts
        );
    }

    #[test]
    fn fact_set_omission_is_reported_separately_from_a_missing_fact() {
        let (mut projection, context, binding) = fixture();
        {
            let entity = projection
                .entities
                .iter_mut()
                .find(|entity| !entity.actions.is_empty())
                .expect("entity with an action");
            entity.facts.insert(
                "ax".to_owned(),
                Fact {
                    value: FactValue::Text("provenance".to_owned()),
                    provenance: Provenance::Rule("test".to_owned()),
                },
            );
        }
        let projection = projection.with_fact_set(crate::projection::FactSet::Decision);
        let mut registry = ReadRegistry::new(4);
        let selected = select(&projection, &Selection::All).expect("all");
        let bounded = deliver(
            &projection,
            &context,
            &binding,
            &selected,
            FactPolicy::default(),
            64,
            &mut registry,
        )
        .expect("deliver");
        let omission = bounded
            .actions
            .iter()
            .flat_map(|action| &action.omitted_facts)
            .find(|omission| omission.name == "ax")
            .expect("fact-set omission");
        assert!(
            omission.reason.contains("selected fact set"),
            "{omission:?}"
        );
    }

    #[test]
    fn action_lines_do_not_repeat_the_section_context() {
        let (mut projection, context, binding) = fixture();
        let entity_id = projection.actions[0].entity;
        projection
            .entities
            .iter_mut()
            .find(|entity| entity.id == entity_id)
            .expect("entity")
            .facts
            .insert(
                "context".to_owned(),
                Fact {
                    value: FactValue::Text("Appends an element to the back.".to_owned()),
                    provenance: Provenance::Rule("section-context".to_owned()),
                },
            );
        let mut registry = ReadRegistry::new(4);
        let selected = select(&projection, &Selection::All).expect("all");
        let bounded = deliver(
            &projection,
            &context,
            &binding,
            &selected,
            FactPolicy::default(),
            64,
            &mut registry,
        )
        .expect("deliver");
        let action = bounded
            .actions
            .iter()
            .find(|action| action.entity == entity_id.get())
            .expect("action");
        assert!(!action.facts.contains_key("context"), "{:?}", action.facts);
    }

    #[test]
    fn envelope_minimum_is_available_to_callers() {
        assert_eq!(ENVELOPE_MIN_TOKENS, 24);
    }
}
