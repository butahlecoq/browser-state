//! Opaque identity and generation types.
//!
//! None of these values is a global, eternal identifier. A [`NodeRef`] is
//! valid only while continuity of the underlying runtime node is provable
//! within its target, frame, and document epoch.

use core::fmt;
use serde::{Deserialize, Serialize};

macro_rules! opaque_id {
    ($(#[$meta:meta])* $name:ident) => {
        $(#[$meta])*
        #[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
        pub struct $name(u64);

        impl $name {
            /// Wraps a raw engine-local value.
            #[must_use]
            pub const fn new(raw: u64) -> Self {
                Self(raw)
            }

            /// Returns the raw engine-local value.
            #[must_use]
            pub const fn get(self) -> u64 {
                self.0
            }
        }

        impl fmt::Debug for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(f, concat!(stringify!($name), "({})"), self.0)
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(f, "{}", self.0)
            }
        }
    };
}

opaque_id! {
    /// An immutable version of the engine's logical state.
    ///
    /// Every read pinned to this id observes the same version.
    StateId
}

opaque_id! {
    /// A version of the materialized representation delivered to an agent.
    ///
    /// It is the base for delta delivery, not a synonym for [`StateId`].
    ObservationId
}

opaque_id! {
    /// A generation of the browser connection.
    ///
    /// Routes and references from an older connection must be re-verified
    /// after a reconnect.
    ConnectionEpoch
}

opaque_id! {
    /// A generation of a document inside one frame.
    ///
    /// Same-document navigation does not create a new epoch; a new document,
    /// an ambiguous restore (including `BFCache`), or a reconnect may.
    DocumentEpoch
}

opaque_id! {
    /// A target (page, iframe target, worker-owned document) known to the adapter.
    TargetId
}

opaque_id! {
    /// An opaque frame route within a target.
    FrameId
}

opaque_id! {
    /// A semantic entity. It never proves DOM-node identity.
    EntityRef
}

opaque_id! {
    /// A version of the binding between an entity and the nodes backing it.
    BindingRevision
}

opaque_id! {
    /// An action offered to the agent.
    ActionRef
}

opaque_id! {
    /// A version of the action's *material* context: role, name, entity link,
    /// field/value, and observable preconditions.
    ActionRevision
}

/// A stable reference to a runtime DOM node.
///
/// The reference is meaningful only together with the target, frame, and
/// document epoch it was issued for. A numeric `backendNodeId` is not a
/// global identity and must not be compared across epochs.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct NodeRef {
    target: TargetId,
    frame: FrameId,
    document_epoch: DocumentEpoch,
    backend_node_id: u64,
}

impl NodeRef {
    /// Creates a node reference scoped to a target, frame, and document epoch.
    #[must_use]
    pub const fn new(
        target: TargetId,
        frame: FrameId,
        document_epoch: DocumentEpoch,
        backend_node_id: u64,
    ) -> Self {
        Self {
            target,
            frame,
            document_epoch,
            backend_node_id,
        }
    }

    /// The target that owns the node.
    #[must_use]
    pub const fn target(self) -> TargetId {
        self.target
    }

    /// The frame route that owns the node.
    #[must_use]
    pub const fn frame(self) -> FrameId {
        self.frame
    }

    /// The document generation that issued the node.
    #[must_use]
    pub const fn document_epoch(self) -> DocumentEpoch {
        self.document_epoch
    }

    /// The adapter-local backend node identifier.
    #[must_use]
    pub const fn backend_node_id(self) -> u64 {
        self.backend_node_id
    }
}

impl fmt::Display for NodeRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "node({}:{}:{}/{})",
            self.target.0, self.frame.0, self.document_epoch.0, self.backend_node_id
        )
    }
}

impl fmt::Debug for NodeRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("NodeRef")
            .field("target", &self.target)
            .field("frame", &self.frame)
            .field("document_epoch", &self.document_epoch)
            .field("backend_node_id", &self.backend_node_id)
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_are_ordered_by_raw_value() {
        assert!(StateId::new(1) < StateId::new(2));
        assert_eq!(ObservationId::new(7).to_string(), "7");
    }

    #[test]
    fn node_ref_carries_its_scope() {
        let node = NodeRef::new(TargetId::new(1), FrameId::new(2), DocumentEpoch::new(3), 42);
        assert_eq!(node.target(), TargetId::new(1));
        assert_eq!(node.frame(), FrameId::new(2));
        assert_eq!(node.document_epoch(), DocumentEpoch::new(3));
        assert_eq!(node.backend_node_id(), 42);
        assert_eq!(
            node,
            NodeRef::new(TargetId::new(1), FrameId::new(2), DocumentEpoch::new(3), 42)
        );
        assert_ne!(
            node,
            NodeRef::new(TargetId::new(1), FrameId::new(2), DocumentEpoch::new(4), 42)
        );
    }
}
