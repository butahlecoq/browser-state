//! Patches from one delivered observation to the next.
//!
//! A patch updates exactly the representation the client holds: its base is
//! `from_observation`, not merely the previous `state_id`. Applying a patch is
//! equivalent to materializing the next projection in the same scopes. Removed
//! nodes disappear together with their actions and dependent records; a region
//! whose contents changed but which was not expanded reports a frontier change
//! without leaking details.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::api::{ReadPage, Record, full_view_records};
use crate::coverage::{ScopeId, Timestamp};
use crate::ids::{ObservationId, StateId};
use crate::observation::{ApplyOutcome, ObservationCheckpoint, ObservationStore, StoreError};
use crate::projection::{Projection, RegionId};

/// One operation in a patch.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum PatchOp {
    /// Insert or replace a whole record.
    Upsert {
        /// Record id.
        id: String,
        /// New fields.
        fields: BTreeMap<String, String>,
        /// Fields omitted for size.
        omitted_fields: Vec<String>,
        /// Fetch hint for omitted fields.
        fetch: Option<String>,
    },
    /// Remove a record and every dependent record.
    Remove {
        /// Record id.
        id: String,
        /// Records derived from it, such as an action or index row.
        dependents: Vec<String>,
    },
    /// Explicitly invalidate a derived record whose source changed.
    Invalidate {
        /// Record id.
        id: String,
        /// Why it can no longer be trusted.
        reason: String,
    },
    /// An unexpanded region changed. Details stay available by expansion.
    FrontierChanged {
        /// Region record id.
        id: String,
        /// Human-readable change summary with no content.
        detail: String,
    },
}

/// A delta between two delivered observations.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct Patch {
    /// Observation the client must hold.
    pub from_observation: ObservationId,
    /// Observation produced by applying this patch.
    pub to_observation: ObservationId,
    /// State the client holds.
    pub from_state: StateId,
    /// State produced by applying this patch.
    pub to_state: StateId,
    /// Scope the changed records belong to.
    pub scope: ScopeId,
    /// Whether semantic content changed.
    pub semantic_changed: bool,
    /// Whether geometry changed independently of semantics.
    pub layout_changed: bool,
    /// Ordered operations.
    pub ops: Vec<PatchOp>,
}

impl Patch {
    /// Serialized size used for checkpoint-vs-patch selection.
    #[must_use]
    pub fn serialized_cost(&self) -> usize {
        serde_json::to_vec(self).map_or(usize::MAX, |bytes| bytes.len())
    }

    /// Whether this patch carries no change at all.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.ops.is_empty() && !self.semantic_changed && !self.layout_changed
    }
}

/// What applying a patch did.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct PatchOutcome {
    /// Observation now held.
    pub observation: ObservationId,
    /// Delivery sequence.
    pub sequence: u64,
    /// Records inserted or replaced.
    pub upserted: usize,
    /// Records removed or invalidated.
    pub removed: usize,
    /// Frontier changes recorded.
    pub frontier_changes: usize,
}

/// Why the verified apply used the checkpoint path.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CheckpointReason {
    /// The patch base is no longer held.
    BaseLost,
    /// The same observation id already carried different content.
    CompetingUpdate,
    /// The patch skips one or more observations.
    SequenceGap,
    /// The patch belongs to a different state, document, or connection epoch.
    StaleState,
    /// The read lease expired before the patch could be applied.
    LeaseExpired,
    /// Applying the patch produced records that do not match the projection.
    Desync,
    /// The delivered scope is incomplete or stale, so a delta cannot certify it.
    IncompleteScope,
}

impl CheckpointReason {
    /// Human-readable reason for a live delta view.
    #[must_use]
    pub const fn description(self) -> &'static str {
        match self {
            Self::BaseLost => "stale base observation",
            Self::CompetingUpdate => "the same observation carried different content",
            Self::SequenceGap => "observation sequence gap",
            Self::StaleState => "document or connection epoch changed",
            Self::LeaseExpired => "observation lease expired",
            Self::Desync => "applied patch does not match the projection",
            Self::IncompleteScope => "scope is unknown or stale; a delta cannot certify it",
        }
    }
}

/// The facts a delta base must satisfy before a patch can be delivered.
///
/// The live delta view and the eval observation store both call
/// [`delta_checkpoint_reason`]; neither owns a private eligibility policy.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct DeltaBasis {
    /// Observation the caller says it holds.
    pub base: ObservationId,
    /// Observation the store or view actually holds.
    pub held: ObservationId,
    /// State the store or view is pinned to.
    pub held_state: StateId,
    /// State the patch was built from.
    pub patch_from_state: StateId,
    /// State the patch produces.
    pub patch_to_state: StateId,
    /// State of the next projection.
    pub projection_state: StateId,
    /// Whether the document and connection epochs still match.
    pub epochs_match: bool,
    /// Whether the delivered scope is complete.
    pub coverage_complete: bool,
    /// Whether the delivered facts are observed, not stale.
    pub freshness_observed: bool,
}

/// The first reason a delta base is ineligible, in checkpoint order.
#[must_use]
pub fn delta_checkpoint_reason(basis: DeltaBasis) -> Option<CheckpointReason> {
    if basis.base != basis.held {
        return Some(CheckpointReason::BaseLost);
    }
    if basis.patch_from_state != basis.held_state
        || basis.patch_to_state != basis.projection_state
        || basis.patch_to_state < basis.patch_from_state
        || !basis.epochs_match
    {
        return Some(CheckpointReason::StaleState);
    }
    if !basis.coverage_complete || !basis.freshness_observed {
        return Some(CheckpointReason::IncompleteScope);
    }
    None
}

/// What a verified apply did.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum VerifiedApply {
    /// The patch applied and the store matches the projection.
    Patch {
        /// Patch counts.
        outcome: PatchOutcome,
    },
    /// The same patch was already applied; no new work was done.
    Replay {
        /// Patch counts from the replay, all zero.
        outcome: PatchOutcome,
    },
    /// The store applied a checkpoint instead of the patch.
    Checkpoint {
        /// Checkpoint apply counts.
        outcome: ApplyOutcome,
        /// Why the checkpoint path ran.
        reason: CheckpointReason,
    },
}

impl VerifiedApply {
    /// Whether a verification mismatch forced the checkpoint.
    #[must_use]
    pub const fn desync(&self) -> bool {
        matches!(
            self,
            Self::Checkpoint {
                reason: CheckpointReason::Desync,
                ..
            }
        )
    }

    /// Whether the checkpoint path ran.
    #[must_use]
    pub const fn checkpoint_used(&self) -> bool {
        matches!(self, Self::Checkpoint { .. })
    }

    /// Whether this was an idempotent replay of an already-applied patch.
    #[must_use]
    pub const fn replayed(&self) -> bool {
        matches!(self, Self::Replay { .. })
    }
}

/// Patch or checkpoint, chosen by serialized cost.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Delivery {
    /// A delta from the held observation.
    Patch(Patch),
    /// A full checkpoint because a delta is not cheaper or its base is gone.
    Checkpoint(ObservationCheckpoint),
}

/// Cost policy for checkpoint-vs-patch selection.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct DeliveryConfig {
    /// Use a patch only when its serialized size is at most this many bytes.
    /// A base that is no longer held always forces a checkpoint.
    pub max_patch_bytes: usize,
}

impl Default for DeliveryConfig {
    fn default() -> Self {
        Self {
            max_patch_bytes: 8 * 1024,
        }
    }
}

/// Builds the patch that turns `previous` into `next`.
///
/// It compares delivered records and geometry; subtree hashes are not used and
/// never become identity.
#[must_use]
pub fn diff(
    previous: &Projection,
    next: &Projection,
    from_observation: ObservationId,
    to_observation: ObservationId,
) -> Patch {
    let before = records_by_id(previous);
    let after = records_by_id(next);
    let before_ids = before.keys().cloned().collect::<BTreeSet<_>>();
    let after_ids = after.keys().cloned().collect::<BTreeSet<_>>();

    let mut ops = Vec::new();
    let mut semantic = false;

    for dependency in &next.dependencies {
        let source = entity_record_id(previous, dependency.depends_on);
        let Some(target) = entity_record_id(next, dependency.node) else {
            continue;
        };
        let source_changed = source
            .as_ref()
            .is_some_and(|source| before.get(source) != after.get(source));
        let target_changed = before.get(&target) != after.get(&target);
        if (source_changed || target_changed) && after.contains_key(&target) {
            ops.push(PatchOp::Invalidate {
                id: target,
                reason: format!("{:?} dependency changed", dependency.kind),
            });
            semantic = true;
        }
    }
    for dependency in &previous.dependencies {
        let Some(source) = entity_record_id(next, dependency.depends_on) else {
            continue;
        };
        let Some(target) = entity_record_id(next, dependency.node) else {
            continue;
        };
        let source_changed = before.get(&source) != after.get(&source);
        let target_changed = before.get(&target) != after.get(&target);
        if (source_changed || target_changed) && after.contains_key(&target) {
            ops.push(PatchOp::Invalidate {
                id: target,
                reason: format!("{:?} dependency changed", dependency.kind),
            });
            semantic = true;
        }
    }

    for id in before_ids.difference(&after_ids) {
        let dependents = dependents_of(previous, next, id);
        ops.push(PatchOp::Remove {
            id: id.clone(),
            dependents,
        });
        semantic = true;
    }
    for id in after_ids.difference(&before_ids) {
        let record = &after[id];
        ops.push(upsert(record));
        semantic = true;
    }
    for id in before_ids.intersection(&after_ids) {
        if before[id].fields != after[id].fields || before[id].fetch != after[id].fetch {
            ops.push(upsert(&after[id]));
            semantic = true;
        }
    }

    for region in region_frontier(previous, next) {
        ops.push(PatchOp::FrontierChanged {
            id: format!("region:{region}"),
            detail: "region contents changed".to_owned(),
        });
    }

    Patch {
        from_observation,
        to_observation,
        from_state: previous.state_id,
        to_state: next.state_id,
        scope: ScopeId::from("page"),
        semantic_changed: semantic,
        layout_changed: previous.layout != next.layout,
        ops,
    }
}

/// Chooses a patch or a checkpoint for the next observation.
#[must_use]
pub fn choose_delivery(patch: Patch, store: &ObservationStore, config: DeliveryConfig) -> Delivery {
    let base_held = patch.from_observation == store.observation_id()
        && patch.from_state == store.checkpoint().state_id;
    if base_held && patch.serialized_cost() <= config.max_patch_bytes {
        Delivery::Patch(patch)
    } else {
        Delivery::Checkpoint(store.checkpoint())
    }
}

fn signature(patch: &Patch) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    for byte in serde_json::to_vec(patch).unwrap_or_default() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

fn upsert(record: &Record) -> PatchOp {
    PatchOp::Upsert {
        id: record.id.clone(),
        fields: record.fields.clone(),
        omitted_fields: Vec::new(),
        fetch: Some(record.fetch.clone()),
    }
}

fn records_by_id(projection: &Projection) -> BTreeMap<String, Record> {
    full_view_records(projection)
        .into_iter()
        .map(|record| (record.id.clone(), record))
        .collect()
}

fn entity_record_id(projection: &Projection, node: crate::ids::NodeRef) -> Option<String> {
    projection
        .entities
        .iter()
        .find(|entity| entity.node_ref == node)
        .map(|entity| format!("entity:{}", entity.id))
}

fn dependents_of(previous: &Projection, next: &Projection, id: &str) -> Vec<String> {
    let Some(raw) = id.strip_prefix("entity:") else {
        return Vec::new();
    };
    let Ok(entity_id) = raw.parse::<u32>() else {
        return Vec::new();
    };
    let node = previous
        .entities
        .iter()
        .find(|entity| entity.id.get() == entity_id)
        .map(|entity| entity.node_ref);
    let Some(node) = node else {
        return Vec::new();
    };
    let mut dependents = BTreeSet::new();
    for dependency in previous.dependencies.iter().chain(next.dependencies.iter()) {
        if dependency.depends_on == node {
            if let Some(record) = entity_record_id(previous, dependency.node)
                .or_else(|| entity_record_id(next, dependency.node))
            {
                dependents.insert(record);
            }
        }
    }
    dependents.into_iter().collect()
}

fn region_frontier(previous: &Projection, next: &Projection) -> Vec<RegionId> {
    let before = previous
        .regions
        .iter()
        .map(|region| (region.id, region.entities.clone()))
        .collect::<BTreeMap<_, _>>();
    next.regions
        .iter()
        .filter(|region| before.get(&region.id) != Some(&region.entities))
        .map(|region| region.id)
        .collect()
}

impl ObservationStore {
    /// Whether the stored records equal the projection's full view.
    ///
    /// Only ids and fields take part; omitted-field and fetch metadata describe
    /// the same records and do not make a view desync.
    #[must_use]
    pub fn matches_projection(&self, projection: &Projection) -> bool {
        let expected = full_view_records(projection)
            .into_iter()
            .map(|record| (record.id, record.fields))
            .collect::<BTreeMap<_, _>>();
        let live = self
            .records()
            .iter()
            .map(|(id, record)| (id.clone(), record.fields.clone()))
            .collect::<BTreeMap<_, _>>();
        expected == live
    }

    /// Applies a patch and verifies the result against `projection`.
    ///
    /// A lost base, sequence gap, stale state, expired lease, or a record
    /// mismatch falls back to the caller's checkpoint constructor. The store
    /// owns that decision; [`ObservationStore::apply_patch_unchecked`] is the
    /// low-level primitive that skips it.
    ///
    /// Verification compares a full materialized view. A lazy store that has
    /// expanded only some records needs its own expected subset instead.
    pub fn apply_verified<F>(
        &mut self,
        patch: &Patch,
        projection: &Projection,
        now: Timestamp,
        checkpoint: F,
    ) -> Result<VerifiedApply, StoreError>
    where
        F: FnOnce(ObservationId) -> ReadPage,
    {
        if patch.to_observation == self.observation_id() {
            return match self.apply_patch_unchecked(patch) {
                Ok(outcome) => Ok(VerifiedApply::Replay { outcome }),
                Err(error) => {
                    let reason = checkpoint_reason(&error);
                    self.apply_checkpoint(checkpoint, reason, now)
                }
            };
        }
        if self.lease_expired(now) {
            return self.apply_checkpoint(checkpoint, CheckpointReason::LeaseExpired, now);
        }
        let basis = DeltaBasis {
            base: patch.from_observation,
            held: self.observation_id(),
            held_state: self.state_id(),
            patch_from_state: patch.from_state,
            patch_to_state: patch.to_state,
            projection_state: projection.state_id,
            epochs_match: true,
            coverage_complete: true,
            freshness_observed: true,
        };
        if let Some(reason) = delta_checkpoint_reason(basis) {
            return self.apply_checkpoint(checkpoint, reason, now);
        }
        match self.apply_patch_unchecked(patch) {
            Ok(outcome) => {
                if self.matches_projection(projection) {
                    self.renew_lease(now);
                    Ok(VerifiedApply::Patch { outcome })
                } else {
                    self.apply_checkpoint(checkpoint, CheckpointReason::Desync, now)
                }
            }
            Err(error) => {
                let reason = checkpoint_reason(&error);
                self.apply_checkpoint(checkpoint, reason, now)
            }
        }
    }

    fn apply_checkpoint<F>(
        &mut self,
        checkpoint: F,
        reason: CheckpointReason,
        now: Timestamp,
    ) -> Result<VerifiedApply, StoreError>
    where
        F: FnOnce(ObservationId) -> ReadPage,
    {
        let next = ObservationId::new(self.observation_id().get().saturating_add(1));
        let base = (self.observation_id().get() != 0).then_some(self.observation_id());
        let page = checkpoint(next);
        self.discard_delivered_view();
        let outcome = self.apply(&page, base)?;
        self.renew_lease(now);
        Ok(VerifiedApply::Checkpoint { outcome, reason })
    }

    /// Applies a patch without checking the result against a projection.
    ///
    /// This is the low-level primitive used by patch-shape tests. Delivery
    /// callers should use [`ObservationStore::apply_verified`], which owns the
    /// desync and checkpoint policy. A base the store does not hold is still
    /// rejected; it is never silently applied to a different view.
    pub fn apply_patch_unchecked(
        &mut self,
        patch: &Patch,
    ) -> Result<PatchOutcome, crate::observation::StoreError> {
        use crate::observation::StoreError;

        let signature = signature(patch);
        if patch.to_observation == self.observation_id() {
            if self.patches.get(&patch.to_observation.get()) == Some(&signature) {
                return Ok(PatchOutcome {
                    observation: patch.to_observation,
                    sequence: self.sequence(),
                    upserted: 0,
                    removed: 0,
                    frontier_changes: 0,
                });
            }
            return Err(StoreError::ConflictingUpdate {
                observation: patch.to_observation,
            });
        }
        if patch.from_observation != self.observation_id() {
            return Err(StoreError::CheckpointRequired {
                held: self.observation_id(),
                supplied: Some(patch.from_observation),
            });
        }
        if patch.to_observation != ObservationId::new(self.observation_id().get().saturating_add(1))
        {
            return Err(StoreError::SequenceGap {
                expected: ObservationId::new(self.observation_id().get().saturating_add(1)),
                got: patch.to_observation,
            });
        }

        let sequence = self.sequence().saturating_add(1);
        let mut upserted = 0;
        let mut removed = 0;
        let mut frontier_changes = 0;
        for op in &patch.ops {
            match op {
                PatchOp::Upsert {
                    id,
                    fields,
                    omitted_fields,
                    fetch,
                } => {
                    self.upsert(
                        id,
                        fields.clone(),
                        omitted_fields.clone(),
                        fetch.clone(),
                        &patch.scope,
                        patch.to_observation,
                        sequence,
                    );
                    upserted += 1;
                }
                PatchOp::Remove { id, dependents } => {
                    self.remove(
                        id,
                        "removed node",
                        &patch.scope,
                        patch.to_observation,
                        sequence,
                    );
                    for dependent in dependents {
                        self.remove(
                            dependent,
                            "dependency removed",
                            &patch.scope,
                            patch.to_observation,
                            sequence,
                        );
                        removed += 1;
                    }
                    removed += 1;
                }
                PatchOp::Invalidate { id, reason } => {
                    self.invalidate(id, reason, &patch.scope, patch.to_observation, sequence);
                    removed += 1;
                }
                PatchOp::FrontierChanged { id, detail } => {
                    self.note_frontier(id, detail);
                    frontier_changes += 1;
                }
            }
        }
        self.patches.insert(patch.to_observation.get(), signature);
        self.commit(patch.to_state, patch.to_observation, sequence);
        Ok(PatchOutcome {
            observation: patch.to_observation,
            sequence,
            upserted,
            removed,
            frontier_changes,
        })
    }
}

fn checkpoint_reason(error: &StoreError) -> CheckpointReason {
    match error {
        StoreError::CheckpointRequired { .. } | StoreError::BaseMismatch { .. } => {
            CheckpointReason::BaseLost
        }
        StoreError::ConflictingUpdate { .. } => CheckpointReason::CompetingUpdate,
        StoreError::SequenceGap { .. } => CheckpointReason::SequenceGap,
        StoreError::StaleState { .. } => CheckpointReason::StaleState,
        StoreError::LeaseExpired { .. } => CheckpointReason::LeaseExpired,
    }
}

#[cfg(test)]
mod verified_tests {
    use super::*;
    use crate::api::{BudgetEstimate, Envelope, RecordView};
    use crate::coverage::{Coverage, Freshness, Timestamp};
    use crate::ids::StateId;

    fn page(projection: &Projection, observation: ObservationId) -> ReadPage {
        ReadPage {
            envelope: Envelope {
                state_id: projection.state_id,
                observation_id: observation,
                scope: ScopeId::from("page"),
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
            records: full_view_records(projection)
                .into_iter()
                .map(|record| RecordView {
                    id: record.id,
                    fields: record.fields,
                    omitted_fields: Vec::new(),
                    fetch: Some(record.fetch),
                })
                .collect(),
            omitted: BTreeMap::new(),
        }
    }

    fn store_with(projection: &Projection) -> (ObservationStore, ObservationId) {
        let mut store = ObservationStore::new(
            "agent",
            "page",
            projection.state_id,
            crate::observation::LeaseConfig::default(),
        );
        let observation = store.overview(Timestamp::from_millis(1));
        store
            .apply(&page(projection, observation), None)
            .expect("initial page");
        (store, observation)
    }

    fn changed(projection: &Projection) -> Projection {
        let mut next = projection.clone();
        next.entities[0].facts.insert(
            "label".to_owned(),
            crate::projection::Fact {
                value: crate::projection::FactValue::Text("changed".to_owned()),
                provenance: crate::projection::Provenance::Rule("test".to_owned()),
            },
        );
        next
    }

    #[test]
    fn a_verified_patch_applies_without_a_checkpoint() {
        let projection = crate::api::tests::projection();
        let (mut store, observation) = store_with(&projection);
        let next = changed(&projection);
        let patch = diff(
            &projection,
            &next,
            observation,
            ObservationId::new(observation.get() + 1),
        );
        let applied = store
            .apply_verified(&patch, &next, Timestamp::from_millis(1), |id| {
                page(&next, id)
            })
            .expect("apply");
        assert!(
            matches!(applied, VerifiedApply::Patch { .. }),
            "{applied:?}"
        );
        assert!(!applied.desync());
        assert!(!applied.checkpoint_used());
        assert!(store.matches_projection(&next));
    }

    #[test]
    fn a_lost_base_forces_a_checkpoint() {
        let projection = crate::api::tests::projection();
        let (mut store, _observation) = store_with(&projection);
        let next = changed(&projection);
        let patch = diff(
            &projection,
            &next,
            ObservationId::new(99),
            ObservationId::new(100),
        );
        let applied = store
            .apply_verified(&patch, &next, Timestamp::from_millis(1), |id| {
                page(&next, id)
            })
            .expect("checkpoint");
        assert!(
            matches!(
                applied,
                VerifiedApply::Checkpoint {
                    reason: CheckpointReason::BaseLost,
                    ..
                }
            ),
            "{applied:?}"
        );
        assert!(store.matches_projection(&next));
    }

    #[test]
    fn a_record_mismatch_is_a_desync_and_checkpoints() {
        let projection = crate::api::tests::projection();
        let (mut store, observation) = store_with(&projection);
        let next = changed(&projection);
        let patch = diff(
            &projection,
            &projection,
            observation,
            ObservationId::new(observation.get() + 1),
        );
        let applied = store
            .apply_verified(&patch, &next, Timestamp::from_millis(1), |id| {
                page(&next, id)
            })
            .expect("checkpoint");
        assert!(applied.desync(), "{applied:?}");
        assert!(applied.checkpoint_used());
        assert!(matches!(
            applied,
            VerifiedApply::Checkpoint {
                reason: CheckpointReason::Desync,
                ..
            }
        ));
        assert!(store.matches_projection(&next));
    }

    #[test]
    fn a_patch_from_another_state_is_rejected() {
        let projection = crate::api::tests::projection();
        let (mut store, observation) = store_with(&projection);
        let next = changed(&projection);
        let mut patch = diff(
            &projection,
            &next,
            observation,
            ObservationId::new(observation.get() + 1),
        );
        patch.from_state = StateId::new(999);
        let applied = store
            .apply_verified(&patch, &next, Timestamp::from_millis(1), |id| {
                page(&next, id)
            })
            .expect("checkpoint");
        assert!(
            matches!(
                applied,
                VerifiedApply::Checkpoint {
                    reason: CheckpointReason::StaleState,
                    ..
                }
            ),
            "{applied:?}"
        );
        assert!(store.matches_projection(&next));
    }

    #[test]
    fn a_replayed_patch_is_idempotent() {
        let projection = crate::api::tests::projection();
        let (mut store, observation) = store_with(&projection);
        let next = changed(&projection);
        let patch = diff(
            &projection,
            &next,
            observation,
            ObservationId::new(observation.get() + 1),
        );
        store
            .apply_verified(&patch, &next, Timestamp::from_millis(1), |id| {
                page(&next, id)
            })
            .expect("first apply");
        let replay = store
            .apply_verified(&patch, &next, Timestamp::from_millis(1), |id| {
                page(&next, id)
            })
            .expect("replay");
        assert!(matches!(replay, VerifiedApply::Replay { .. }), "{replay:?}");
        assert!(replay.replayed());
        assert!(!replay.checkpoint_used());
        assert!(store.matches_projection(&next));
    }

    #[test]
    fn a_competing_update_on_the_same_observation_is_rejected() {
        let projection = crate::api::tests::projection();
        let (mut store, observation) = store_with(&projection);
        let next = changed(&projection);
        let first = diff(
            &projection,
            &next,
            observation,
            ObservationId::new(observation.get() + 1),
        );
        store
            .apply_verified(&first, &next, Timestamp::from_millis(1), |id| {
                page(&next, id)
            })
            .expect("first apply");

        let mut competing_next = next.clone();
        competing_next.entities[0].facts.insert(
            "label".to_owned(),
            crate::projection::Fact {
                value: crate::projection::FactValue::Text("competing".to_owned()),
                provenance: crate::projection::Provenance::Rule("test".to_owned()),
            },
        );
        let competing = diff(
            &projection,
            &competing_next,
            observation,
            ObservationId::new(observation.get() + 1),
        );
        let applied = store
            .apply_verified(
                &competing,
                &competing_next,
                Timestamp::from_millis(1),
                |id| page(&competing_next, id),
            )
            .expect("checkpoint");
        assert!(
            matches!(
                applied,
                VerifiedApply::Checkpoint {
                    reason: CheckpointReason::CompetingUpdate,
                    ..
                }
            ),
            "{applied:?}"
        );
        assert!(store.matches_projection(&competing_next));
    }

    #[test]
    fn a_sequence_gap_forces_a_checkpoint() {
        let projection = crate::api::tests::projection();
        let (mut store, observation) = store_with(&projection);
        let next = changed(&projection);
        let patch = diff(&projection, &next, observation, ObservationId::new(99));
        let applied = store
            .apply_verified(&patch, &next, Timestamp::from_millis(1), |id| {
                page(&next, id)
            })
            .expect("checkpoint");
        assert!(
            matches!(
                applied,
                VerifiedApply::Checkpoint {
                    reason: CheckpointReason::SequenceGap,
                    ..
                }
            ),
            "{applied:?}"
        );
        assert!(store.matches_projection(&next));
    }

    #[test]
    fn a_patch_for_another_target_state_is_rejected() {
        let projection = crate::api::tests::projection();
        let (mut store, observation) = store_with(&projection);
        let next = changed(&projection);
        let mut patch = diff(
            &projection,
            &next,
            observation,
            ObservationId::new(observation.get() + 1),
        );
        patch.to_state = StateId::new(999);
        let applied = store
            .apply_verified(&patch, &next, Timestamp::from_millis(1), |id| {
                page(&next, id)
            })
            .expect("checkpoint");
        assert!(
            matches!(
                applied,
                VerifiedApply::Checkpoint {
                    reason: CheckpointReason::StaleState,
                    ..
                }
            ),
            "{applied:?}"
        );
        assert!(store.matches_projection(&next));
    }

    #[test]
    fn a_desync_checkpoint_removes_an_extra_record() {
        let projection = crate::api::tests::projection();
        let (mut store, observation) = store_with(&projection);
        let extra = PatchOp::Upsert {
            id: "entity:999".to_owned(),
            fields: BTreeMap::from([("value".to_owned(), "extra".to_owned())]),
            omitted_fields: Vec::new(),
            fetch: None,
        };
        let patch = Patch {
            from_observation: observation,
            to_observation: ObservationId::new(observation.get() + 1),
            from_state: projection.state_id,
            to_state: projection.state_id,
            scope: ScopeId::from("page"),
            semantic_changed: true,
            layout_changed: false,
            ops: vec![extra.clone()],
        };
        let applied = store
            .apply_verified(&patch, &projection, Timestamp::from_millis(1), |id| {
                page(&projection, id)
            })
            .expect("checkpoint");
        assert!(applied.desync(), "{applied:?}");
        assert!(store.matches_projection(&projection));
    }

    #[test]
    fn an_expired_lease_forces_a_checkpoint() {
        let projection = crate::api::tests::projection();
        let (mut store, observation) = store_with(&projection);
        let next = changed(&projection);
        let patch = diff(
            &projection,
            &next,
            observation,
            ObservationId::new(observation.get() + 1),
        );
        let applied = store
            .apply_verified(&patch, &next, Timestamp::from_millis(100_000), |id| {
                page(&next, id)
            })
            .expect("checkpoint");
        assert!(
            matches!(
                applied,
                VerifiedApply::Checkpoint {
                    reason: CheckpointReason::LeaseExpired,
                    ..
                }
            ),
            "{applied:?}"
        );
        assert!(store.matches_projection(&next));
    }
}

#[cfg(test)]
mod delta_basis_tests {
    use super::*;

    fn basis() -> DeltaBasis {
        DeltaBasis {
            base: ObservationId::new(2),
            held: ObservationId::new(2),
            held_state: StateId::new(5),
            patch_from_state: StateId::new(5),
            patch_to_state: StateId::new(6),
            projection_state: StateId::new(6),
            epochs_match: true,
            coverage_complete: true,
            freshness_observed: true,
        }
    }

    #[test]
    fn a_complete_fresh_basis_is_eligible() {
        assert_eq!(delta_checkpoint_reason(basis()), None);
    }

    #[test]
    fn a_lost_base_is_reported_first() {
        let reason = delta_checkpoint_reason(DeltaBasis {
            base: ObservationId::new(1),
            ..basis()
        });
        assert_eq!(reason, Some(CheckpointReason::BaseLost));
    }

    #[test]
    fn a_state_or_epoch_change_requires_a_checkpoint() {
        assert_eq!(
            delta_checkpoint_reason(DeltaBasis {
                patch_from_state: StateId::new(4),
                ..basis()
            }),
            Some(CheckpointReason::StaleState)
        );
        assert_eq!(
            delta_checkpoint_reason(DeltaBasis {
                epochs_match: false,
                ..basis()
            }),
            Some(CheckpointReason::StaleState)
        );
    }

    #[test]
    fn incomplete_coverage_or_stale_freshness_requires_a_checkpoint() {
        assert_eq!(
            delta_checkpoint_reason(DeltaBasis {
                coverage_complete: false,
                ..basis()
            }),
            Some(CheckpointReason::IncompleteScope)
        );
        assert_eq!(
            delta_checkpoint_reason(DeltaBasis {
                freshness_observed: false,
                ..basis()
            }),
            Some(CheckpointReason::IncompleteScope)
        );
    }
}
