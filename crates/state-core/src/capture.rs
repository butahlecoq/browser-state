//! Transport-neutral capture records.
//!
//! An adapter produces these records; the builder turns them into an immutable
//! [`crate::state::CanonicalState`]. They are deliberately smaller than the CDP
//! payloads and contain no protocol types.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::coverage::{Consistency, Coverage, DataKind, ScopeId, Timestamp};
use crate::ids::{ConnectionEpoch, DocumentEpoch, FrameId, TargetId};
use crate::tree::NodeIndex;

/// The kind of a captured DOM node.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NodeType {
    /// A document root.
    Document,
    /// An element.
    Element,
    /// A text node.
    Text,
    /// A comment.
    Comment,
    /// Any other DOM node.
    Other,
}

/// A rectangle in CSS pixels, relative to the owning document.
#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
pub struct Rect {
    /// Left edge.
    pub x: f64,
    /// Top edge.
    pub y: f64,
    /// Width.
    pub width: f64,
    /// Height.
    pub height: f64,
}

impl Rect {
    /// Whether the rectangle has positive area.
    #[must_use]
    pub fn has_area(self) -> bool {
        self.width > 0.0 && self.height > 0.0
    }
}

/// One node in a captured document, in preorder.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct DomNodeCapture {
    /// Adapter-local backend node id.
    pub backend_node_id: u64,
    /// Parent index in this document, or `None` for a root.
    pub parent: Option<NodeIndex>,
    /// DOM node kind.
    pub node_type: NodeType,
    /// Tag or node name (`BUTTON`, `#text`, ...).
    pub node_name: String,
    /// Text value for text/comment nodes.
    pub node_value: Option<String>,
    /// Observed form property, distinct from markup. Missing or withheld is unknown.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub current_value: Option<String>,
    /// Backend node of a directly observed selected option on a single select.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub selected_option: Option<u64>,
    /// Attributes, including ARIA attributes.
    pub attributes: BTreeMap<String, String>,
    /// Matching AX node id when one was found.
    pub ax_node_id: Option<String>,
    /// Layout box, when captured.
    pub layout: Option<Rect>,
    /// Selected computed styles, when the capture profile requests them.
    pub computed_style: BTreeMap<String, String>,
    /// Adapter-observed click-handler evidence. `None` means not captured,
    /// not non-interactive; `true` does not guarantee actionability.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub click_listener: Option<bool>,
}

/// One captured document/frame.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct DocumentCapture {
    /// Owning target.
    pub target: TargetId,
    /// Frame route.
    pub frame: FrameId,
    /// Document generation.
    pub document_epoch: DocumentEpoch,
    /// Document URL.
    pub url: String,
    /// Browser-observed effective base for relative links.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base_url: Option<String>,
    /// Document title.
    pub title: String,
    /// Nodes in preorder.
    pub nodes: Vec<DomNodeCapture>,
}

/// One node in the accessibility forest.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct AxNodeCapture {
    /// Owning target, when the adapter can attribute it.
    #[serde(default)]
    pub target: Option<TargetId>,
    /// Owning frame, when the adapter can attribute it.
    #[serde(default)]
    pub frame: Option<FrameId>,
    /// CDP accessibility node id.
    pub ax_id: String,
    /// Parent AX id, when known.
    pub parent_id: Option<String>,
    /// Whether the accessibility tree ignores this node.
    pub ignored: bool,
    /// Computed role.
    pub role: Option<String>,
    /// Computed name.
    pub name: Option<String>,
    /// Computed description.
    pub description: Option<String>,
    /// Backing DOM node, when the AX node has one.
    pub backend_node_id: Option<u64>,
    /// Selected AX properties, rendered as strings.
    pub properties: BTreeMap<String, String>,
}

/// A capability or data gap that must remain visible to the agent.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct CaptureIssue {
    /// Affected scope, when the issue is scoped.
    pub scope: Option<ScopeId>,
    /// Stable issue kind.
    pub kind: CaptureIssueKind,
    /// Human-readable reason and recovery hint.
    pub reason: String,
}

/// Why a capture could not include some data.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CaptureIssueKind {
    /// A frame route is not supported by the adapter.
    UnsupportedFrame,
    /// A data kind is unsupported.
    UnsupportedData,
    /// A frame was detached during capture.
    FrameDetached,
    /// An AX parent was not part of the captured forest.
    AxParentMissing,
    /// An AX link points at a different DOM node.
    AxDomMismatch,
    /// The AX parent chain contains a cycle.
    AxCycle,
    /// The AX tree repeated a node id; the first occurrence was kept.
    DuplicateAxNode,
}

/// Evidence for the coverage a capture claims for one scope.
///
/// `requested` names the data kinds the caller asked for. `captured` carries
/// the adapter's per-kind claim. The builder audits both; it never upgrades a
/// claim and downgrades a complete claim that has no witness.
#[derive(Clone, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub struct ScopeEvidence {
    /// Data kinds the capture request asked for.
    #[serde(default)]
    pub requested: BTreeSet<DataKind>,
    /// Per-kind coverage the adapter actually achieved.
    #[serde(default)]
    pub captured: BTreeMap<DataKind, Coverage>,
}

impl ScopeEvidence {
    /// Evidence with the given request and captured kinds.
    #[must_use]
    pub fn new(
        requested: impl IntoIterator<Item = DataKind>,
        captured: impl IntoIterator<Item = (DataKind, Coverage)>,
    ) -> Self {
        Self {
            requested: requested.into_iter().collect(),
            captured: captured.into_iter().collect(),
        }
    }
}

/// Everything one adapter capture produced.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct PageCapture {
    /// Connection generation that produced this capture.
    pub connection_epoch: ConnectionEpoch,
    /// Start of the capture interval.
    pub captured_from: Timestamp,
    /// End of the capture interval.
    pub captured_to: Timestamp,
    /// Consistency promise for this capture.
    pub consistency: Consistency,
    /// Captured documents. Never merge nodes across entries.
    pub documents: Vec<DocumentCapture>,
    /// Accessibility nodes across the captured frames.
    pub ax_nodes: Vec<AxNodeCapture>,
    /// Declared coverage per scope.
    pub scopes: BTreeMap<ScopeId, Coverage>,
    /// Per-kind request and capture evidence. A missing entry means the
    /// capture carries only the legacy overall claim.
    #[serde(default)]
    pub evidence: BTreeMap<ScopeId, ScopeEvidence>,
    /// Explicit gaps.
    pub issues: Vec<CaptureIssue>,
}
