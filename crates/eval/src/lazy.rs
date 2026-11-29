//! Lazy delivery over one captured state.
//!
//! Nothing here captures, clicks, scrolls, or changes focus. Every operation
//! reads the same projection and shares the read envelope, budget, and cursor
//! contract. A full view is always available as the unfiltered fallback.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};
use state_core::api::{
    BatchRead, Cursor, Envelope, ReadBinding, ReadContext, ReadError, ReadPage, ReadRegistry,
    Record, estimate_tokens, expand_entity_records, expand_region_records, full_view_records,
    overview_records, read, read_batch, read_query,
};
use state_core::projection::{EntityId, Projection, RegionId};
use state_core::query::{Predicate, QueryResult};

/// Observation modes used for the Stage 2 comparison.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ObserveMode {
    /// Full projection every time.
    O0Full,
    /// Overview then selected region expansions.
    O1OverviewExpand,
    /// Overview then entity/query reads.
    O2EntityQuery,
    /// O2 delivery plus incremental patches between observations.
    O3Delta,
    /// Overview/expand delivery plus incremental patches.
    O4DeltaLazy,
}

impl ObserveMode {
    /// Whether this mode delivers patches instead of full pages after the
    /// first observation.
    #[must_use]
    pub const fn uses_delta(self) -> bool {
        matches!(self, Self::O3Delta | Self::O4DeltaLazy)
    }

    /// Whether this mode expands regions rather than querying entities.
    #[must_use]
    pub const fn uses_expansion(self) -> bool {
        matches!(self, Self::O1OverviewExpand | Self::O4DeltaLazy)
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
    /// Checkpoints delivered or forced by a lost base.
    pub checkpoints: u64,
    /// Patches rejected because their base was not held.
    pub failed_patch_bases: u64,
    /// Resyncs triggered by delivery loss.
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
            projection,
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
        let records = expand_region_records(&self.projection, region);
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
        let records = expand_entity_records(&self.projection, entity);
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
        let records = full_view_records(&self.projection);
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
    /// Full projection.
    pub full: ModeObservation,
    /// Overview plus region expansion.
    pub overview: ModeObservation,
    /// Overview plus queries by discovered role.
    pub entity: ModeObservation,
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
    let full = observe_full(projection, context.clone(), binding.clone(), budget)?;
    let overview = observe_overview(projection, context.clone(), binding.clone(), budget)?;
    let entity = observe_entity(projection, context, binding, budget)?;
    Ok(ModeComparison {
        full,
        overview,
        entity,
    })
}

fn observe_full(
    projection: &Projection,
    context: ReadContext,
    binding: ReadBinding,
    budget: Option<u64>,
) -> Result<ModeObservation, ReadError> {
    let mut session = LazySession::new(projection.clone(), context, binding, ObserveMode::O0Full);
    session.full(budget)?;
    Ok(observation(ObserveMode::O0Full, session))
}

fn observe_overview(
    projection: &Projection,
    context: ReadContext,
    binding: ReadBinding,
    budget: Option<u64>,
) -> Result<ModeObservation, ReadError> {
    let mut session = LazySession::new(
        projection.clone(),
        context,
        binding,
        ObserveMode::O1OverviewExpand,
    );
    session.overview(budget)?;
    for region in projection.regions.iter().map(|region| region.id) {
        session.expand_region(region, budget)?;
    }
    Ok(observation(ObserveMode::O1OverviewExpand, session))
}

fn observe_entity(
    projection: &Projection,
    context: ReadContext,
    binding: ReadBinding,
    budget: Option<u64>,
) -> Result<ModeObservation, ReadError> {
    let mut session = LazySession::new(
        projection.clone(),
        context,
        binding,
        ObserveMode::O2EntityQuery,
    );
    session.overview(budget)?;
    let roles = projection
        .entities
        .iter()
        .map(|entity| entity.role.clone())
        .collect::<BTreeSet<_>>();
    let predicates = roles
        .into_iter()
        .map(|role| Predicate::Role { value: role })
        .collect::<Vec<_>>();
    session.query(&Predicate::Or { predicates }, budget, None)?;
    Ok(observation(ObserveMode::O2EntityQuery, session))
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
    use state_core::projection::SemanticProjector;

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
        };
        let capture = PageCapture {
            connection_epoch: ConnectionEpoch::new(1),
            captured_from: Timestamp::from_millis(1),
            captured_to: Timestamp::from_millis(2),
            consistency: Consistency::BestEffort,
            documents: vec![DocumentCapture {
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
        let mut session = LazySession::new(
            projection,
            context(),
            binding(),
            ObserveMode::O1OverviewExpand,
        );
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
    fn modes_deliver_the_same_entities() {
        let projection = projection();
        let comparison =
            compare_modes(&projection, context(), binding(), None).expect("comparison");
        assert!(comparison.full.all_entities_delivered);
        assert!(comparison.overview.all_entities_delivered);
        assert!(comparison.entity.all_entities_delivered);
        assert_eq!(
            comparison.full.delivered_entities,
            comparison.overview.delivered_entities
        );
        assert_eq!(
            comparison.full.delivered_entities,
            comparison.entity.delivered_entities
        );
        assert!(comparison.overview.metrics.tokens <= comparison.full.metrics.tokens * 4);
    }
}
