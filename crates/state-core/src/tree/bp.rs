//! Balanced-parentheses (BP) topology backend.
//!
//! The forest is encoded as a sequence of `2n` bits: an opening parenthesis for
//! every node in preorder and a closing parenthesis when its subtree ends.
//! Navigation uses a rank directory over 64-bit words, so the topology costs
//! `2n` bits plus a small fixed overhead per word.
//!
//! This is the experimental backend. It shares payloads, refs, and semantics
//! with [`super::flat::FlatTree`]; only the topology representation differs.

use super::{NodeIndex, Topology, TopologyMemory, TreeError, validate_and_compute_ends_with_peak};
use core::ops::Range;

/// A normalized forest encoded as balanced parentheses.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BpTree {
    words: Vec<u64>,
    /// Prefix popcount: `rank[i]` is the number of set bits before word `i`.
    rank: Vec<u32>,
    nodes: u32,
    temporary_bytes: usize,
    build_peak_bytes: usize,
}

impl BpTree {
    /// Builds a forest from the same preorder parent array used by the Flat backend.
    pub fn from_parents(parents: &[Option<NodeIndex>]) -> Result<Self, TreeError> {
        Self::from_parents_with_memory(parents).map(|(tree, _)| tree)
    }

    /// Builds a forest and reports construction and retained memory.
    pub fn from_parents_with_memory(
        parents: &[Option<NodeIndex>],
    ) -> Result<(Self, TopologyMemory), TreeError> {
        let (ends, ancestry_peak_bytes) = validate_and_compute_ends_with_peak(parents)?;
        let nodes = NodeIndex::try_from(parents.len()).map_err(|_| TreeError::TooManyNodes {
            count: parents.len(),
        })?;

        let mut builder = BitBuilder::new();
        for index in 0..parents.len() {
            let subtree_end =
                NodeIndex::try_from(index + 1).expect("node count checked before encoding");
            builder.push(true);

            if ends[index] == subtree_end {
                let mut current = index;
                loop {
                    builder.push(false);

                    match parents[current] {
                        Some(parent) if ends[parent as usize] == subtree_end => {
                            current = parent as usize;
                        }
                        _ => break,
                    }
                }
            }
        }

        let (words, bit_len) = builder.finish();
        debug_assert_eq!(bit_len, parents.len() * 2);

        let mut rank = Vec::with_capacity(words.len() + 1);
        let mut total = 0_u32;
        rank.push(0);
        for word in &words {
            total += word.count_ones();
            rank.push(total);
        }
        debug_assert_eq!(total, nodes);

        let ends_bytes = ends.len().saturating_mul(core::mem::size_of::<NodeIndex>());
        let word_bytes = words.len().saturating_mul(core::mem::size_of::<u64>());
        let rank_bytes = rank.len().saturating_mul(core::mem::size_of::<u32>());
        let retained_bytes = word_bytes.saturating_add(rank_bytes);
        let build_peak_bytes = ends_bytes
            .saturating_add(ancestry_peak_bytes)
            .max(ends_bytes.saturating_add(retained_bytes));
        let temporary_bytes = build_peak_bytes.saturating_sub(retained_bytes);
        let memory = TopologyMemory {
            nodes: parents.len(),
            topology_bits: parents.len().saturating_mul(2),
            word_bytes,
            rank_bytes,
            retained_bytes,
            temporary_bytes,
            build_peak_bytes,
        };
        Ok((
            Self {
                words,
                rank,
                nodes,
                temporary_bytes,
                build_peak_bytes,
            },
            memory,
        ))
    }

    /// Retained and construction memory for this topology only.
    #[must_use]
    pub fn memory(&self) -> TopologyMemory {
        let word_bytes = self.words.len().saturating_mul(core::mem::size_of::<u64>());
        let rank_bytes = self.rank.len().saturating_mul(core::mem::size_of::<u32>());
        TopologyMemory {
            nodes: self.nodes as usize,
            topology_bits: self.bit_len(),
            word_bytes,
            rank_bytes,
            retained_bytes: word_bytes.saturating_add(rank_bytes),
            temporary_bytes: self.temporary_bytes,
            build_peak_bytes: self.build_peak_bytes,
        }
    }

    /// Number of bits in the parenthesis sequence (`2 * len()`).
    #[must_use]
    pub fn bit_len(&self) -> usize {
        self.nodes as usize * 2
    }

    fn bit(&self, position: usize) -> bool {
        (self.words[position / 64] >> (position % 64)) & 1 == 1
    }

    /// Number of opening parentheses in `[0, position)`.
    fn rank1(&self, position: usize) -> u32 {
        let word = position / 64;
        let offset = position % 64;
        if offset == 0 {
            return self.rank[word];
        }
        self.rank[word] + (self.words[word] & ((1_u64 << offset) - 1)).count_ones()
    }

    /// Position of the `index`-th opening parenthesis (zero-based).
    fn select1(&self, index: usize) -> usize {
        let target = u32::try_from(index + 1).expect("node count is a u32");
        let mut low = 0;
        let mut high = self.rank.len() - 1;

        while high - low > 1 {
            let middle = usize::midpoint(low, high);
            if self.rank[middle] >= target {
                high = middle;
            } else {
                low = middle;
            }
        }

        let mut remaining = target - self.rank[low];
        let mut word = self.words[low];
        loop {
            let offset = word.trailing_zeros() as usize;
            remaining -= 1;
            if remaining == 0 {
                return low * 64 + offset;
            }
            word &= word - 1;
        }
    }

    fn open_position(&self, node: NodeIndex) -> usize {
        self.select1(node as usize)
    }

    /// Position of the closing parenthesis matching an opening one.
    fn close_position(&self, open: usize) -> usize {
        debug_assert!(self.bit(open), "expected an opening parenthesis");

        let mut depth = 0_i32;
        for (position, is_open) in
            (open..self.bit_len()).map(|position| (position, self.bit(position)))
        {
            if is_open {
                depth += 1;
            } else {
                depth -= 1;
                if depth == 0 {
                    return position;
                }
            }
        }

        unreachable!("validated forests are balanced");
    }

    /// Position of the opening parenthesis that encloses an opening one.
    fn enclosing_open(&self, open: usize) -> Option<usize> {
        let mut depth = 1_i32;
        let mut position = open;

        while position > 0 {
            position -= 1;
            if self.bit(position) {
                depth -= 1;
                if depth == 0 {
                    return Some(position);
                }
            } else {
                depth += 1;
            }
        }

        None
    }
}

impl Topology for BpTree {
    fn len(&self) -> usize {
        self.nodes as usize
    }

    fn parent(&self, node: NodeIndex) -> Option<NodeIndex> {
        let open = self.open_position(node);
        self.enclosing_open(open).map(|parent| self.rank1(parent))
    }

    fn subtree_range(&self, node: NodeIndex) -> Range<NodeIndex> {
        let open = self.open_position(node);
        let close = self.close_position(open);
        node..self.rank1(close + 1)
    }

    fn children(&self, node: NodeIndex) -> Vec<NodeIndex> {
        let open = self.open_position(node);
        let close = self.close_position(open);
        let mut children = Vec::new();
        let mut position = open + 1;

        while position < close {
            children.push(self.rank1(position));
            position = self.close_position(position) + 1;
        }

        children
    }
}

struct BitBuilder {
    words: Vec<u64>,
    len: usize,
}

impl BitBuilder {
    fn new() -> Self {
        Self {
            words: Vec::new(),
            len: 0,
        }
    }

    fn push(&mut self, one: bool) {
        let offset = self.len % 64;
        if offset == 0 {
            self.words.push(0);
        }
        if one {
            let last = self.words.len() - 1;
            self.words[last] |= 1_u64 << offset;
        }
        self.len += 1;
    }

    fn finish(self) -> (Vec<u64>, usize) {
        (self.words, self.len)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encoding_has_two_bits_per_node() {
        let tree = BpTree::from_parents(&[None, Some(0), Some(1), None]).expect("valid");
        assert_eq!(tree.bit_len(), 8);
        assert_eq!(tree.rank.last().copied(), Some(4));
    }

    #[test]
    fn empty_forest_has_no_bits() {
        let tree = BpTree::from_parents(&[]).expect("valid");
        assert_eq!(tree.len(), 0);
        assert_eq!(tree.bit_len(), 0);
    }

    #[test]
    fn rank_and_select_round_trip() {
        let tree = BpTree::from_parents(&[None, Some(0), Some(1), None, Some(3)]).expect("valid");
        let node_count =
            NodeIndex::try_from(tree.len()).expect("test forest fits the u32 index space");
        for node in 0..node_count {
            assert_eq!(tree.rank1(tree.select1(node as usize)), node);
        }
    }
}
