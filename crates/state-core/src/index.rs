//! Bitmap indexes for repeated role and flag predicates.
//!
//! Indexes are an accelerator behind the same query interface. An unknown value
//! has its own valid bitmap and is never collapsed into a zero bit. The scan
//! path stays available and must return the same `QueryResult`.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::coverage::Coverage;
use crate::logic::Tri;
use crate::projection::{EntityId, FactValue, Projection};
use crate::query::{Predicate, QueryResult, evaluate};

/// A fixed-size bitmap with a separate valid bitmap.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct Bitmap {
    words: Vec<u64>,
    len: usize,
}

impl Bitmap {
    /// An empty bitmap for `len` entities.
    #[must_use]
    pub fn new(len: usize) -> Self {
        Self {
            words: vec![0; len.div_ceil(64)],
            len,
        }
    }

    /// A bitmap with every bit set.
    #[must_use]
    pub fn full(len: usize) -> Self {
        let mut bitmap = Self::new(len);
        for index in 0..len {
            bitmap.set(index);
        }
        bitmap
    }

    /// Number of entities.
    #[must_use]
    pub const fn len(&self) -> usize {
        self.len
    }

    /// Whether no bit is set.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.words.iter().all(|word| *word == 0)
    }

    /// Sets one bit.
    pub fn set(&mut self, index: usize) {
        if index < self.len {
            self.words[index / 64] |= 1_u64 << (index % 64);
        }
    }

    /// Reads one bit.
    #[must_use]
    pub fn get(&self, index: usize) -> bool {
        index < self.len && (self.words[index / 64] >> (index % 64)) & 1 == 1
    }

    /// Set-bit count.
    #[must_use]
    pub fn count(&self) -> usize {
        self.words
            .iter()
            .map(|word| word.count_ones() as usize)
            .sum()
    }

    /// Intersection.
    #[must_use]
    pub fn and(&self, other: &Self) -> Self {
        Self {
            words: self
                .words
                .iter()
                .zip(&other.words)
                .map(|(left, right)| left & right)
                .collect(),
            len: self.len,
        }
    }

    /// Union.
    #[must_use]
    pub fn or(&self, other: &Self) -> Self {
        Self {
            words: self
                .words
                .iter()
                .zip(&other.words)
                .map(|(left, right)| left | right)
                .collect(),
            len: self.len,
        }
    }

    /// Difference.
    #[must_use]
    pub fn difference(&self, other: &Self) -> Self {
        Self {
            words: self
                .words
                .iter()
                .zip(&other.words)
                .map(|(left, right)| left & !right)
                .collect(),
            len: self.len,
        }
    }

    /// Number of set bits before `position`.
    #[must_use]
    pub fn rank1(&self, position: usize) -> usize {
        let position = position.min(self.len);
        let word = position / 64;
        let offset = position % 64;
        let before = self.words[..word]
            .iter()
            .map(|word| word.count_ones() as usize)
            .sum::<usize>();
        if offset == 0 {
            before
        } else {
            before + (self.words[word] & ((1_u64 << offset) - 1)).count_ones() as usize
        }
    }

    /// Position of the zero-based `index`-th set bit.
    #[must_use]
    pub fn select1(&self, index: usize) -> Option<usize> {
        let mut remaining = index;
        for (word_index, word) in self.words.iter().copied().enumerate() {
            let count = word.count_ones() as usize;
            if remaining < count {
                let mut word = word;
                for _ in 0..remaining {
                    word &= word - 1;
                }
                return Some(word_index * 64 + word.trailing_zeros() as usize);
            }
            remaining -= count;
        }
        None
    }

    /// Set indices in ascending order, using select.
    #[must_use]
    pub fn indices(&self) -> Vec<usize> {
        (0..self.count())
            .filter_map(|index| self.select1(index))
            .collect()
    }
}

/// Memory and size accounting for one index build.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub struct IndexMemory {
    /// Number of entities covered.
    pub entities: usize,
    /// Bits in value bitmaps.
    pub value_bits: usize,
    /// Bits in valid bitmaps.
    pub valid_bits: usize,
    /// Retained bitmap bytes.
    pub retained_bytes: usize,
    /// Temporary construction bytes, including the workload plan.
    pub temporary_bytes: usize,
    /// Peak bytes during build.
    pub build_peak_bytes: usize,
}

/// Roles and flags selected from a query workload.
#[derive(Clone, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub struct IndexPlan {
    /// Roles used by at least one query.
    pub roles: BTreeSet<String>,
    /// Boolean fields used by at least one equality query.
    pub flags: BTreeSet<String>,
}

impl IndexPlan {
    /// Whether the plan selected nothing.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.roles.is_empty() && self.flags.is_empty()
    }
}

/// Selects indexes from recorded queries, not a synthetic mix.
#[must_use]
pub fn select_plan(workload: &[Predicate]) -> IndexPlan {
    let mut plan = IndexPlan::default();
    for predicate in workload {
        collect(predicate, &mut plan);
    }
    plan
}

fn collect(predicate: &Predicate, plan: &mut IndexPlan) {
    match predicate {
        Predicate::Role { value } => {
            plan.roles.insert(value.to_ascii_lowercase());
        }
        Predicate::FactEquals { field, value } => {
            if matches!(value, FactValue::Bool(_)) {
                plan.flags.insert(field.clone());
            }
        }
        Predicate::And { predicates } | Predicate::Or { predicates } => {
            for predicate in predicates {
                collect(predicate, plan);
            }
        }
        Predicate::Not { predicate } => collect(predicate, plan),
        Predicate::NameContains { .. }
        | Predicate::TextContains { .. }
        | Predicate::Region { .. }
        | Predicate::HasAction { .. } => {}
    }
}

/// A built index over one projection.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct QueryIndex {
    len: usize,
    roles: BTreeMap<String, Bitmap>,
    flags: BTreeMap<(String, bool), Bitmap>,
    valid_flags: BTreeMap<String, Bitmap>,
    memory: IndexMemory,
}

impl QueryIndex {
    /// Builds only the indexes selected by `plan`.
    #[must_use]
    pub fn build(projection: &Projection, plan: &IndexPlan) -> Self {
        let len = projection.entities.len();
        let mut roles = BTreeMap::new();
        let mut flags = BTreeMap::new();
        let mut valid_flags = BTreeMap::new();
        for role in &plan.roles {
            roles.insert(role.clone(), Bitmap::new(len));
        }
        for field in &plan.flags {
            flags.insert((field.clone(), true), Bitmap::new(len));
            flags.insert((field.clone(), false), Bitmap::new(len));
            valid_flags.insert(field.clone(), Bitmap::new(len));
        }
        for (index, entity) in projection.entities.iter().enumerate() {
            if let Some(bitmap) = roles.get_mut(&entity.role.to_ascii_lowercase()) {
                bitmap.set(index);
            }
            for field in &plan.flags {
                if let Some(fact) = entity.facts.get(field) {
                    if let FactValue::Bool(value) = fact.value {
                        if let Some(bitmap) = flags.get_mut(&(field.clone(), value)) {
                            bitmap.set(index);
                        }
                        if let Some(valid) = valid_flags.get_mut(field) {
                            valid.set(index);
                        }
                    }
                }
            }
        }
        let value_bits = roles
            .values()
            .chain(flags.values())
            .map(|bitmap| bitmap.words.len() * 64)
            .sum::<usize>();
        let valid_bits = valid_flags
            .values()
            .map(|bitmap| bitmap.words.len() * 64)
            .sum::<usize>();
        let retained_bytes = (value_bits + valid_bits) / 8;
        let temporary_bytes = plan
            .roles
            .len()
            .saturating_add(plan.flags.len())
            .saturating_mul(core::mem::size_of::<String>());
        let memory = IndexMemory {
            entities: len,
            value_bits,
            valid_bits,
            retained_bytes,
            temporary_bytes,
            build_peak_bytes: retained_bytes.saturating_add(temporary_bytes),
        };
        Self {
            len,
            roles,
            flags,
            valid_flags,
            memory,
        }
    }

    /// Builds an index only for the roles/flags in a recorded workload.
    #[must_use]
    pub fn for_workload(projection: &Projection, workload: &[Predicate]) -> (Self, IndexPlan) {
        let plan = select_plan(workload);
        (Self::build(projection, &plan), plan)
    }

    /// Entities covered.
    #[must_use]
    pub const fn len(&self) -> usize {
        self.len
    }

    /// Whether the index covers no entities.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Memory accounting for this index.
    #[must_use]
    pub const fn memory(&self) -> IndexMemory {
        self.memory
    }

    /// Whether a role is indexed.
    #[must_use]
    pub fn indexes_role(&self, role: &str) -> bool {
        self.roles.contains_key(&role.to_ascii_lowercase())
    }

    /// Whether a boolean field is indexed.
    #[must_use]
    pub fn indexes_flag(&self, field: &str) -> bool {
        self.valid_flags.contains_key(field)
    }

    /// Evaluates a predicate using bitmaps where available and per-entity
    /// evaluation elsewhere.
    #[must_use]
    pub fn query(
        &self,
        projection: &Projection,
        scope: crate::coverage::ScopeId,
        coverage: Coverage,
        predicate: &Predicate,
    ) -> (QueryResult, QueryCost) {
        let mut and_operations = 0_u64;
        let sets = self.evaluate(projection, predicate, &mut and_operations);
        let definite = sets.truth.indices();
        let unresolved = sets.unknown.indices();
        let result = QueryResult {
            state_id: projection.state_id,
            projection: projection.algorithm.clone(),
            scope,
            coverage,
            criteria: predicate.describe(),
            definite_matches: definite
                .iter()
                .filter_map(|index| projection.entities.get(*index))
                .map(|entity| entity.id)
                .collect(),
            unresolved_candidates: unresolved
                .iter()
                .filter_map(|index| projection.entities.get(*index))
                .map(|entity| entity.id)
                .collect(),
            conclusive: coverage.is_complete() && unresolved.is_empty(),
            scanned: projection.entities.len(),
        };
        let candidates = definite.len().saturating_add(unresolved.len());
        (
            result,
            QueryCost {
                mode: QueryMode::Indexed,
                and_operations,
                candidate_bits: candidates,
                scanned_entities: 0,
            },
        )
    }

    fn evaluate(&self, projection: &Projection, predicate: &Predicate, ands: &mut u64) -> TriSets {
        match predicate {
            Predicate::Role { value } => {
                let truth = self
                    .roles
                    .get(&value.to_ascii_lowercase())
                    .cloned()
                    .unwrap_or_else(|| Bitmap::new(self.len));
                let unknown = Bitmap::new(self.len);
                let falsity = Bitmap::full(self.len).difference(&truth);
                TriSets {
                    truth,
                    falsity,
                    unknown,
                }
            }
            Predicate::FactEquals { field, value } if matches!(value, FactValue::Bool(_)) => {
                let FactValue::Bool(value) = value else {
                    unreachable!("guarded above");
                };
                let valid = self
                    .valid_flags
                    .get(field)
                    .cloned()
                    .unwrap_or_else(|| Bitmap::new(self.len));
                let truth = self
                    .flags
                    .get(&(field.clone(), *value))
                    .cloned()
                    .unwrap_or_else(|| Bitmap::new(self.len));
                let unknown = Bitmap::full(self.len).difference(&valid);
                let falsity = valid.difference(&truth);
                TriSets {
                    truth,
                    falsity,
                    unknown,
                }
            }
            Predicate::And { predicates } => {
                let mut truth = Bitmap::full(self.len);
                let mut falsity = Bitmap::new(self.len);
                let mut unknown = Bitmap::new(self.len);
                for predicate in predicates {
                    let child = self.evaluate(projection, predicate, ands);
                    truth = truth.and(&child.truth);
                    falsity = falsity.or(&child.falsity);
                    unknown = unknown.or(&child.unknown);
                    *ands = ands.saturating_add(1);
                }
                let known = truth.or(&falsity);
                unknown = unknown.or(&Bitmap::full(self.len).difference(&known));
                TriSets {
                    truth,
                    falsity,
                    unknown,
                }
            }
            Predicate::Or { predicates } => {
                let mut truth = Bitmap::new(self.len);
                let mut falsity = Bitmap::full(self.len);
                let mut unknown = Bitmap::new(self.len);
                for predicate in predicates {
                    let child = self.evaluate(projection, predicate, ands);
                    truth = truth.or(&child.truth);
                    falsity = falsity.and(&child.falsity);
                    unknown = unknown.or(&child.unknown);
                }
                let known = truth.or(&falsity);
                unknown = unknown.or(&Bitmap::full(self.len).difference(&known));
                TriSets {
                    truth,
                    falsity,
                    unknown,
                }
            }
            Predicate::Not { predicate } => {
                let child = self.evaluate(projection, predicate, ands);
                TriSets {
                    truth: child.falsity,
                    falsity: child.truth,
                    unknown: child.unknown,
                }
            }
            _ => self.scan(projection, predicate),
        }
    }

    fn scan(&self, projection: &Projection, predicate: &Predicate) -> TriSets {
        let mut truth = Bitmap::new(self.len);
        let mut falsity = Bitmap::new(self.len);
        let mut unknown = Bitmap::new(self.len);
        for (index, entity) in projection.entities.iter().enumerate() {
            match evaluate(projection, entity, predicate) {
                Tri::True => truth.set(index),
                Tri::False => falsity.set(index),
                Tri::Unknown => unknown.set(index),
            }
        }
        TriSets {
            truth,
            falsity,
            unknown,
        }
    }
}

/// How a query was evaluated.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QueryMode {
    /// Bitmap index.
    Indexed,
    /// Full scan.
    Scanned,
}

/// The cost of one query, separate from its logical result.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct QueryCost {
    /// Evaluation mode.
    pub mode: QueryMode,
    /// Composite AND operations performed.
    pub and_operations: u64,
    /// Candidates touched by the index.
    pub candidate_bits: usize,
    /// Entities evaluated by a scan.
    pub scanned_entities: usize,
}

struct TriSets {
    truth: Bitmap,
    falsity: Bitmap,
    unknown: Bitmap,
}

/// The scan fallback with the same result and a cost record.
#[must_use]
pub fn query_scanned(
    projection: &Projection,
    scope: crate::coverage::ScopeId,
    coverage: Coverage,
    predicate: &Predicate,
) -> (QueryResult, QueryCost) {
    let result = crate::query::query(projection, scope, coverage, predicate);
    (
        result,
        QueryCost {
            mode: QueryMode::Scanned,
            and_operations: 0,
            candidate_bits: projection.entities.len(),
            scanned_entities: projection.entities.len(),
        },
    )
}

/// Explicitly disabled index: the scan path behind the same interface.
#[must_use]
pub fn query_with_index(
    projection: &Projection,
    index: Option<&QueryIndex>,
    scope: crate::coverage::ScopeId,
    coverage: Coverage,
    predicate: &Predicate,
) -> (QueryResult, QueryCost) {
    match index {
        Some(index) => index.query(projection, scope, coverage, predicate),
        None => query_scanned(projection, scope, coverage, predicate),
    }
}

/// Converts a result to its entity ids for contract tests.
#[must_use]
pub fn ids(result: &QueryResult) -> (Vec<EntityId>, Vec<EntityId>) {
    (
        result.definite_matches.clone(),
        result.unresolved_candidates.clone(),
    )
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;
    use crate::builder::{CaptureEnvelope, StateBuilder};
    use crate::capture::{DocumentCapture, DomNodeCapture, NodeType, PageCapture, Rect};
    use crate::coverage::{Consistency, ScopeId, Timestamp};
    use crate::ids::{ConnectionEpoch, DocumentEpoch, FrameId, TargetId};
    use crate::projection::SemanticProjector;

    fn projection() -> Projection {
        let node = |backend, parent, name: &str, attrs: &[(&str, &str)]| DomNodeCapture {
            backend_node_id: backend,
            parent,
            node_type: if name == "#document" {
                NodeType::Document
            } else {
                NodeType::Element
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
                width: 10.0,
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
                title: "Index".to_owned(),
                nodes: vec![
                    node(1, None, "#document", &[]),
                    node(2, Some(0), "MAIN", &[]),
                    node(
                        3,
                        Some(1),
                        "BUTTON",
                        &[("aria-label", "A"), ("disabled", "true")],
                    ),
                    node(4, Some(1), "BUTTON", &[("aria-label", "B")]),
                    node(5, Some(1), "BUTTON", &[("aria-label", "C")]),
                ],
            }],
            ax_nodes: Vec::new(),
            scopes: [(ScopeId::from("page"), Coverage::CompleteInScope)]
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

    fn projection_with_buttons(count: usize) -> Projection {
        let node = |backend: u64, parent: Option<u32>, name: &str, attrs: &[(&str, &str)]| {
            DomNodeCapture {
                backend_node_id: backend,
                parent,
                node_type: if name == "#document" {
                    NodeType::Document
                } else {
                    NodeType::Element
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
                    width: 10.0,
                    height: 10.0,
                }),
                computed_style: BTreeMap::new(),
                click_listener: None,
            }
        };
        let mut nodes = vec![
            node(1, None, "#document", &[]),
            node(2, Some(0), "MAIN", &[]),
        ];
        for index in 0..count {
            let disabled = if index % 2 == 0 { "true" } else { "false" };
            nodes.push(node(
                3 + u64::try_from(index).expect("fits"),
                Some(1),
                "BUTTON",
                &[("aria-label", "X"), ("disabled", disabled)],
            ));
        }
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
                title: "Large".to_owned(),
                nodes,
            }],
            ax_nodes: Vec::new(),
            scopes: [(ScopeId::from("page"), Coverage::CompleteInScope)]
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

    fn predicate() -> Predicate {
        Predicate::And {
            predicates: vec![
                Predicate::Role {
                    value: "button".to_owned(),
                },
                Predicate::Not {
                    predicate: Box::new(Predicate::FactEquals {
                        field: "disabled".to_owned(),
                        value: FactValue::Bool(true),
                    }),
                },
            ],
        }
    }

    #[test]
    fn indexed_and_scanned_results_are_identical_including_unknown() {
        let projection = projection();
        let (index, plan) = QueryIndex::for_workload(&projection, &[predicate()]);
        assert!(plan.roles.contains("button"));
        assert!(plan.flags.contains("disabled"));
        let scope = ScopeId::from("page");
        let (indexed, cost) = index.query(
            &projection,
            scope.clone(),
            Coverage::CompleteInScope,
            &predicate(),
        );
        let (scanned, _) =
            query_scanned(&projection, scope, Coverage::CompleteInScope, &predicate());
        assert_eq!(indexed, scanned);
        assert_eq!(cost.mode, QueryMode::Indexed);
        assert!(cost.and_operations > 0);
        assert_eq!(ids(&indexed), ids(&scanned));

        let unknown = Predicate::FactEquals {
            field: "missing".to_owned(),
            value: FactValue::Bool(true),
        };
        let (indexed, _) = index.query(
            &projection,
            ScopeId::from("page"),
            Coverage::CompleteInScope,
            &unknown,
        );
        let (scanned, _) = query_scanned(
            &projection,
            ScopeId::from("page"),
            Coverage::CompleteInScope,
            &unknown,
        );
        assert_eq!(indexed, scanned);
        assert_ne!(indexed.unresolved_candidates, []);
        assert!(!indexed.conclusive);
    }

    #[test]
    fn a_disabled_index_does_not_change_semantics() {
        let projection = projection();
        let (index, _) = QueryIndex::for_workload(&projection, &[predicate()]);
        let scope = ScopeId::from("page");
        let (with, _) = query_with_index(
            &projection,
            Some(&index),
            scope.clone(),
            Coverage::CompleteInScope,
            &predicate(),
        );
        let (without, cost) = query_with_index(
            &projection,
            None,
            scope,
            Coverage::CompleteInScope,
            &predicate(),
        );
        assert_eq!(with, without);
        assert_eq!(cost.mode, QueryMode::Scanned);
    }

    #[test]
    fn build_and_query_costs_are_reported_for_small_and_large_states() {
        let projection = projection();
        let (index, _) = QueryIndex::for_workload(&projection, &[predicate()]);
        let memory = index.memory();
        assert_eq!(memory.entities, projection.entities.len());
        assert!(memory.value_bits > 0);
        assert!(memory.valid_bits > 0);
        assert!(memory.retained_bytes > 0);
        assert!(memory.build_peak_bytes >= memory.retained_bytes);
        assert!(memory.temporary_bytes <= memory.build_peak_bytes);

        let empty = QueryIndex::build(&projection, &IndexPlan::default());
        assert_eq!(empty.memory().retained_bytes, 0);
    }

    #[test]
    fn rank_and_select_agree_with_set_bits() {
        let mut bitmap = Bitmap::new(130);
        for index in [1, 64, 129] {
            bitmap.set(index);
        }
        assert_eq!(bitmap.count(), 3);
        assert_eq!(bitmap.rank1(65), 2);
        assert_eq!(bitmap.select1(0), Some(1));
        assert_eq!(bitmap.select1(2), Some(129));
        assert_eq!(bitmap.select1(3), None);
        assert_eq!(bitmap.indices(), vec![1, 64, 129]);
    }

    #[test]
    fn large_state_build_and_query_cost_is_reported() {
        let projection = projection_with_buttons(2_000);
        let (index, _) = QueryIndex::for_workload(&projection, &[predicate()]);
        let memory = index.memory();
        assert_eq!(memory.entities, 2_000);
        assert!(memory.retained_bytes > 0);
        assert!(memory.build_peak_bytes >= memory.retained_bytes);

        let (result, cost) = index.query(
            &projection,
            ScopeId::from("page"),
            Coverage::CompleteInScope,
            &Predicate::Role {
                value: "button".to_owned(),
            },
        );
        assert_eq!(result.definite_matches.len(), 2_000);
        assert_eq!(cost.mode, QueryMode::Indexed);
    }

    #[test]
    fn a_workload_selects_only_used_indexes() {
        let projection = projection();
        let workload = vec![Predicate::Role {
            value: "button".to_owned(),
        }];
        let (index, plan) = QueryIndex::for_workload(&projection, &workload);
        assert!(index.indexes_role("button"));
        assert!(!index.indexes_flag("disabled"));
        assert!(plan.flags.is_empty());
    }
}
