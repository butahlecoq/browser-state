//! Conservative identity continuity.
//!
//! A `node_ref` survives only while runtime-node continuity is provable. A
//! recreated lookalike control, a new document, or a detached node must not
//! inherit the old action.

use crate::ids::{ActionRef, BindingRevision, EntityRef, NodeRef, StateId};

/// How a new observation relates to a previously referenced node.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Continuity {
    /// The same target, frame, document epoch, and backend node.
    SameNode,
    /// The old node is gone and a different backend node occupies the role.
    Recreated,
    /// Target, frame, or document generation changed.
    CrossDocument,
    /// The node is no longer present in the captured scope.
    Detached,
}

/// Classifies a previous reference against the current one.
#[must_use]
pub fn classify(previous: NodeRef, current: Option<NodeRef>) -> Continuity {
    let Some(current) = current else {
        return Continuity::Detached;
    };

    if previous.target() != current.target()
        || previous.frame() != current.frame()
        || previous.document_epoch() != current.document_epoch()
    {
        return Continuity::CrossDocument;
    }

    if previous == current {
        Continuity::SameNode
    } else {
        Continuity::Recreated
    }
}

/// An action bound to the material context the agent saw.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct BoundAction {
    /// Action offered to the agent.
    pub action: ActionRef,
    /// Runtime node the action was bound to.
    pub node: NodeRef,
    /// Semantic entity, when the action belongs to one.
    pub entity: Option<EntityRef>,
    /// Version of the entity/node binding.
    pub binding_revision: BindingRevision,
    /// State the descriptor was issued from.
    pub observed_state: StateId,
}

impl BoundAction {
    /// Classifies continuity against a current observation.
    #[must_use]
    pub fn classify(&self, current: Option<NodeRef>) -> Continuity {
        classify(self.node, current)
    }

    /// Whether the old action may still be dispatched.
    ///
    /// Only exact node continuity is accepted. A virtual row can keep its DOM
    /// node while changing entity; that case is rejected by raising the
    /// binding revision in the projection, not inferred here.
    #[must_use]
    pub fn is_actionable(&self, current: Option<NodeRef>) -> bool {
        self.classify(current) == Continuity::SameNode
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ids::{ActionRef, BindingRevision, DocumentEpoch, FrameId, StateId, TargetId};

    fn node(backend_node_id: u64, document_epoch: u64) -> NodeRef {
        NodeRef::new(
            TargetId::new(1),
            FrameId::new(2),
            DocumentEpoch::new(document_epoch),
            backend_node_id,
        )
    }

    fn bound(node: NodeRef) -> BoundAction {
        BoundAction {
            action: ActionRef::new(1),
            node,
            entity: Some(EntityRef::new(1)),
            binding_revision: BindingRevision::new(1),
            observed_state: StateId::new(1),
        }
    }

    #[test]
    fn container_rebuild_preserves_exact_node_continuity() {
        let reference = node(30, 1);
        assert_eq!(classify(reference, Some(reference)), Continuity::SameNode);
        assert!(bound(reference).is_actionable(Some(reference)));
    }

    #[test]
    fn a_recreated_identical_button_does_not_inherit_the_action() {
        let reference = node(30, 1);
        let recreated = node(31, 1);
        assert_eq!(classify(reference, Some(recreated)), Continuity::Recreated);
        assert!(!bound(reference).is_actionable(Some(recreated)));
    }

    #[test]
    fn cross_document_identity_is_never_reused() {
        let reference = node(30, 1);
        let new_document = node(30, 2);
        assert_eq!(
            classify(reference, Some(new_document)),
            Continuity::CrossDocument
        );
        assert!(!bound(reference).is_actionable(Some(new_document)));
    }

    #[test]
    fn detached_nodes_are_not_actionable() {
        let reference = node(30, 1);
        assert_eq!(classify(reference, None), Continuity::Detached);
        assert!(!bound(reference).is_actionable(None));
    }
}
