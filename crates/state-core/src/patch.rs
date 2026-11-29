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

use crate::api::{Record, full_view_records};
use crate::coverage::ScopeId;
use crate::ids::{ObservationId, StateId};
use crate::observation::{ObservationCheckpoint, ObservationStore};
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
    /// Applies a patch whose base this store holds.
    ///
    /// A base the store does not hold is rejected with a checkpoint path; it
    /// is never silently applied to a different view.
    pub fn apply_patch(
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
            return Err(StoreError::CheckpointRequired {
                held: self.observation_id(),
                supplied: Some(patch.from_observation),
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
