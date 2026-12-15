//! Immutable canonical state.
//!
//! A [`CanonicalState`] is one version of the engine's known facts. It is not
//! the same thing as an observation delivered to an agent.

use std::collections::BTreeMap;
use std::sync::Arc;

use crate::capture::{CaptureIssue, NodeType, Rect};
use crate::coverage::{ScopeId, ScopeStatus};
use crate::ids::{ConnectionEpoch, DocumentEpoch, FrameId, NodeRef, StateId, TargetId};
use crate::tree::{FlatTree, NodeIndex};

/// One captured DOM node with its runtime reference.
#[derive(Clone, PartialEq, Debug)]
pub struct DomNode {
    /// Stable reference scoped to target, frame, and document epoch.
    pub node_ref: NodeRef,
    /// DOM node kind.
    pub node_type: NodeType,
    /// Tag or node name.
    pub node_name: String,
    /// Text for text/comment nodes.
    pub node_value: Option<String>,
    /// Observed form property. An empty string is a known value.
    pub current_value: Option<String>,
    /// Document-local backend identity of the observed single selection.
    pub selected_option: Option<u64>,
    /// Attributes.
    pub attributes: BTreeMap<String, String>,
    /// Matching AX node id.
    pub ax_node_id: Option<String>,
    /// Layout box.
    pub layout: Option<Rect>,
    /// Selected computed styles.
    pub computed_style: BTreeMap<String, String>,
    /// Adapter-observed click-handler evidence, or unknown when not captured.
    pub click_listener: Option<bool>,
}

impl DomNode {
    /// Markup supplies defaults, not the current contents of editable controls.
    pub(crate) fn has_live_value(&self) -> bool {
        self.node_name.eq_ignore_ascii_case("textarea")
            || self.node_name.eq_ignore_ascii_case("select")
            || (self.node_name.eq_ignore_ascii_case("input")
                && !self.attributes.get("type").is_some_and(|kind| {
                    ["button", "submit", "reset", "checkbox", "radio", "image"]
                        .iter()
                        .any(|ty| kind.eq_ignore_ascii_case(ty))
                }))
    }

    /// Value suitable for material validation, if known.
    #[must_use]
    pub fn control_value(&self) -> Option<&str> {
        if self.has_live_value() {
            self.current_value.as_deref()
        } else {
            self.attributes.get("value").map(String::as_str)
        }
    }
}

/// One document/frame in the canonical forest.
#[derive(Clone, PartialEq, Debug)]
pub struct DocumentState {
    target: TargetId,
    frame: FrameId,
    document_epoch: DocumentEpoch,
    url: String,
    base_url: Option<String>,
    title: String,
    nodes: Vec<DomNode>,
    parents: Vec<Option<NodeIndex>>,
    index_by_ref: BTreeMap<NodeRef, NodeIndex>,
    id_index: BTreeMap<String, NodeIndex>,
    label_for: BTreeMap<String, NodeIndex>,
}

impl DocumentState {
    pub(crate) fn new(
        capture: &crate::capture::DocumentCapture,
        nodes: Vec<DomNode>,
        parents: Vec<Option<NodeIndex>>,
    ) -> Self {
        let index_by_ref = nodes
            .iter()
            .enumerate()
            .map(|(index, node)| {
                (
                    node.node_ref,
                    NodeIndex::try_from(index).expect("document node index fits u32"),
                )
            })
            .collect();
        let mut id_index = BTreeMap::new();
        let mut label_for = BTreeMap::new();
        for (index, node) in nodes.iter().enumerate() {
            let index = NodeIndex::try_from(index).expect("document node index fits u32");
            if let Some(id) = node.attributes.get("id")
                && !id.is_empty()
            {
                id_index.entry(id.clone()).or_insert(index);
            }
            if node.node_name.eq_ignore_ascii_case("LABEL")
                && let Some(target) = node.attributes.get("for")
                && !target.is_empty()
            {
                label_for.entry(target.clone()).or_insert(index);
            }
        }
        Self {
            target: capture.target,
            frame: capture.frame,
            document_epoch: capture.document_epoch,
            url: capture.url.clone(),
            base_url: capture.base_url.clone(),
            title: capture.title.clone(),
            nodes,
            parents,
            index_by_ref,
            id_index,
            label_for,
        }
    }

    /// Owning target.
    #[must_use]
    pub fn target(&self) -> TargetId {
        self.target
    }

    /// Frame route.
    #[must_use]
    pub fn frame(&self) -> FrameId {
        self.frame
    }

    /// Document generation.
    #[must_use]
    pub fn document_epoch(&self) -> DocumentEpoch {
        self.document_epoch
    }

    /// Document URL.
    #[must_use]
    pub fn url(&self) -> &str {
        &self.url
    }

    /// Browser-observed base URL, if available.
    #[must_use]
    pub fn base_url(&self) -> Option<&str> {
        self.base_url.as_deref()
    }

    /// Document title.
    #[must_use]
    pub fn title(&self) -> &str {
        &self.title
    }

    /// Nodes in preorder.
    #[must_use]
    pub fn nodes(&self) -> &[DomNode] {
        &self.nodes
    }

    /// Preorder parent array.
    #[must_use]
    pub fn parents(&self) -> &[Option<NodeIndex>] {
        &self.parents
    }

    /// The validated Flat topology for this document.
    ///
    /// The builder validates the parent array, so this cannot fail for a state
    /// produced by [`crate::builder::StateBuilder`].
    #[must_use]
    pub fn topology(&self) -> FlatTree {
        FlatTree::from_parents(&self.parents).expect("builder validated the document topology")
    }

    /// A node by preorder index.
    #[must_use]
    pub fn node(&self, index: NodeIndex) -> Option<&DomNode> {
        self.nodes.get(index as usize)
    }

    /// Preorder index of a node reference.
    #[must_use]
    pub fn index_of(&self, node_ref: NodeRef) -> Option<NodeIndex> {
        self.index_by_ref.get(&node_ref).copied()
    }

    /// Preorder index of the first node with this DOM id.
    #[must_use]
    pub fn index_of_id(&self, id: &str) -> Option<NodeIndex> {
        self.id_index.get(id).copied()
    }

    /// Preorder index of the first label whose `for` names this id.
    #[must_use]
    pub fn label_for(&self, id: &str) -> Option<NodeIndex> {
        self.label_for.get(id).copied()
    }
}

/// Index into [`AxForest::nodes`].
pub type AxIndex = u32;

/// One node in the accessibility forest.
#[derive(Clone, PartialEq, Debug)]
pub struct AxNode {
    /// Owning target.
    pub target: Option<TargetId>,
    /// Owning frame.
    pub frame: Option<FrameId>,
    /// CDP accessibility node id.
    pub ax_id: String,
    /// Parent AX index, or `None` for a root or when the parent was not captured.
    pub parent: Option<AxIndex>,
    /// Child AX indices.
    pub children: Vec<AxIndex>,
    /// Whether the accessibility tree ignores this node.
    pub ignored: bool,
    /// Computed role.
    pub role: Option<String>,
    /// Computed name.
    pub name: Option<String>,
    /// Computed description.
    pub description: Option<String>,
    /// Backing DOM node, when present.
    pub backend_node_id: Option<u64>,
    /// Selected AX properties.
    pub properties: BTreeMap<String, String>,
}

/// An explicit AX construction issue.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct AxIssue {
    /// Node whose parent was missing.
    pub ax_id: String,
    /// Missing parent id.
    pub parent_id: String,
}

/// The accessibility forest, kept separate from the DOM forest.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct AxForest {
    nodes: Vec<AxNode>,
    by_id: BTreeMap<String, AxIndex>,
    by_id_in: BTreeMap<(TargetId, FrameId, String), AxIndex>,
    issues: Vec<AxIssue>,
}

impl AxForest {
    pub(crate) fn new(
        nodes: Vec<AxNode>,
        by_id: BTreeMap<String, AxIndex>,
        issues: Vec<AxIssue>,
    ) -> Self {
        let mut by_id_in = BTreeMap::new();
        for (index, node) in nodes.iter().enumerate() {
            if let (Some(target), Some(frame)) = (node.target, node.frame) {
                let index = AxIndex::try_from(index).expect("AX node index fits u32");
                by_id_in
                    .entry((target, frame, node.ax_id.clone()))
                    .or_insert(index);
            }
        }
        Self {
            nodes,
            by_id,
            by_id_in,
            issues,
        }
    }

    /// AX nodes.
    #[must_use]
    pub fn nodes(&self) -> &[AxNode] {
        &self.nodes
    }

    /// An AX node by CDP id. When frames reuse an id, the first captured one
    /// is returned; use [`Self::by_id_in`] when the frame is known.
    #[must_use]
    pub fn by_id(&self, ax_id: &str) -> Option<&AxNode> {
        self.by_id
            .get(ax_id)
            .map(|index| &self.nodes[*index as usize])
    }

    /// An AX node by target, frame, and CDP id.
    #[must_use]
    pub fn by_id_in(&self, target: TargetId, frame: FrameId, ax_id: &str) -> Option<&AxNode> {
        self.by_id_in
            .get(&(target, frame, ax_id.to_owned()))
            .map(|index| &self.nodes[*index as usize])
    }

    /// Explicit gaps, such as a parent outside the captured forest.
    #[must_use]
    pub fn issues(&self) -> &[AxIssue] {
        &self.issues
    }
}

/// One immutable version of the engine's known facts.
#[derive(Clone, PartialEq, Debug)]
pub struct CanonicalState {
    id: StateId,
    connection_epoch: ConnectionEpoch,
    // The outcome and observation refer to the same immutable capture.
    documents: Arc<[DocumentState]>,
    ax: Arc<AxForest>,
    scopes: BTreeMap<ScopeId, ScopeStatus>,
    issues: Vec<CaptureIssue>,
}

impl CanonicalState {
    pub(crate) fn new(
        id: StateId,
        connection_epoch: ConnectionEpoch,
        documents: Vec<DocumentState>,
        ax: AxForest,
        scopes: BTreeMap<ScopeId, ScopeStatus>,
        issues: Vec<CaptureIssue>,
    ) -> Self {
        Self {
            id,
            connection_epoch,
            documents: documents.into(),
            ax: Arc::new(ax),
            scopes,
            issues,
        }
    }

    /// Immutable state version.
    #[must_use]
    pub fn id(&self) -> StateId {
        self.id
    }

    /// Connection generation that produced the state.
    #[must_use]
    pub fn connection_epoch(&self) -> ConnectionEpoch {
        self.connection_epoch
    }

    /// Captured documents, one entry per frame route.
    #[must_use]
    pub fn documents(&self) -> &[DocumentState] {
        &self.documents
    }

    /// The accessibility forest.
    #[must_use]
    pub fn ax(&self) -> &AxForest {
        &self.ax
    }

    /// Per-scope coverage and freshness.
    #[must_use]
    pub fn scopes(&self) -> &BTreeMap<ScopeId, ScopeStatus> {
        &self.scopes
    }

    /// Explicit capture gaps.
    #[must_use]
    pub fn issues(&self) -> &[CaptureIssue] {
        &self.issues
    }

    /// A document by target and frame.
    #[must_use]
    pub fn document(&self, target: TargetId, frame: FrameId) -> Option<&DocumentState> {
        self.documents
            .iter()
            .find(|document| document.target == target && document.frame == frame)
    }

    /// A node by reference. References never cross document epochs.
    #[must_use]
    pub fn node(&self, node_ref: NodeRef) -> Option<&DomNode> {
        self.documents
            .iter()
            .find(|document| {
                document.target == node_ref.target()
                    && document.frame == node_ref.frame()
                    && document.document_epoch == node_ref.document_epoch()
            })
            .and_then(|document| document.node(document.index_of(node_ref)?))
    }
}
