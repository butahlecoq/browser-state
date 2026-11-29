//! Flat preorder baseline.
//!
//! Each node stores its parent and the end offset of its subtree. This is the
//! reference backend: simple, predictable, and the default unless measurements
//! justify something else.

use super::{NodeIndex, Topology, TopologyMemory, TreeError, validate_and_compute_ends_with_peak};
use core::ops::Range;

/// A normalized forest stored as a preorder parent array.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FlatTree {
    parents: Vec<Option<NodeIndex>>,
    subtree_ends: Vec<NodeIndex>,
    build_peak_bytes: usize,
}

impl FlatTree {
    /// Builds a forest from a preorder parent array.
    ///
    /// A parent must appear before its children, so `parent[i] < i` for every
    /// node. Multiple roots (`None`) describe multiple documents.
    pub fn from_parents(parents: &[Option<NodeIndex>]) -> Result<Self, TreeError> {
        let (subtree_ends, ancestry_peak_bytes) = validate_and_compute_ends_with_peak(parents)?;
        let retained = parents
            .len()
            .saturating_mul(core::mem::size_of::<Option<NodeIndex>>())
            .saturating_add(
                subtree_ends
                    .len()
                    .saturating_mul(core::mem::size_of::<NodeIndex>()),
            );
        let build_peak_bytes = retained.saturating_add(ancestry_peak_bytes);
        Ok(Self {
            parents: parents.to_vec(),
            subtree_ends,
            build_peak_bytes,
        })
    }

    /// Retained and construction memory for this topology only.
    #[must_use]
    pub fn memory(&self) -> TopologyMemory {
        let parent_bytes = self
            .parents
            .len()
            .saturating_mul(core::mem::size_of::<Option<NodeIndex>>());
        let end_bytes = self
            .subtree_ends
            .len()
            .saturating_mul(core::mem::size_of::<NodeIndex>());
        let retained_bytes = parent_bytes.saturating_add(end_bytes);
        TopologyMemory {
            nodes: self.parents.len(),
            topology_bits: 0,
            word_bytes: parent_bytes,
            rank_bytes: end_bytes,
            retained_bytes,
            temporary_bytes: self.build_peak_bytes.saturating_sub(retained_bytes),
            build_peak_bytes: self.build_peak_bytes,
        }
    }

    /// The underlying preorder parent array.
    #[must_use]
    pub fn parents(&self) -> &[Option<NodeIndex>] {
        &self.parents
    }
}

impl Topology for FlatTree {
    fn len(&self) -> usize {
        self.parents.len()
    }

    fn parent(&self, node: NodeIndex) -> Option<NodeIndex> {
        self.parents[node as usize]
    }

    fn subtree_range(&self, node: NodeIndex) -> Range<NodeIndex> {
        node..self.subtree_ends[node as usize]
    }

    fn children(&self, node: NodeIndex) -> Vec<NodeIndex> {
        let range = self.subtree_range(node);
        ((range.start + 1)..range.end)
            .filter(|child| self.parent(*child) == Some(node))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn subtree_ranges_nest() {
        let tree = FlatTree::from_parents(&[None, Some(0), Some(1), None]).expect("valid");
        assert_eq!(tree.subtree_range(0), 0..3);
        assert_eq!(tree.subtree_range(1), 1..3);
        assert_eq!(tree.subtree_range(2), 2..3);
        assert_eq!(tree.subtree_range(3), 3..4);
    }

    #[test]
    fn roots_are_reported_as_roots() {
        let tree = FlatTree::from_parents(&[None, Some(0), None]).expect("valid");
        assert_eq!(tree.root(1), 0);
        assert_eq!(tree.root(2), 2);
    }
}
