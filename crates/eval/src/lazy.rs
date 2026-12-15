//! Lazy delivery over one captured state.
//!
//! Nothing here captures, clicks, scrolls, or changes focus. Every operation
//! reads the same projection and shares the read envelope, budget, and cursor
//! contract. A full view is always available as the unfiltered fallback.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};
use state_core::api::{
    BatchRead, Cursor, Envelope, ReadBinding, ReadContext, ReadError, ReadPage, ReadRegistry,
    Record, estimate_tokens, expand_entity_records_form, expand_region_records_form,
    full_view_records_form, overview_records, read, read_batch, read_query,
};
use state_core::delivery::{FactPolicy, deliver_entity};
use state_core::projection::{
    ActionId, EntityId, FactSet, ObservationForm, ProjectedAction, Projection,
    ProjectionActionKind, RegionId,
};
use state_core::query::{Predicate, QueryResult};

/// Observation modes from the specification.
///
/// The axes are independent: [`FactSet`] changes which facts are delivered,
/// [`ObservationForm`] changes how the same facts are presented, and the
/// delivery flags add delta or lazy pages. Adjacent modes change one axis.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ObserveMode {
    /// O0: full base projection, full delivery, flat fact rows.
    O0Full,
    /// O1: semantic reduction at the same addressing and action form (H4).
    O1Reduced,
    /// O2: entity/action form at the same reduced facts (H5).
    O2Entities,
    /// O3: O2 plus incremental delivery (H6).
    O3Delta,
    /// O4: O3 plus overview and on-request expansion (H7).
    O4Lazy,
}

impl ObserveMode {
    /// The fact set this mode delivers.
    #[must_use]
    pub const fn fact_set(self) -> FactSet {
        match self {
            Self::O0Full => FactSet::Full,
            Self::O1Reduced | Self::O2Entities | Self::O3Delta | Self::O4Lazy => FactSet::Decision,
        }
    }

    /// The presentation form this mode uses.
    #[must_use]
    pub const fn form(self) -> ObservationForm {
        match self {
            Self::O0Full | Self::O1Reduced => ObservationForm::Facts,
            Self::O2Entities | Self::O3Delta | Self::O4Lazy => ObservationForm::Entities,
        }
    }

    /// Whether this mode delivers patches instead of full pages after the
    /// first observation.
    #[must_use]
    pub const fn uses_delta(self) -> bool {
        matches!(self, Self::O3Delta | Self::O4Lazy)
    }

    /// Whether this mode starts with an overview and expands regions on
    /// request instead of delivering the full view.
    #[must_use]
    pub const fn uses_lazy(self) -> bool {
        matches!(self, Self::O4Lazy)
    }
}

/// Counters recorded for one lazy session.
#[derive(Clone, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub struct LazyMetrics {
    /// Number of API reads.
    pub reads: u64,
    /// Region or entity expansions.
    pub expansions: u64,
    /// Structured queries.
    pub queries: u64,
    /// Full-view fallbacks.
    pub full_fallbacks: u64,
    /// LLM rounds, when an agent is attached. Zero for a scripted run.
    pub llm_rounds: u64,
    /// Approximate tokens returned by all reads.
    pub tokens: u64,
    /// Distinct regions the caller has expanded.
    pub expanded_regions: BTreeSet<RegionId>,
    /// Distinct entities the caller has seen.
    pub seen_entities: BTreeSet<EntityId>,
    /// Patches applied.
    pub patches: u64,
    /// Checkpoints delivered or forced by a lost base, stale state, expired
    /// lease, or a desync.
    pub checkpoints: u64,
    /// Patches rejected because their base was not held or no longer matched
    /// the state.
    pub failed_patch_bases: u64,
    /// Resyncs triggered by delivery loss, a stale base, or a desync.
    pub resyncs: u64,
    /// Patch applications that did not match a full materialization.
    pub desyncs: u64,
    /// Tokens spent re-sending unchanged history rather than a delta.
    pub redundant_tokens: u64,
}

impl LazyMetrics {
    /// Adds another session's counts. Sets are unioned.
    pub fn merge(&mut self, other: &Self) {
        self.reads = self.reads.saturating_add(other.reads);
        self.expansions = self.expansions.saturating_add(other.expansions);
        self.queries = self.queries.saturating_add(other.queries);
        self.full_fallbacks = self.full_fallbacks.saturating_add(other.full_fallbacks);
        self.llm_rounds = self.llm_rounds.saturating_add(other.llm_rounds);
        self.tokens = self.tokens.saturating_add(other.tokens);
        self.expanded_regions
            .extend(other.expanded_regions.iter().copied());
        self.seen_entities
            .extend(other.seen_entities.iter().copied());
    }
}

/// A lazy read plus the catalog of regions not expanded by this call.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct LazyPage {
    /// Envelope-bearing page.
    pub page: ReadPage,
    /// Regions still unexpanded from the caller's point of view.
    pub catalog: Vec<RegionId>,
    /// Whether the catalog fits in this page. A false value means the caller
    /// must continue from `page.envelope.next_cursor`.
    pub catalog_complete: bool,
}

/// One lazy session over a pinned state.
#[derive(Clone, Debug)]
pub struct LazySession {
    projection: Projection,
    context: ReadContext,
    binding: ReadBinding,
    registry: ReadRegistry,
    metrics: LazyMetrics,
    mode: ObserveMode,
    focus_change: Option<String>,
}

impl LazySession {
    /// Starts a session over one projection.
    #[must_use]
    pub fn new(
        projection: Projection,
        context: ReadContext,
        binding: ReadBinding,
        mode: ObserveMode,
    ) -> Self {
        Self {
            projection: projection.with_fact_set(mode.fact_set()),
            context,
            binding,
            registry: ReadRegistry::new(64),
            metrics: LazyMetrics::default(),
            mode,
            focus_change: None,
        }
    }

    /// The active mode.
    #[must_use]
    pub fn mode(&self) -> ObserveMode {
        self.mode
    }

    /// Counters recorded so far.
    #[must_use]
    pub fn metrics(&self) -> &LazyMetrics {
        &self.metrics
    }

    /// Records an LLM round. Delivery metrics do not infer it.
    pub fn note_llm_round(&mut self) {
        self.metrics.llm_rounds = self.metrics.llm_rounds.saturating_add(1);
    }

    /// Records a focus change observed after an action. The overview reports
    /// it as a known global change; delivery never invents one.
    pub fn note_focus_change(&mut self, detail: impl Into<String>) {
        self.focus_change = Some(detail.into());
    }

    /// Reads the overview catalog, including every unexpanded region.
    pub fn overview(&mut self, budget: Option<u64>) -> Result<LazyPage, ReadError> {
        let mut records = overview_records(&self.projection);
        if let Some(focus) = &self.focus_change {
            let mut fields = std::collections::BTreeMap::new();
            fields.insert("kind".to_owned(), "FocusChanged".to_owned());
            fields.insert("detail".to_owned(), focus.clone());
            records.push(Record {
                id: "change:focus".to_owned(),
                cost: estimate_tokens(focus).saturating_add(24),
                fields,
                fetch: "state.expand?change=focus".to_owned(),
            });
        }
        let page = self.read(&records, budget)?;
        let catalog = self
            .projection
            .regions
            .iter()
            .map(|region| region.id)
            .collect();
        let catalog_complete = !page.envelope.truncated;
        Ok(LazyPage {
            page,
            catalog,
            catalog_complete,
        })
    }

    /// Expands one region to its entities.
    pub fn expand_region(
        &mut self,
        region: RegionId,
        budget: Option<u64>,
    ) -> Result<LazyPage, ReadError> {
        self.metrics.expansions = self.metrics.expansions.saturating_add(1);
        self.metrics.expanded_regions.insert(region);
        let records = expand_region_records_form(&self.projection, region, self.mode.form());
        let page = self.read(&records, budget)?;
        self.remember_entities(region);
        let catalog = self
            .projection
            .regions
            .iter()
            .filter(|candidate| !self.metrics.expanded_regions.contains(&candidate.id))
            .map(|candidate| candidate.id)
            .collect();
        let catalog_complete = !page.envelope.truncated;
        Ok(LazyPage {
            page,
            catalog,
            catalog_complete,
        })
    }

    /// Expands one entity to its facts and actions.
    pub fn expand_entity(
        &mut self,
        entity: EntityId,
        budget: Option<u64>,
    ) -> Result<LazyPage, ReadError> {
        self.metrics.expansions = self.metrics.expansions.saturating_add(1);
        let records = expand_entity_records_form(&self.projection, entity, self.mode.form());
        let page = self.read(&records, budget)?;
        self.metrics.seen_entities.insert(entity);
        let catalog = self
            .projection
            .regions
            .iter()
            .filter(|candidate| !self.metrics.expanded_regions.contains(&candidate.id))
            .map(|candidate| candidate.id)
            .collect();
        let catalog_complete = !page.envelope.truncated;
        Ok(LazyPage {
            page,
            catalog,
            catalog_complete,
        })
    }

    /// Runs a structured query and returns its definite matches.
    pub fn query(
        &mut self,
        predicate: &Predicate,
        budget: Option<u64>,
        cursor: Option<&Cursor>,
    ) -> Result<(QueryResult, LazyPage), ReadError> {
        self.metrics.queries = self.metrics.queries.saturating_add(1);
        let query_page = read_query(
            &self.context,
            &self.binding,
            &self.projection,
            predicate,
            budget,
            &mut self.registry,
            cursor,
        )?;
        self.metrics.reads = self.metrics.reads.saturating_add(1);
        self.metrics.tokens = self
            .metrics
            .tokens
            .saturating_add(query_page.page.envelope.budget.tokens);
        for entity in &query_page.result.definite_matches {
            self.metrics.seen_entities.insert(*entity);
        }
        let catalog = self.unexpanded_regions();
        let catalog_complete = !query_page.page.envelope.truncated;
        Ok((
            query_page.result,
            LazyPage {
                page: query_page.page,
                catalog,
                catalog_complete,
            },
        ))
    }

    /// The unfiltered full view. This is the fallback, not a filtered subset.
    pub fn full(&mut self, budget: Option<u64>) -> Result<LazyPage, ReadError> {
        self.metrics.full_fallbacks = self.metrics.full_fallbacks.saturating_add(1);
        let records = full_view_records_form(&self.projection, self.mode.form());
        let page = self.read(&records, budget)?;
        for entity in &self.projection.entities {
            self.metrics.seen_entities.insert(entity.id);
        }
        let catalog = self.unexpanded_regions();
        let catalog_complete = !page.envelope.truncated;
        Ok(LazyPage {
            page,
            catalog,
            catalog_complete,
        })
    }

    /// Merges independent reads under one budget.
    pub fn read_batch(
        &mut self,
        batches: &[BatchRead],
        budget: Option<u64>,
    ) -> Result<Vec<ReadPage>, ReadError> {
        let pages = read_batch(batches, budget, &mut self.registry)?;
        self.metrics.reads = self
            .metrics
            .reads
            .saturating_add(u64::try_from(pages.len()).unwrap_or(u64::MAX));
        for page in &pages {
            self.metrics.tokens = self
                .metrics
                .tokens
                .saturating_add(page.envelope.budget.tokens);
        }
        Ok(pages)
    }

    /// The envelope of a response that could not be produced.
    #[must_use]
    pub fn error_envelope(&self, error: &ReadError, budget: Option<u64>) -> Envelope {
        error.envelope(&self.context, budget)
    }

    fn read(&mut self, records: &[Record], budget: Option<u64>) -> Result<ReadPage, ReadError> {
        let page = read(
            &self.context,
            &self.binding,
            records,
            budget,
            &mut self.registry,
            None,
        )?;
        self.metrics.reads = self.metrics.reads.saturating_add(1);
        self.metrics.tokens = self
            .metrics
            .tokens
            .saturating_add(page.envelope.budget.tokens);
        for record in &page.records {
            if let Some(id) = record.id.strip_prefix("entity:") {
                if let Ok(raw) = id.parse::<u32>() {
                    self.metrics.seen_entities.insert(EntityId::new(raw));
                }
            }
        }
        Ok(page)
    }

    fn remember_entities(&mut self, region: RegionId) {
        if let Some(region) = self.projection.region(region) {
            for entity in &region.entities {
                self.metrics.seen_entities.insert(*entity);
            }
        }
    }

    fn unexpanded_regions(&self) -> Vec<RegionId> {
        self.projection
            .regions
            .iter()
            .filter(|region| !self.metrics.expanded_regions.contains(&region.id))
            .map(|region| region.id)
            .collect()
    }
}

/// One mode's observable result for a recorded projection.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct ModeObservation {
    /// Mode used.
    pub mode: ObserveMode,
    /// Metrics at the end of the run.
    pub metrics: LazyMetrics,
    /// Entity ids actually delivered.
    pub delivered_entities: Vec<EntityId>,
    /// Whether every captured node was reachable through delivered records.
    pub all_entities_delivered: bool,
}

/// O0/O1/O2 results for the same projection and executor facts.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct ModeComparison {
    /// O0: full facts, flat rows.
    pub full: ModeObservation,
    /// O1: reduced facts, flat rows.
    pub reduced: ModeObservation,
    /// O2: reduced facts, entity/action form.
    pub entities: ModeObservation,
}

/// Compares O0/O1/O2 over one recorded state.
///
/// It records delivery cost and whether every projected entity was delivered;
/// it does not run a model or tune the agent.
pub fn compare_modes(
    projection: &Projection,
    context: ReadContext,
    binding: ReadBinding,
    budget: Option<u64>,
) -> Result<ModeComparison, ReadError> {
    let full = observe_mode(
        projection,
        context.clone(),
        binding.clone(),
        budget,
        ObserveMode::O0Full,
    )?;
    let reduced = observe_mode(
        projection,
        context.clone(),
        binding.clone(),
        budget,
        ObserveMode::O1Reduced,
    )?;
    let entities = observe_mode(
        projection,
        context,
        binding,
        budget,
        ObserveMode::O2Entities,
    )?;
    Ok(ModeComparison {
        full,
        reduced,
        entities,
    })
}

/// Delivers one full view in the mode's projection form.
///
/// O0, O1, and O2 deliberately share delivery: only the fact set or the form
/// changes between them. Delta and lazy delivery are separate axes and are
/// exercised by [`ObserveMode::uses_delta`] and [`ObserveMode::uses_lazy`].
fn observe_mode(
    projection: &Projection,
    context: ReadContext,
    binding: ReadBinding,
    budget: Option<u64>,
    mode: ObserveMode,
) -> Result<ModeObservation, ReadError> {
    let mut session = LazySession::new(projection.clone(), context, binding, mode);
    session.full(budget)?;
    Ok(observation(mode, session))
}

/// One fact a task declares that it needs from a specific entity.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct NeededFact {
    /// Entity the fact belongs to, in the full projection.
    pub entity: EntityId,
    /// Stable fact name, such as `label` or `price`.
    pub fact: String,
}

/// A declared-needed fact that the reduced projection no longer carries.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct MissingFact {
    /// Entity that lost the fact.
    pub entity: EntityId,
    /// Fact name.
    pub fact: String,
}

/// The H4 gate: a reduced projection is accepted only when it keeps every
/// fact the task declared as needed.
#[derive(Clone, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub struct ReductionCheck {
    /// Facts present in the full projection but not delivered by the reduced
    /// surface under the selected policy.
    pub missing: Vec<MissingFact>,
}

impl ReductionCheck {
    /// Whether the reduction may be measured as complete for the declared
    /// needs. A missing fact is a loss, not "unknown" and not "complete".
    #[must_use]
    pub fn accepted(&self) -> bool {
        self.missing.is_empty()
    }
}

/// Checks a reduced projection against the facts a task declared needed.
///
/// Entity ids are stable across [`Projection::with_fact_set`], so the check
/// compares the same entity rather than matching by label. The reduced surface
/// is the same [`deliver_entity`] policy the compact MCP surface uses, so
/// a fact hidden by the policy is a loss, not an invisible omission. A fact
/// that the full projection also lacked is a capture gap, not a reduction loss,
/// and is not reported here.
#[must_use]
pub fn check_reduction(
    full: &Projection,
    reduced: &Projection,
    needed: &[NeededFact],
    policy: FactPolicy,
) -> ReductionCheck {
    let mut missing = Vec::new();
    for need in needed {
        let present_in_full = full
            .entity(need.entity)
            .is_some_and(|entity| entity.facts.contains_key(&need.fact));
        let present_in_reduced = reduced
            .entity(need.entity)
            .is_some_and(|entity| deliver_entity(reduced, entity, policy).contains(&need.fact));
        if present_in_full && !present_in_reduced {
            missing.push(MissingFact {
                entity: need.entity,
                fact: need.fact.clone(),
            });
        }
    }
    ReductionCheck { missing }
}

/// Whether two projections offer the same action arguments to the same
/// entities: id, entity, kind, role, name, and target node.
#[must_use]
pub fn same_action_arguments(a: &Projection, b: &Projection) -> bool {
    a.actions.len() == b.actions.len()
        && a.actions.iter().zip(&b.actions).all(|(left, right)| {
            left.id == right.id
                && left.entity == right.entity
                && left.kind == right.kind
                && left.role == right.role
                && left.name == right.name
                && left.node_ref == right.node_ref
        })
}

/// The action a projection offers for one id.
#[must_use]
pub fn action_arguments(projection: &Projection, id: ActionId) -> Option<ActionArguments> {
    projection.action(id).map(ActionArguments::from)
}

/// The argument-bearing fields of one projected action.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct ActionArguments {
    /// Action id.
    pub id: ActionId,
    /// Owning entity.
    pub entity: EntityId,
    /// Kind.
    pub kind: ProjectionActionKind,
    /// Role.
    pub role: String,
    /// Name.
    pub name: String,
}

impl From<&ProjectedAction> for ActionArguments {
    fn from(action: &ProjectedAction) -> Self {
        Self {
            id: action.id,
            entity: action.entity,
            kind: action.kind,
            role: action.role.clone(),
            name: action.name.clone(),
        }
    }
}

fn observation(mode: ObserveMode, session: LazySession) -> ModeObservation {
    let expected = session
        .projection
        .entities
        .iter()
        .map(|entity| entity.id)
        .collect::<BTreeSet<_>>();
    let delivered = session.metrics.seen_entities.clone();
    let all_entities_delivered = expected.is_subset(&delivered);
    ModeObservation {
        mode,
        metrics: session.metrics,
        delivered_entities: delivered.into_iter().collect(),
        all_entities_delivered,
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use state_core::builder::{CaptureEnvelope, StateBuilder};
    use state_core::capture::{DocumentCapture, DomNodeCapture, NodeType, PageCapture, Rect};
    use state_core::coverage::{Consistency, Coverage, ScopeId, Timestamp};
    use state_core::ids::{
        ConnectionEpoch, DocumentEpoch, FrameId, ObservationId, StateId, TargetId,
    };
    use state_core::projection::{
        Fact, FactValue, ObservationForm, Projection, Provenance, SemanticProjector,
    };

    use super::*;

    fn projection() -> Projection {
        let node = |backend, parent, name: &str, attrs: &[(&str, &str)]| DomNodeCapture {
            backend_node_id: backend,
            parent,
            node_type: match name {
                "#text" => NodeType::Text,
                "#document" => NodeType::Document,
                _ => NodeType::Element,
            },
            node_name: name.to_owned(),
            node_value: None,
            current_value: None,
            selected_option: None,
            attributes: attrs
                .iter()
                .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
                .collect(),
            ax_node_id: None,
            layout: Some(Rect {
                x: 0.0,
                y: 0.0,
                width: 20.0,
                height: 10.0,
            }),
            computed_style: BTreeMap::new(),
            click_listener: None,
        };
        let capture = PageCapture {
            connection_epoch: ConnectionEpoch::new(1),
            captured_from: Timestamp::from_millis(1),
            captured_to: Timestamp::from_millis(2),
            consistency: Consistency::BestEffort,
            documents: vec![DocumentCapture {
                base_url: None,
                target: TargetId::new(1),
                frame: FrameId::new(1),
                document_epoch: DocumentEpoch::new(1),
                url: "https://example.test/".to_owned(),
                title: "Orders".to_owned(),
                nodes: vec![
                    node(1, None, "#document", &[]),
                    node(2, Some(0), "FORM", &[("aria-label", "Orders")]),
                    node(3, Some(1), "BUTTON", &[("aria-label", "Approve")]),
                    node(4, Some(1), "BUTTON", &[("aria-label", "Delete")]),
                ],
            }],
            ax_nodes: Vec::new(),
            scopes: [(ScopeId::from("orders"), Coverage::CompleteInScope)]
                .into_iter()
                .collect(),
            evidence: BTreeMap::default(),
            issues: Vec::new(),
        };
        let state = StateBuilder::new(ConnectionEpoch::new(1))
            .accept(&CaptureEnvelope {
                generation: 1,
                capture,
            })
            .expect("state")
            .state;
        SemanticProjector::flat(&state)
    }

    fn context() -> ReadContext {
        ReadContext {
            state_id: StateId::new(1),
            observation_id: ObservationId::new(1),
            scope: ScopeId::from("orders"),
            coverage: Coverage::CompleteInScope,
            freshness: state_core::coverage::Freshness::Observed {
                checked_at: Timestamp::from_millis(2),
            },
            projection: SemanticProjector::ALGORITHM.to_owned(),
        }
    }

    fn binding() -> ReadBinding {
        ReadBinding {
            state_id: StateId::new(1),
            scope: ScopeId::from("orders"),
            projection: SemanticProjector::ALGORITHM.to_owned(),
            query: "none".to_owned(),
            order: "orders".to_owned(),
        }
    }

    #[test]
    fn overview_lists_every_region_and_expansion_keeps_the_rest_of_the_catalog() {
        let projection = projection();
        let mut session = LazySession::new(projection, context(), binding(), ObserveMode::O4Lazy);
        let overview = session.overview(None).expect("overview");
        assert_eq!(overview.catalog.len(), 1);
        assert!(overview.page.envelope.next_cursor.is_none());

        let expanded = session
            .expand_region(overview.catalog[0], None)
            .expect("expand");
        assert_eq!(expanded.catalog, []);
        assert!(expanded.catalog_complete);
        assert_ne!(expanded.page.records, []);
    }

    #[test]
    fn full_view_is_an_unfiltered_fallback() {
        let projection = projection();
        let mut session = LazySession::new(projection, context(), binding(), ObserveMode::O0Full);
        let full = session.full(None).expect("full");
        assert!(full.page.records.len() > 1);
        assert_eq!(session.metrics().full_fallbacks, 1);
        assert!(session.metrics().reads >= 1);
    }

    #[test]
    fn adjacent_modes_change_one_axis() {
        let modes = [
            ObserveMode::O0Full,
            ObserveMode::O1Reduced,
            ObserveMode::O2Entities,
            ObserveMode::O3Delta,
            ObserveMode::O4Lazy,
        ];
        assert_eq!(modes[0].fact_set(), FactSet::Full);
        assert_eq!(modes[0].form(), ObservationForm::Facts);
        assert_eq!(modes[1].fact_set(), FactSet::Decision);
        assert_eq!(modes[1].form(), ObservationForm::Facts);
        assert_eq!(modes[2].fact_set(), FactSet::Decision);
        assert_eq!(modes[2].form(), ObservationForm::Entities);
        assert!(modes[3].uses_delta());
        assert!(!modes[3].uses_lazy());
        assert!(modes[4].uses_delta());
        assert!(modes[4].uses_lazy());

        for pair in modes.windows(2) {
            let changed = [
                pair[0].fact_set() != pair[1].fact_set(),
                pair[0].form() != pair[1].form(),
                pair[0].uses_delta() != pair[1].uses_delta(),
                pair[0].uses_lazy() != pair[1].uses_lazy(),
            ]
            .into_iter()
            .filter(|changed| *changed)
            .count();
            assert_eq!(
                changed, 1,
                "adjacent modes differ on {changed} axes: {pair:?}"
            );
        }
    }

    #[test]
    fn reduction_preserves_addressing_and_action_arguments() {
        let full = projection();
        let reduced = full.clone().with_fact_set(FactSet::Decision);
        assert_eq!(full.regions.len(), reduced.regions.len());
        assert_eq!(full.entities.len(), reduced.entities.len());
        assert!(same_action_arguments(&full, &reduced));

        for (before, after) in full.entities.iter().zip(&reduced.entities) {
            assert_eq!(before.id, after.id);
            assert_eq!(before.region, after.region);
            assert_eq!(before.node_ref, after.node_ref);
            assert_eq!(before.actions, after.actions);
            assert!(
                after
                    .facts
                    .keys()
                    .all(|name| before.facts.contains_key(name))
            );
            assert!(
                after.facts.contains_key("label"),
                "the label is a decision fact"
            );
        }
    }

    #[test]
    fn o1_and_o2_deliver_the_same_normalized_facts() {
        let projection = projection();
        let mut facts_form = LazySession::new(
            projection.clone(),
            context(),
            binding(),
            ObserveMode::O1Reduced,
        );
        let mut entities_form =
            LazySession::new(projection, context(), binding(), ObserveMode::O2Entities);
        let facts_page = facts_form.full(None).expect("facts");
        let entities_page = entities_form.full(None).expect("entities");

        assert_eq!(facts_form.projection, entities_form.projection);
        assert!(same_action_arguments(
            &facts_form.projection,
            &entities_form.projection
        ));
        let entity_facts = |page: &ReadPage| {
            page.records
                .iter()
                .filter(|record| record.id.starts_with("entity:"))
                .map(|record| (record.id.clone(), record.fields.get("facts").cloned()))
                .collect::<BTreeMap<_, _>>()
        };
        assert_eq!(
            entity_facts(&facts_page.page),
            entity_facts(&entities_page.page)
        );
        assert!(
            entities_page
                .page
                .records
                .iter()
                .any(|record| record.id.starts_with("action:")),
            "the entity/action form exposes addressable actions"
        );
    }

    #[test]
    fn decision_set_drops_diagnostics_and_duplicate_text() {
        let mut full = projection();
        full.entities[0].facts.insert(
            "ax".to_owned(),
            Fact {
                value: FactValue::Text("included".to_owned()),
                provenance: Provenance::Rule("accessibility".to_owned()),
            },
        );
        full.entities[0].facts.insert(
            "viewport".to_owned(),
            Fact {
                value: FactValue::Unknown,
                provenance: Provenance::Rule("viewport-not-captured".to_owned()),
            },
        );
        full.entities[0].facts.insert(
            "text".to_owned(),
            Fact {
                value: FactValue::Text("Approve Orders".to_owned()),
                provenance: Provenance::Text,
            },
        );
        full.entities[1].facts.remove("label");
        full.entities[1].facts.insert(
            "text".to_owned(),
            Fact {
                value: FactValue::Text("Delete".to_owned()),
                provenance: Provenance::Text,
            },
        );

        let reduced = full.clone().with_fact_set(FactSet::Decision);
        let labelled = &reduced.entities[0];
        assert!(!labelled.facts.contains_key("ax"));
        assert!(!labelled.facts.contains_key("viewport"));
        assert!(
            !labelled.facts.contains_key("text"),
            "text duplicating a label is not delivered"
        );
        assert!(labelled.facts.contains_key("label"));
        assert!(
            reduced.entities[1].facts.contains_key("text"),
            "text is the only identifier when no label exists"
        );
    }

    #[test]
    fn gate_rejects_a_reduction_that_drops_a_needed_fact() {
        let full = projection();
        let entity = full.entities[0].id;
        assert!(full.entities[0].facts.contains_key("label"));
        let needed = [NeededFact {
            entity,
            fact: "label".to_owned(),
        }];

        let honest = full.clone().with_fact_set(FactSet::Decision);
        assert!(check_reduction(&full, &honest, &needed, FactPolicy::default()).accepted());

        let mut lossy = full.clone();
        lossy.entities[0].facts.remove("label");
        let check = check_reduction(&full, &lossy, &needed, FactPolicy::default());
        assert!(!check.accepted());
        assert_eq!(check.missing.len(), 1);
        assert_eq!(check.missing[0].fact, "label");
    }

    #[test]
    fn gate_uses_the_delivery_policy_and_ignores_a_capture_gap() {
        let full = projection();
        let entity = full.entities[0].id;
        assert!(full.entities[0].facts.contains_key("text"));
        let needed = [NeededFact {
            entity,
            fact: "text".to_owned(),
        }];
        let policy = FactPolicy {
            set: FactSet::Decision,
            ..FactPolicy::default()
        };
        let check = check_reduction(&full, &full, &needed, policy);
        assert!(!check.accepted());
        assert_eq!(check.missing.len(), 1);
        assert_eq!(check.missing[0].fact, "text");

        let missing = [NeededFact {
            entity,
            fact: "serial".to_owned(),
        }];
        assert!(check_reduction(&full, &full, &missing, policy).accepted());
    }

    #[test]
    fn modes_deliver_the_same_entities() {
        let projection = projection();
        let comparison =
            compare_modes(&projection, context(), binding(), None).expect("comparison");
        assert!(comparison.full.all_entities_delivered);
        assert!(comparison.reduced.all_entities_delivered);
        assert!(comparison.entities.all_entities_delivered);
        assert_eq!(
            comparison.full.delivered_entities,
            comparison.reduced.delivered_entities
        );
        assert_eq!(
            comparison.full.delivered_entities,
            comparison.entities.delivered_entities
        );
    }
}
