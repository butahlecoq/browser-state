//! The topology seam shared by the Flat and BP backends.
//!
//! `NodeIndex` is a *snapshot index*: a preorder position inside one
//! [`crate::ids::StateId`]. It is not an action reference and must not be used
//! to address a node after the state changes.
//!
//! Both backends implement the same operations over the normalized DOM forest:
//! parent, children, descendants, subtree range, ancestor, and traversal.
//! Nodes from different documents are never merged just because their indices
//! coincide.

pub mod bp;
pub mod flat;

pub use bp::BpTree;
pub use flat::FlatTree;

use core::fmt;
use core::ops::Range;

/// A preorder position inside one captured state.
pub type NodeIndex = u32;

/// Read-only navigation over one normalized DOM forest.
pub trait Topology {
    /// Number of nodes in the forest.
    fn len(&self) -> usize;

    /// Whether the forest has no nodes.
    fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The parent of a node, or `None` for a document root.
    fn parent(&self, node: NodeIndex) -> Option<NodeIndex>;

    /// The half-open range of preorder indices occupied by the subtree.
    fn subtree_range(&self, node: NodeIndex) -> Range<NodeIndex>;

    /// Direct children of a node, in preorder.
    fn children(&self, node: NodeIndex) -> Vec<NodeIndex>;

    /// All strict descendants of a node, in preorder.
    fn descendants(&self, node: NodeIndex) -> Range<NodeIndex> {
        let range = self.subtree_range(node);
        (range.start + 1)..range.end
    }

    /// The ancestor `steps_up` levels above a node; zero returns the node.
    fn ancestor(&self, node: NodeIndex, steps_up: usize) -> Option<NodeIndex> {
        let mut current = node;
        for _ in 0..steps_up {
            current = self.parent(current)?;
        }
        Some(current)
    }

    /// The root of the document tree containing a node.
    fn root(&self, node: NodeIndex) -> NodeIndex {
        let mut current = node;
        while let Some(parent) = self.parent(current) {
            current = parent;
        }
        current
    }
}

/// A malformed forest description.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum TreeError {
    /// A parent index lies outside the forest.
    ParentOutOfRange {
        /// The child index.
        node: usize,
        /// The invalid parent index.
        parent: NodeIndex,
    },
    /// A parent must precede its children in preorder.
    ParentNotBeforeChild {
        /// The child index.
        node: usize,
        /// The parent index.
        parent: NodeIndex,
    },
    /// The parent is not on the current preorder ancestry stack.
    ///
    /// This catches forests whose parent links cross or whose subtrees are not
    /// contiguous, which cannot be produced by a preorder traversal.
    ParentNotAncestor {
        /// The child index.
        node: usize,
        /// The parent index.
        parent: NodeIndex,
    },
    /// The forest has more nodes than a `u32` index can address.
    TooManyNodes {
        /// The rejected node count.
        count: usize,
    },
}

impl fmt::Display for TreeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ParentOutOfRange { node, parent } => {
                write!(f, "node {node} has out-of-range parent {parent}")
            }
            Self::ParentNotBeforeChild { node, parent } => {
                write!(f, "node {node} has parent {parent}, which is not earlier")
            }
            Self::ParentNotAncestor { node, parent } => {
                write!(
                    f,
                    "node {node} has parent {parent}, which is not on its ancestry stack"
                )
            }
            Self::TooManyNodes { count } => {
                write!(f, "forest has {count} nodes, exceeding the u32 index space")
            }
        }
    }
}

impl std::error::Error for TreeError {}

/// Validates a preorder parent array and returns each subtree's end offset.
pub(crate) fn validate_and_compute_ends(
    parents: &[Option<NodeIndex>],
) -> Result<Vec<NodeIndex>, TreeError> {
    if parents.len() > NodeIndex::MAX as usize {
        return Err(TreeError::TooManyNodes {
            count: parents.len(),
        });
    }

    let mut ancestry: Vec<NodeIndex> = Vec::new();
    for (index, parent) in parents.iter().enumerate() {
        match *parent {
            None => ancestry.clear(),
            Some(parent) => {
                let parent_index = parent as usize;
                if parent_index >= parents.len() {
                    return Err(TreeError::ParentOutOfRange {
                        node: index,
                        parent,
                    });
                }
                if parent_index >= index {
                    return Err(TreeError::ParentNotBeforeChild {
                        node: index,
                        parent,
                    });
                }

                while ancestry.last() != Some(&parent) {
                    if ancestry.pop().is_none() {
                        return Err(TreeError::ParentNotAncestor {
                            node: index,
                            parent,
                        });
                    }
                }
            }
        }

        ancestry.push(NodeIndex::try_from(index).expect("node count checked above"));
    }

    let mut ends: Vec<NodeIndex> = (0..parents.len())
        .map(|index| NodeIndex::try_from(index + 1).expect("node count checked above"))
        .collect();

    for (index, parent) in parents.iter().enumerate().rev() {
        if let Some(parent) = *parent {
            ends[parent as usize] = ends[parent as usize].max(ends[index]);
        }
    }

    Ok(ends)
}

#[cfg(test)]
mod tests {
    use super::bp::BpTree;
    use super::flat::FlatTree;
    use super::{NodeIndex, Topology, TreeError};

    fn fixture() -> Vec<Option<NodeIndex>> {
        vec![None, Some(0), Some(1), Some(1), None, Some(4)]
    }

    fn xorshift(state: &mut u64) -> u64 {
        let mut value = *state;
        value ^= value << 13;
        value ^= value >> 7;
        value ^= value << 17;
        *state = value;
        value
    }

    fn random_forest(seed: u64, count: usize) -> Vec<Option<NodeIndex>> {
        let mut state = seed | 1;
        let mut ancestry: Vec<NodeIndex> = Vec::new();
        let mut parents = Vec::with_capacity(count);

        for index in 0..count {
            let parent = if ancestry.is_empty() || xorshift(&mut state) % 6 == 0 {
                ancestry.clear();
                None
            } else {
                let pick =
                    usize::try_from(xorshift(&mut state)).unwrap_or(usize::MAX) % ancestry.len();
                let parent = ancestry[pick];
                ancestry.truncate(pick + 1);
                Some(parent)
            };
            parents.push(parent);
            ancestry
                .push(NodeIndex::try_from(index).expect("test forest fits the u32 index space"));

            if xorshift(&mut state) % 3 == 0 {
                let close = usize::try_from(xorshift(&mut state)).unwrap_or(usize::MAX)
                    % (ancestry.len() + 1);
                for _ in 0..close {
                    ancestry.pop();
                }
            }
        }

        parents
    }

    fn assert_equivalent(parents: &[Option<NodeIndex>]) {
        let flat = FlatTree::from_parents(parents)
            .unwrap_or_else(|error| panic!("flat rejects {parents:?}: {error}"));
        let bp = BpTree::from_parents(parents).expect("bp accepts valid forest");

        assert_eq!(flat.len(), bp.len());
        assert_eq!(flat.is_empty(), bp.is_empty());

        let node_count =
            NodeIndex::try_from(parents.len()).expect("test forests fit the u32 index space");
        for node in 0..node_count {
            assert_eq!(flat.parent(node), bp.parent(node), "parent of {node}");
            assert_eq!(
                flat.subtree_range(node),
                bp.subtree_range(node),
                "subtree of {node}"
            );
            assert_eq!(
                flat.children(node),
                bp.children(node),
                "children of {node} in {parents:?}"
            );
            assert_eq!(
                flat.descendants(node),
                bp.descendants(node),
                "descendants of {node}"
            );
            assert_eq!(flat.root(node), bp.root(node), "root of {node}");

            for steps in 0..=parents.len() {
                assert_eq!(
                    flat.ancestor(node, steps),
                    bp.ancestor(node, steps),
                    "ancestor of {node} by {steps}"
                );
            }
        }
    }

    #[test]
    fn hand_built_forest_is_equivalent() {
        assert_equivalent(&fixture());
    }

    #[test]
    fn empty_forest_is_equivalent() {
        assert_equivalent(&[]);
    }

    #[test]
    fn single_node_forest_is_equivalent() {
        assert_equivalent(&[None]);
    }

    #[test]
    fn chain_forest_is_equivalent() {
        assert_equivalent(&[None, Some(0), Some(1), Some(2), Some(3)]);
    }

    #[test]
    fn star_forest_is_equivalent() {
        assert_equivalent(&[None, Some(0), Some(0), Some(0), Some(0)]);
    }

    #[test]
    fn random_forests_are_equivalent() {
        for seed in 1..=200 {
            for count in 0..=40 {
                assert_equivalent(&random_forest(seed, count));
            }
        }
    }

    #[test]
    fn flat_children_and_ancestors_are_correct() {
        let tree = FlatTree::from_parents(&fixture()).expect("valid forest");
        assert_eq!(tree.children(0), vec![1]);
        assert_eq!(tree.children(1), vec![2, 3]);
        assert_eq!(tree.children(4), vec![5]);
        assert_eq!(tree.descendants(0).collect::<Vec<_>>(), vec![1, 2, 3]);
        assert_eq!(tree.ancestor(3, 1), Some(1));
        assert_eq!(tree.ancestor(3, 2), Some(0));
        assert_eq!(tree.ancestor(3, 3), None);
        assert_eq!(tree.root(3), 0);
        assert_eq!(tree.root(5), 4);
        assert_eq!(tree.subtree_range(1), 1..4);
    }

    #[test]
    fn bp_children_and_ancestors_are_correct() {
        let tree = BpTree::from_parents(&fixture()).expect("valid forest");
        assert_eq!(tree.children(0), vec![1]);
        assert_eq!(tree.children(1), vec![2, 3]);
        assert_eq!(tree.children(4), vec![5]);
        assert_eq!(tree.ancestor(3, 2), Some(0));
        assert_eq!(tree.root(3), 0);
        assert_eq!(tree.subtree_range(0), 0..4);
        assert_eq!(tree.subtree_range(5), 5..6);
    }

    #[test]
    fn malformed_forests_are_rejected() {
        assert_eq!(
            FlatTree::from_parents(&[Some(9)]),
            Err(TreeError::ParentOutOfRange { node: 0, parent: 9 })
        );
        assert_eq!(
            FlatTree::from_parents(&[Some(0)]),
            Err(TreeError::ParentNotBeforeChild { node: 0, parent: 0 })
        );
        assert_eq!(
            BpTree::from_parents(&[None, Some(1), None]),
            Err(TreeError::ParentNotBeforeChild { node: 1, parent: 1 })
        );
        assert_eq!(
            FlatTree::from_parents(&[None, Some(0), Some(1), Some(1), Some(1), Some(3)]),
            Err(TreeError::ParentNotAncestor { node: 5, parent: 3 })
        );
    }
}
