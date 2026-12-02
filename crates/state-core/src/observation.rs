//! Materialized delivery state for one agent session.
//!
//! The store records what an agent was actually given: which scopes and fields
//! were delivered, at which state and observation versions, and in which
//! order. Delivery is not comprehension; a stored record only says it was
//! sent. Reads are merged into one materialized view, competing updates on one
//! base are rejected, and a checkpoint can recover a lost store.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::api::ReadPage;
use crate::coverage::{Coverage, Freshness, ScopeId, Timestamp};
use crate::ids::{ObservationId, StateId};

/// One scope as the agent last received it.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct DeliveredScope {
    /// Canonical state when the scope was delivered.
    pub state_id: StateId,
    /// Observation version that carried it.
    pub observation_id: ObservationId,
    /// Delivered coverage.
    pub coverage: Coverage,
    /// Delivered freshness.
    pub freshness: Freshness,
    /// Delivery order inside the agent view.
    pub sequence: u64,
}

/// One record as the agent last received it.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct DeliveredRecord {
    /// Owning scope.
    pub scope: ScopeId,
    /// Observation version that carried it.
    pub observation_id: ObservationId,
    /// Included fields.
    pub fields: BTreeMap<String, String>,
    /// Fields that were omitted for size.
    pub omitted_fields: Vec<String>,
    /// How to fetch omitted fields.
    pub fetch: Option<String>,
    /// Delivery order inside the agent view.
    pub sequence: u64,
}

/// Why an apply was refused.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(tag = "code", rename_all = "SCREAMING_SNAKE_CASE")]
pub enum StoreError {
    /// The store lease expired; a fresh overview is required.
    LeaseExpired {
        /// Scope the read was for, when known.
        scope: Option<ScopeId>,
    },
    /// The observation id skips one or more versions.
    SequenceGap {
        /// Expected next id.
        expected: ObservationId,
        /// Supplied id.
        got: ObservationId,
    },
    /// The caller did not hold the base it claims.
    BaseMismatch {
        /// Base held by the store.
        held: ObservationId,
        /// Base supplied by the caller.
        supplied: Option<ObservationId>,
    },
    /// The same observation id carried different content.
    ConflictingUpdate {
        /// Observation id.
        observation: ObservationId,
    },
    /// The page is pinned to an older state than the store.
    StaleState {
        /// State the store holds.
        held: StateId,
        /// State of the supplied page.
        supplied: StateId,
    },
    /// A patch base is not held; a checkpoint is required.
    CheckpointRequired {
        /// Observation the store holds.
        held: ObservationId,
        /// Base the patch was built from.
        supplied: Option<ObservationId>,
    },
}

/// A checkpoint of the whole agent view.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct ObservationCheckpoint {
    /// Agent session.
    pub agent: String,
    /// Page key.
    pub page: String,
    /// Canonical state.
    pub state_id: StateId,
    /// Last applied observation.
    pub observation_id: ObservationId,
    /// Number of applied observations.
    pub sequence: u64,
    /// Delivered scopes.
    pub scopes: BTreeMap<ScopeId, DeliveredScope>,
    /// Delivered records.
    pub records: BTreeMap<String, DeliveredRecord>,
    /// Records explicitly invalidated and no longer served.
    pub invalidated: BTreeMap<String, String>,
    /// Regions whose contents changed without expansion.
    pub frontier: BTreeMap<String, String>,
    /// Signatures of applied patches keyed by produced observation.
    pub patches: BTreeMap<u64, u64>,
}

/// What one apply did.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum ApplyOutcome {
    /// A new observation was applied.
    Applied {
        /// New observation.
        observation: ObservationId,
        /// New delivery sequence.
        sequence: u64,
        /// Newly inserted records.
        inserted: usize,
        /// Records whose fields changed.
        updated: usize,
        /// Identical records that were already held.
        unchanged: usize,
    },
    /// The exact same observation was already applied. Idempotent no-op.
    AlreadyApplied {
        /// Observation that was already held.
        observation: ObservationId,
        /// Sequence it was applied at.
        sequence: u64,
    },
}

/// Lease configuration for one agent store.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct LeaseConfig {
    /// How long a read context stays valid after allocation.
    pub ttl_ms: u64,
}

impl Default for LeaseConfig {
    fn default() -> Self {
        Self { ttl_ms: 30_000 }
    }
}

/// One agent's materialized view of one page.
#[derive(Clone, Debug)]
pub struct ObservationStore {
    agent: String,
    page: String,
    state_id: StateId,
    observation: ObservationId,
    sequence: u64,
    next_id: u64,
    scopes: BTreeMap<ScopeId, DeliveredScope>,
    records: BTreeMap<String, DeliveredRecord>,
    invalidated: BTreeMap<String, String>,
    frontier: BTreeMap<String, String>,
    pub(crate) patches: BTreeMap<u64, u64>,
    lease_until: Option<Timestamp>,
    lease: LeaseConfig,
}

impl ObservationStore {
    /// Starts an empty view for one agent and page.
    #[must_use]
    pub fn new(
        agent: impl Into<String>,
        page: impl Into<String>,
        state_id: StateId,
        lease: LeaseConfig,
    ) -> Self {
        Self {
            agent: agent.into(),
            page: page.into(),
            state_id,
            observation: ObservationId::new(0),
            sequence: 0,
            next_id: 1,
            scopes: BTreeMap::new(),
            records: BTreeMap::new(),
            invalidated: BTreeMap::new(),
            frontier: BTreeMap::new(),
            patches: BTreeMap::new(),
            lease_until: None,
            lease,
        }
    }

    /// Agent session this store belongs to.
    #[must_use]
    pub fn agent(&self) -> &str {
        &self.agent
    }

    /// Page key this store belongs to.
    #[must_use]
    pub fn page(&self) -> &str {
        &self.page
    }

    /// Last applied observation.
    #[must_use]
    pub const fn observation_id(&self) -> ObservationId {
        self.observation
    }

    /// Applied observation count.
    #[must_use]
    pub const fn sequence(&self) -> u64 {
        self.sequence
    }

    /// The state this view is pinned to.
    #[must_use]
    pub const fn state_id(&self) -> StateId {
        self.state_id
    }

    /// Delivered scopes.
    #[must_use]
    pub fn scopes(&self) -> &BTreeMap<ScopeId, DeliveredScope> {
        &self.scopes
    }

    /// Delivered records in stable id order.
    #[must_use]
    pub fn records(&self) -> &BTreeMap<String, DeliveredRecord> {
        &self.records
    }

    /// Records explicitly invalidated with their reason.
    #[must_use]
    pub fn invalidated(&self) -> &BTreeMap<String, String> {
        &self.invalidated
    }

    /// Unexpanded regions known to have changed.
    #[must_use]
    pub fn frontier(&self) -> &BTreeMap<String, String> {
        &self.frontier
    }

    /// The checkpoint to hand to a client whose base is not held.
    #[must_use]
    pub fn recovery(&self) -> ObservationCheckpoint {
        self.checkpoint()
    }

    /// Starts a fresh overview. This always succeeds and resets the lease.
    pub fn overview(&mut self, now: Timestamp) -> ObservationId {
        self.lease_until = Some(Timestamp::from_millis(
            now.as_millis().saturating_add(self.lease.ttl_ms),
        ));
        self.allocate()
    }

    /// Allocates a continuation read. It fails after the lease expires, which
    /// forces a new overview instead of continuing a stale view.
    pub fn begin_read(
        &mut self,
        now: Timestamp,
        scope: Option<ScopeId>,
    ) -> Result<ObservationId, StoreError> {
        if self.lease_expired(now) {
            return Err(StoreError::LeaseExpired { scope });
        }
        self.lease_until = Some(Timestamp::from_millis(
            now.as_millis().saturating_add(self.lease.ttl_ms),
        ));
        Ok(self.allocate())
    }

    /// Whether the read lease expired at `now`.
    #[must_use]
    pub fn lease_expired(&self, now: Timestamp) -> bool {
        self.lease_until
            .is_some_and(|until| now.as_millis() > until.as_millis())
    }

    /// Applies one delivered page.
    ///
    /// `base` is the observation the client says it holds. A missing base is
    /// accepted only for the first apply. Re-applying the same observation is
    /// idempotent; reusing the id with different content is a conflict.
    pub fn apply(
        &mut self,
        page: &ReadPage,
        base: Option<ObservationId>,
    ) -> Result<ApplyOutcome, StoreError> {
        let observation = page.envelope.observation_id;
        if observation < self.observation {
            return Err(StoreError::SequenceGap {
                expected: self.observation,
                got: observation,
            });
        }
        if observation == self.observation {
            if self.same_content(page) {
                return Ok(ApplyOutcome::AlreadyApplied {
                    observation,
                    sequence: self.sequence,
                });
            }
            return Err(StoreError::ConflictingUpdate { observation });
        }
        if observation != ObservationId::new(self.observation.get().saturating_add(1)) {
            return Err(StoreError::SequenceGap {
                expected: ObservationId::new(self.observation.get().saturating_add(1)),
                got: observation,
            });
        }
        let expected_base = (self.observation.get() != 0).then_some(self.observation);
        if base != expected_base {
            return Err(StoreError::BaseMismatch {
                held: self.observation,
                supplied: base,
            });
        }
        if page.envelope.state_id < self.state_id {
            return Err(StoreError::StaleState {
                held: self.state_id,
                supplied: page.envelope.state_id,
            });
        }

        self.sequence = self.sequence.saturating_add(1);
        let sequence = self.sequence;
        let scope = page.envelope.scope.clone();
        self.scopes.insert(
            scope.clone(),
            DeliveredScope {
                state_id: page.envelope.state_id,
                observation_id: observation,
                coverage: page.envelope.coverage,
                freshness: page.envelope.freshness,
                sequence,
            },
        );

        let mut inserted = 0;
        let mut updated = 0;
        let mut unchanged = 0;
        for record in &page.records {
            match self.records.get_mut(&record.id) {
                Some(existing) if existing.fields == record.fields => {
                    existing.scope = scope.clone();
                    existing.observation_id = observation;
                    existing.sequence = sequence;
                    unchanged += 1;
                }
                Some(existing) => {
                    existing.scope = scope.clone();
                    existing.observation_id = observation;
                    existing.fields = record.fields.clone();
                    existing.omitted_fields.clone_from(&record.omitted_fields);
                    existing.fetch.clone_from(&record.fetch);
                    existing.sequence = sequence;
                    updated += 1;
                }
                None => {
                    self.records.insert(
                        record.id.clone(),
                        DeliveredRecord {
                            scope: scope.clone(),
                            observation_id: observation,
                            fields: record.fields.clone(),
                            omitted_fields: record.omitted_fields.clone(),
                            fetch: record.fetch.clone(),
                            sequence,
                        },
                    );
                    inserted += 1;
                }
            }
        }
        self.state_id = page.envelope.state_id;
        self.observation = observation;
        self.next_id = self.next_id.max(observation.get().saturating_add(1));
        Ok(ApplyOutcome::Applied {
            observation,
            sequence,
            inserted,
            updated,
            unchanged,
        })
    }

    /// Snapshots the whole view. Restoring it is equivalent to not losing it.
    #[must_use]
    pub fn checkpoint(&self) -> ObservationCheckpoint {
        ObservationCheckpoint {
            agent: self.agent.clone(),
            page: self.page.clone(),
            state_id: self.state_id,
            observation_id: self.observation,
            sequence: self.sequence,
            scopes: self.scopes.clone(),
            records: self.records.clone(),
            invalidated: self.invalidated.clone(),
            frontier: self.frontier.clone(),
            patches: self.patches.clone(),
        }
    }

    /// Restores a checkpoint. The next read continues from its observation.
    #[must_use]
    pub fn restore(checkpoint: ObservationCheckpoint) -> Self {
        let next_id = checkpoint.observation_id.get().saturating_add(1);
        Self {
            agent: checkpoint.agent,
            page: checkpoint.page,
            state_id: checkpoint.state_id,
            observation: checkpoint.observation_id,
            sequence: checkpoint.sequence,
            next_id,
            scopes: checkpoint.scopes,
            records: checkpoint.records,
            invalidated: checkpoint.invalidated,
            frontier: checkpoint.frontier,
            patches: checkpoint.patches,
            lease_until: None,
            lease: LeaseConfig::default(),
        }
    }

    /// Detects store loss by comparing against a checkpoint.
    #[must_use]
    pub fn matches(&self, checkpoint: &ObservationCheckpoint) -> bool {
        self.agent == checkpoint.agent
            && self.page == checkpoint.page
            && self.state_id == checkpoint.state_id
            && self.observation == checkpoint.observation_id
            && self.sequence == checkpoint.sequence
            && self.scopes == checkpoint.scopes
            && self.records == checkpoint.records
            && self.invalidated == checkpoint.invalidated
            && self.frontier == checkpoint.frontier
            && self.patches == checkpoint.patches
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn upsert(
        &mut self,
        id: &str,
        fields: BTreeMap<String, String>,
        omitted_fields: Vec<String>,
        fetch: Option<String>,
        scope: &ScopeId,
        observation: ObservationId,
        sequence: u64,
    ) {
        self.invalidated.remove(id);
        self.records.insert(
            id.to_owned(),
            DeliveredRecord {
                scope: scope.clone(),
                observation_id: observation,
                fields,
                omitted_fields,
                fetch,
                sequence,
            },
        );
    }

    pub(crate) fn remove(
        &mut self,
        id: &str,
        reason: &str,
        scope: &ScopeId,
        observation: ObservationId,
        sequence: u64,
    ) {
        if self.records.remove(id).is_some() {
            self.invalidated.insert(id.to_owned(), reason.to_owned());
        }
        let _ = (scope, observation, sequence);
    }

    pub(crate) fn invalidate(
        &mut self,
        id: &str,
        reason: &str,
        scope: &ScopeId,
        observation: ObservationId,
        sequence: u64,
    ) {
        self.records.remove(id);
        self.invalidated.insert(id.to_owned(), reason.to_owned());
        let _ = (scope, observation, sequence);
    }

    pub(crate) fn note_frontier(&mut self, id: &str, detail: &str) {
        self.frontier.insert(id.to_owned(), detail.to_owned());
    }

    pub(crate) fn discard_delivered_view(&mut self) {
        self.records.clear();
        self.invalidated.clear();
        self.frontier.clear();
    }

    pub(crate) fn renew_lease(&mut self, now: Timestamp) {
        self.lease_until = Some(Timestamp::from_millis(
            now.as_millis().saturating_add(self.lease.ttl_ms),
        ));
    }

    pub(crate) fn commit(&mut self, state: StateId, observation: ObservationId, sequence: u64) {
        self.state_id = state;
        self.observation = observation;
        self.sequence = sequence;
        self.next_id = self.next_id.max(observation.get().saturating_add(1));
    }

    fn allocate(&mut self) -> ObservationId {
        let id = ObservationId::new(self.next_id);
        self.next_id = self.next_id.saturating_add(1);
        id
    }

    fn same_content(&self, page: &ReadPage) -> bool {
        page.records.iter().all(|record| {
            self.records.get(&record.id).is_some_and(|existing| {
                existing.fields == record.fields
                    && existing.omitted_fields == record.omitted_fields
                    && existing.fetch == record.fetch
            })
        })
    }
}

/// Per-agent and per-page stores. Separate agents never share a view.
#[derive(Clone, Debug, Default)]
pub struct ObservationStores {
    stores: BTreeMap<(String, String), ObservationStore>,
}

impl ObservationStores {
    /// Returns the store for an agent and page, creating it when absent.
    pub fn entry(
        &mut self,
        agent: impl Into<String>,
        page: impl Into<String>,
        state_id: StateId,
        lease: LeaseConfig,
    ) -> &mut ObservationStore {
        self.stores
            .entry((agent.into(), page.into()))
            .or_insert_with_key(|(agent, page)| {
                ObservationStore::new(agent.clone(), page.clone(), state_id, lease)
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::{BudgetEstimate, Envelope, RecordView};

    fn page(state: u64, observation: u64, scope: &str, records: &[(&str, &str)]) -> ReadPage {
        ReadPage {
            envelope: Envelope {
                state_id: StateId::new(state),
                observation_id: ObservationId::new(observation),
                scope: ScopeId::from(scope),
                coverage: Coverage::CompleteInScope,
                freshness: Freshness::Observed {
                    checked_at: Timestamp::from_millis(1),
                },
                truncated: false,
                omitted_reason: None,
                next_cursor: None,
                budget: BudgetEstimate {
                    tokens: 1,
                    approximate: true,
                    limit: None,
                },
            },
            records: records
                .iter()
                .map(|(id, value)| RecordView {
                    id: (*id).to_owned(),
                    fields: [("value".to_owned(), (*value).to_owned())]
                        .into_iter()
                        .collect(),
                    omitted_fields: Vec::new(),
                    fetch: None,
                })
                .collect(),
            omitted: BTreeMap::new(),
        }
    }

    fn store() -> ObservationStore {
        ObservationStore::new("agent-a", "page-1", StateId::new(1), LeaseConfig::default())
    }

    #[test]
    fn applies_in_sequence_and_merges_scopes() {
        let mut store = store();
        let first = store.overview(Timestamp::from_millis(0));
        assert_eq!(first, ObservationId::new(1));
        let outcome = store
            .apply(&page(1, 1, "page", &[("entity:1", "a")]), None)
            .expect("first apply");
        assert!(matches!(outcome, ApplyOutcome::Applied { inserted: 1, .. }));

        let second = store
            .begin_read(Timestamp::from_millis(1), Some(ScopeId::from("list")))
            .expect("lease");
        assert_eq!(second, ObservationId::new(2));
        let outcome = store
            .apply(
                &page(1, 2, "list", &[("entity:2", "b")]),
                Some(ObservationId::new(1)),
            )
            .expect("second apply");
        assert!(matches!(
            outcome,
            ApplyOutcome::Applied {
                inserted: 1,
                unchanged: 0,
                ..
            }
        ));
        assert_eq!(store.records().len(), 2);
        assert_eq!(store.scopes().len(), 2);
        assert_eq!(store.sequence(), 2);
    }

    #[test]
    fn sequence_gaps_and_wrong_bases_are_rejected() {
        let mut store = store();
        store.overview(Timestamp::from_millis(0));
        store
            .apply(&page(1, 1, "page", &[("entity:1", "a")]), None)
            .expect("first apply");

        let gap = store
            .apply(
                &page(1, 3, "page", &[("entity:1", "a")]),
                Some(ObservationId::new(1)),
            )
            .expect_err("gap");
        assert!(matches!(gap, StoreError::SequenceGap { .. }));

        let base = store
            .apply(&page(1, 2, "page", &[("entity:1", "a")]), None)
            .expect_err("missing base");
        assert!(matches!(base, StoreError::BaseMismatch { .. }));
    }

    #[test]
    fn redelivery_is_idempotent_and_conflicts_are_not_merged() {
        let mut store = store();
        store.overview(Timestamp::from_millis(0));
        let first = page(1, 1, "page", &[("entity:1", "a")]);
        store.apply(&first, None).expect("first apply");
        let repeat = store
            .apply(&first, Some(ObservationId::new(1)))
            .expect("idempotent");
        assert!(matches!(
            repeat,
            ApplyOutcome::AlreadyApplied { sequence: 1, .. }
        ));
        assert_eq!(store.sequence(), 1);

        let conflict = store
            .apply(&page(1, 1, "page", &[("entity:1", "changed")]), None)
            .expect_err("conflict");
        assert!(matches!(conflict, StoreError::ConflictingUpdate { .. }));
        assert_eq!(store.records()["entity:1"].fields["value"], "a");
    }

    #[test]
    fn expired_lease_requires_a_new_overview() {
        let mut store = ObservationStore::new(
            "agent-a",
            "page-1",
            StateId::new(1),
            LeaseConfig { ttl_ms: 10 },
        );
        store.overview(Timestamp::from_millis(0));
        let error = store
            .begin_read(Timestamp::from_millis(50), Some(ScopeId::from("page")))
            .expect_err("expired");
        assert!(matches!(error, StoreError::LeaseExpired { .. }));
        let fresh = store.overview(Timestamp::from_millis(50));
        assert_eq!(fresh, ObservationId::new(2));
        assert!(!store.lease_expired(Timestamp::from_millis(50)));
    }

    #[test]
    fn separate_agents_keep_separate_views() {
        let mut stores = ObservationStores::default();
        let a = stores.entry("a", "page", StateId::new(1), LeaseConfig::default());
        a.overview(Timestamp::from_millis(0));
        a.apply(&page(1, 1, "page", &[("entity:1", "a")]), None)
            .expect("apply a");
        let b = stores.entry("b", "page", StateId::new(1), LeaseConfig::default());
        assert_eq!(b.records().len(), 0);
        assert_eq!(b.observation_id(), ObservationId::new(0));
        assert_eq!(
            stores
                .entry("a", "page", StateId::new(1), LeaseConfig::default())
                .records()
                .len(),
            1
        );
    }

    #[test]
    fn checkpoint_restores_a_lost_store() {
        let mut store = store();
        store.overview(Timestamp::from_millis(0));
        store
            .apply(&page(1, 1, "page", &[("entity:1", "a")]), None)
            .expect("apply");
        let checkpoint = store.checkpoint();
        assert!(store.matches(&checkpoint));

        let lost =
            ObservationStore::new("agent-a", "page-1", StateId::new(1), LeaseConfig::default());
        assert!(
            !lost.matches(&checkpoint),
            "an empty store is a detected loss"
        );
        let restored = ObservationStore::restore(checkpoint.clone());
        assert!(restored.matches(&checkpoint));
        assert_eq!(restored.records()["entity:1"].fields["value"], "a");
    }

    #[test]
    fn stale_state_is_rejected_instead_of_served_as_fresh() {
        let mut store =
            ObservationStore::new("agent-a", "page-1", StateId::new(5), LeaseConfig::default());
        store.overview(Timestamp::from_millis(0));
        let error = store
            .apply(&page(4, 1, "page", &[("entity:1", "old")]), None)
            .expect_err("stale");
        assert!(matches!(error, StoreError::StaleState { .. }));
        assert_eq!(store.records().len(), 0);
    }
}
