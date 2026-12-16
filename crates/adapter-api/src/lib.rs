//! Transport-neutral boundary between the state core and a browser adapter.
//!
//! The core never imports WebSocket, `chrome.debugger`, MCP, or CLI types.
//! An adapter declares what it can do, returns capture records, and performs
//! low-level input only after the executor has validated the target.

use std::collections::BTreeMap;
use std::fmt;

use state_core::capture::PageCapture;
use state_core::coverage::{ScopeId, Timestamp};
use state_core::ids::{DocumentEpoch, FrameId, NodeRef, TargetId};
use thiserror::Error;

pub mod mock;

/// A capability the state engine can ask an adapter for.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub enum Capability {
    /// Enumerate page targets.
    Targets,
    /// Enumerate frames and routes.
    Frames,
    /// Capture raw `DOMSnapshot` tables.
    DomSnapshot,
    /// Capture the accessibility forest.
    Accessibility,
    /// Capture layout geometry.
    Layout,
    /// Deliver DOM invalidation events.
    DomEvents,
    /// Deliver accessibility invalidation events.
    AccessibilityEvents,
    /// Validate that a node still exists in its route.
    NodeValidation,
    /// Hit-test a point against the current page.
    HitTest,
    /// Dispatch pointer input.
    PointerInput,
    /// Capture viewport pixels as PNG.
    Screenshot,
    /// Bind a local file to a file input.
    Upload,
    /// Dispatch keyboard/text input.
    KeyboardInput,
    /// Navigate a target.
    Navigation,
    /// Wait for a bounded, observable condition.
    Waits,
    /// Route out-of-process iframe documents.
    OopifRouting,
    /// Evaluate explicit JavaScript in an isolated or main world.
    JavaScript,
}

impl fmt::Display for Capability {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Targets => "targets",
            Self::Frames => "frames",
            Self::DomSnapshot => "dom_snapshot",
            Self::Accessibility => "accessibility",
            Self::Layout => "layout",
            Self::DomEvents => "dom_events",
            Self::AccessibilityEvents => "accessibility_events",
            Self::NodeValidation => "node_validation",
            Self::HitTest => "hit_test",
            Self::PointerInput => "pointer_input",
            Self::Screenshot => "screenshot",
            Self::Upload => "upload",
            Self::KeyboardInput => "keyboard_input",
            Self::Navigation => "navigation",
            Self::Waits => "waits",
            Self::OopifRouting => "oopif_routing",
            Self::JavaScript => "javascript",
        })
    }
}

/// How completely an adapter supports a capability.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Support {
    /// Fully supported.
    Supported,
    /// Supported with a documented gap.
    Partial(String),
    /// Not supported; the reason must be visible.
    Unsupported(String),
}

impl Support {
    /// Whether the capability is fully supported.
    #[must_use]
    pub fn is_supported(&self) -> bool {
        matches!(self, Self::Supported)
    }

    /// The reason for a partial or missing capability.
    #[must_use]
    pub fn reason(&self) -> Option<&str> {
        match self {
            Self::Supported => None,
            Self::Partial(reason) | Self::Unsupported(reason) => Some(reason),
        }
    }
}

/// An explicit capability report for one adapter revision.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Capabilities {
    entries: BTreeMap<Capability, Support>,
}

impl Capabilities {
    /// Creates an empty report.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Records a capability.
    pub fn insert(&mut self, capability: Capability, support: Support) {
        self.entries.insert(capability, support);
    }

    /// Records a fully supported capability.
    pub fn support(&mut self, capability: Capability) {
        self.insert(capability, Support::Supported);
    }

    /// The support level, if reported.
    #[must_use]
    pub fn get(&self, capability: Capability) -> Option<&Support> {
        self.entries.get(&capability)
    }

    /// Fails unless the capability is fully supported.
    pub fn require(&self, capability: Capability) -> Result<(), AdapterError> {
        match self.entries.get(&capability) {
            Some(Support::Supported) => Ok(()),
            Some(Support::Partial(reason) | Support::Unsupported(reason)) => {
                Err(AdapterError::UnsupportedCapability {
                    capability,
                    reason: reason.clone(),
                })
            }
            None => Err(AdapterError::UnsupportedCapability {
                capability,
                reason: "adapter did not report this capability".to_owned(),
            }),
        }
    }
}

/// A page target known to the adapter.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct TargetInfo {
    /// Opaque target id.
    pub target: TargetId,
    /// Target kind.
    pub kind: TargetKind,
    /// Current URL.
    pub url: String,
    /// Current title.
    pub title: String,
}

/// The kind of a target.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum TargetKind {
    /// A normal page.
    Page,
    /// An out-of-process iframe target.
    Iframe,
    /// A worker or other non-page target.
    Other,
}

/// A frame route inside a target.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct FrameInfo {
    /// Owning target.
    pub target: TargetId,
    /// Frame route.
    pub frame: FrameId,
    /// Parent frame route, when nested.
    pub parent: Option<FrameId>,
    /// Frame URL.
    pub url: String,
    /// Document generation.
    pub document_epoch: DocumentEpoch,
    /// Whether the adapter can capture this frame.
    pub support: Support,
}

/// What a capture should include.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct CaptureRequest {
    /// Include the accessibility forest.
    pub include_accessibility: bool,
    /// Include layout geometry.
    pub include_layout: bool,
    /// Computed styles to store per element.
    pub computed_styles: Vec<String>,
    /// Scopes the caller wants; the adapter may return fewer with an issue.
    pub scopes: Vec<ScopeId>,
    /// Page targets to capture. `None` captures every page target.
    pub targets: Option<Vec<TargetId>>,
    /// Optional AX depth cap.
    pub max_ax_depth: Option<u32>,
}

impl CaptureRequest {
    /// The fixed initial profile: DOM + AX + minimal geometry.
    #[must_use]
    pub fn initial() -> Self {
        Self {
            include_accessibility: true,
            include_layout: true,
            computed_styles: Vec::new(),
            scopes: vec![ScopeId::from("page")],
            targets: None,
            max_ax_depth: None,
        }
    }
}

impl Default for CaptureRequest {
    fn default() -> Self {
        Self::initial()
    }
}

/// A known adapter signal that can invalidate a scope.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct AdapterEvent {
    /// When the adapter observed the signal.
    pub at: Timestamp,
    /// Owning target.
    pub target: TargetId,
    /// Frame route, when scoped.
    pub frame: Option<FrameId>,
    /// Document epoch the event belongs to, when the adapter knows it.
    pub document_epoch: Option<DocumentEpoch>,
    /// Signal kind.
    pub kind: AdapterEventKind,
}

/// The signals Stage 1 uses for invalidation and resync.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum AdapterEventKind {
    /// The document was replaced.
    DocumentUpdated,
    /// A known node's attributes or subtree changed.
    NodesUpdated,
    /// A child document was attached.
    ChildDocumentAttached,
    /// A frame or target was detached.
    Detached,
    /// The adapter lost events; a resync is required.
    QueueOverflow,
    /// The connection was lost.
    Disconnected,
}

/// Current material facts read during validation.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct ValidatedMaterial {
    /// Raw href attribute of a live anchor (empty is distinct from absent).
    pub href: Option<String>,
    /// Effective document base at the same sample.
    pub base_url: Option<String>,
    /// Current accessible role.
    pub role: Option<String>,
    /// Current accessible name.
    pub name: Option<String>,
    /// Current field name.
    pub field: Option<String>,
    /// Current field value.
    pub value: Option<String>,
    /// Current disabled state.
    pub disabled: Option<bool>,
}

/// The result of re-checking one node before input.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct TargetValidation {
    /// The node still exists in its route.
    pub exists: bool,
    /// The route and document epoch still match.
    pub route_matches: bool,
    /// The node is attached.
    pub attached: bool,
    /// The topmost node at the tested point, when hit-testing was requested.
    pub hit: Option<NodeRef>,
    /// Current material context read from the browser, not the pinned state.
    pub material: ValidatedMaterial,
    /// When the check ran.
    pub checked_at: Timestamp,
}

/// Live click geometry, kept distinct from unsupported observation.
#[derive(Clone, PartialEq, Debug)]
pub enum LiveClickPoint {
    /// The document is hidden. Scrolling cannot establish visibility.
    HiddenDocument,
    /// The adapter cannot sample live geometry; captured fallback is permitted.
    Unsupported,
    /// A finite, viewport-clipped point in document CSS coordinates.
    Ready {
        /// Document X.
        x: f64,
        /// Document Y.
        y: f64,
    },
    /// Geometry was sampled but no usable point is currently known.
    NotReady {
        /// Observable reason; never authorizes captured-coordinate fallback.
        reason: String,
    },
}

/// A low-level input to dispatch.
#[derive(Clone, PartialEq, Debug)]
pub enum Input {
    /// Drag between two validated document points.
    Drag {
        /// Start in CSS pixels.
        from: (f64, f64),
        /// End in CSS pixels.
        to: (f64, f64),
    },
    /// Host-authorized local file.
    Upload(String),
    /// Pointer click at document coordinates.
    Click {
        /// X in CSS pixels.
        x: f64,
        /// Y in CSS pixels.
        y: f64,
        /// Mouse button.
        button: MouseButton,
        /// Click count.
        count: u8,
    },
    /// Pointer move at document coordinates.
    Move {
        /// X in CSS pixels.
        x: f64,
        /// Y in CSS pixels.
        y: f64,
    },
    /// Insert text at the current selection.
    Text(String),
    /// Replace the target's current value with this text.
    Fill(String),
    /// Choose the option whose value is this string in a `<select>`.
    Select {
        /// Canonical option value.
        value: String,
        /// Original label or value, rechecked before mutation.
        requested: String,
    },
    /// Press a key.
    Key {
        /// Key value.
        key: String,
        /// Physical code.
        code: String,
        /// CDP modifier bitmask.
        modifiers: u32,
    },
    /// Scroll the current target.
    Scroll {
        /// Horizontal delta.
        delta_x: f64,
        /// Vertical delta.
        delta_y: f64,
    },
}

/// Mouse buttons used by the adapter.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum MouseButton {
    /// Left button.
    Left,
    /// Middle button.
    Middle,
    /// Right button.
    Right,
}

/// An already-validated input request.
#[derive(Clone, PartialEq, Debug)]
pub struct DispatchRequest {
    /// Node the executor validated.
    pub node_ref: NodeRef,
    /// Input to send.
    pub input: Input,
    /// Idempotency key for the adapter journal.
    pub request_id: String,
}

/// Acknowledgement of a dispatch attempt.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct DispatchReceipt {
    /// The protocol accepted the input. This does not prove the user goal.
    pub acknowledged: bool,
    /// When the adapter sent it.
    pub sent_at: Timestamp,
}

/// A bounded wait condition.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum WaitPredicate {
    /// Wait until the target's main document finished loading.
    NavigationComplete {
        /// Target route.
        target: TargetId,
    },
    /// Wait until a page expression satisfies an optional expected value.
    Expression {
        /// Target route.
        target: TargetId,
        /// JavaScript expression.
        expression: String,
        /// Expected string form, or truthiness when `None`.
        expected: Option<String>,
    },
    /// Wait for an expression with an explicit bound in milliseconds.
    BoundedExpression {
        /// Target route.
        target: TargetId,
        /// JavaScript expression.
        expression: String,
        /// Expected string form, or truthiness when `None`.
        expected: Option<String>,
        /// Maximum wait in milliseconds.
        timeout_ms: u64,
    },
    /// Wait for the target's network request count to stay at zero.
    NetworkIdle {
        /// Target route.
        target: TargetId,
        /// Required quiet time in milliseconds.
        quiet_ms: u64,
        /// Maximum wait in milliseconds.
        timeout_ms: u64,
    },
}

/// The world an explicit JavaScript evaluation runs in.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum EvalWorld {
    /// Shared page globals.
    Main,
    /// A fresh JavaScript realm with the same DOM.
    Isolated,
}

/// The result of one explicit JavaScript evaluation.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct EvalOutcome {
    /// Serialized result, when the expression returned a value.
    pub value: Option<String>,
    /// Exception text, when the expression threw.
    pub exception: Option<String>,
    /// Whether the evaluation exceeded its deadline.
    pub timed_out: bool,
    /// World the expression ran in.
    pub world: EvalWorld,
}

/// The outcome of a bounded wait.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct WaitOutcome {
    /// Whether the predicate was observed.
    pub satisfied: bool,
    /// Whether the deadline expired.
    pub timed_out: bool,
    /// Last observed value, when available.
    pub last_value: Option<String>,
}

/// The boundary every browser adapter implements.
pub trait BrowserAdapter {
    /// The adapter's explicit capability report.
    fn capabilities(&self) -> &Capabilities;

    /// Enumerates page targets.
    fn targets(&mut self) -> Result<Vec<TargetInfo>, AdapterError>;

    /// Activate a page for an explicit tab switch. Merely attaching a
    /// debugger session does not resume a background page's rendering.
    fn activate_target(&mut self, _target: TargetId) -> Result<(), AdapterError> {
        Err(AdapterError::UnsupportedCapability {
            capability: Capability::Targets,
            reason: "adapter cannot activate a target".to_owned(),
        })
    }

    /// Enumerates frames of a target.
    fn frames(&mut self, target: TargetId) -> Result<Vec<FrameInfo>, AdapterError>;

    /// Stable backend key for a target, when the adapter has one.
    ///
    /// The engine's `TargetId` is adapter-local; two sessions of one engine
    /// need the backend key to agree on tab identity.
    fn target_key(&self, target: TargetId) -> Option<String> {
        let _ = target;
        None
    }

    /// Closes a page target owned by this client.
    ///
    /// The default refuses: an adapter that cannot enumerate targets cannot
    /// prove the tab is safe to close.
    fn close_target(&mut self, target: TargetId) -> Result<(), AdapterError> {
        let _ = target;
        Err(AdapterError::UnsupportedCapability {
            capability: Capability::Targets,
            reason: "adapter cannot close a target".to_owned(),
        })
    }

    /// Whether this adapter launched the browser and may reuse its first tab.
    ///
    /// An attached browser may already have tabs owned by browse or a human;
    /// the session must open its own instead.
    fn owns_browser(&self) -> bool {
        false
    }

    /// Opens a new page target owned by this client.
    ///
    /// The default reuses the first page target for adapters that cannot open
    /// one. A shared browser needs the override: attaching to the first page of
    /// a browser owned by another MCP client would steal its tab.
    fn open_target(&mut self, url: &str) -> Result<TargetId, AdapterError> {
        let _ = url;
        self.targets()?
            .into_iter()
            .find(|target| target.kind == TargetKind::Page)
            .map(|target| target.target)
            .ok_or_else(|| AdapterError::UnsupportedCapability {
                capability: Capability::Targets,
                reason: "adapter has no page target and cannot open one".to_owned(),
            })
    }

    /// Captures DOM/AX/layout records for the requested scopes.
    fn capture(&mut self, request: &CaptureRequest) -> Result<PageCapture, AdapterError>;

    /// Drains buffered invalidation signals.
    fn drain_events(&mut self) -> Vec<AdapterEvent>;

    /// Re-checks a node and, when asked, hit-tests a point.
    fn validate(
        &mut self,
        node_ref: NodeRef,
        hit_point: Option<(f64, f64)>,
    ) -> Result<TargetValidation, AdapterError>;

    /// Recheck a declared controller, list and option together. Missing
    /// support must not downgrade a scoped action to an ordinary click.
    fn validate_option_scope(
        &mut self,
        _scope: &state_core::option_scope::OptionScope,
        _option: NodeRef,
    ) -> Result<bool, AdapterError> {
        Ok(false)
    }

    /// Recheck both objects and listener evidence before child-directed input.
    fn validate_child(
        &mut self,
        _address: &state_core::projection::ChildAddress,
    ) -> Result<bool, AdapterError> {
        Ok(false)
    }

    /// Scrolls one node into view as explicit preparation. Page scroll handlers
    /// may change the document, so callers must validate again afterwards.
    fn scroll_into_view(&mut self, node_ref: NodeRef) -> Result<(), AdapterError>;

    /// Scroll before a pointer sample. Asynchronous renderers must also give
    /// pending scroll handlers a rendering opportunity before returning.
    fn prepare_pointer(&mut self, node_ref: NodeRef) -> Result<(), AdapterError> {
        self.scroll_into_view(node_ref)
    }

    /// Whether editing text requires the same hit checks as pointer input.
    fn requires_edit_hit(&self) -> bool {
        false
    }

    /// Observe one late-bound option without mutating the select or rebinding it.
    fn wait_option(
        &mut self,
        _node: NodeRef,
        _requested: &str,
    ) -> Result<Option<String>, AdapterError> {
        Ok(None)
    }

    /// Samples a click target's live page point without scrolling or input.
    ///
    /// The point is read from the current layout, not from the capture. A
    /// `Unsupported` permits captured fallback; `NotReady` never does.
    fn live_click_point(&mut self, node_ref: NodeRef) -> Result<LiveClickPoint, AdapterError> {
        let _ = node_ref;
        Ok(LiveClickPoint::Unsupported)
    }

    /// Clicks must avoid activating independent controls inside the target.
    fn pointer_point(
        &mut self,
        node: NodeRef,
        _click: bool,
    ) -> Result<LiveClickPoint, AdapterError> {
        self.live_click_point(node)
    }

    /// Best-effort rendering opportunity before observing an acknowledged click.
    /// Does not certify readiness or send input.
    fn wait_control_motion(&mut self, _target: TargetId) {}

    /// Sends low-level input. The caller must have validated the target.
    fn dispatch(&mut self, request: &DispatchRequest) -> Result<DispatchReceipt, AdapterError>;

    /// A viewport PNG encoded as base64, on the selected page only.
    fn screenshot(&mut self, _target: TargetId) -> Result<String, AdapterError> {
        Err(AdapterError::UnsupportedCapability {
            capability: Capability::Screenshot,
            reason: "viewport capture unavailable".into(),
        })
    }

    /// Navigates a target.
    fn navigate(&mut self, target: TargetId, url: &str) -> Result<(), AdapterError>;

    /// Waits for a bounded, observable condition.
    fn wait(&mut self, predicate: &WaitPredicate) -> Result<WaitOutcome, AdapterError>;

    /// Poll the pinned document's rendered body text. `None` means the
    /// document or its rendering cannot be witnessed, never absence.
    fn wait_document_text(
        &mut self,
        _root: NodeRef,
        _text: &str,
        _disappears: bool,
        _timeout_ms: u64,
    ) -> Result<Option<WaitOutcome>, AdapterError> {
        Ok(None)
    }

    /// Evaluates explicit JavaScript in a chosen world.
    ///
    /// The default implementation reports unsupported. A timed-out evaluation
    /// may have had side effects; callers must not retry it blindly.
    fn evaluate(
        &mut self,
        _target: TargetId,
        _expression: &str,
        _world: EvalWorld,
        _timeout_ms: u64,
    ) -> Result<EvalOutcome, AdapterError> {
        Err(AdapterError::UnsupportedCapability {
            capability: Capability::JavaScript,
            reason: "the adapter does not expose explicit JavaScript".to_owned(),
        })
    }
}

/// Adapter failures. Every unsupported case carries a reason.
#[derive(Clone, Debug, Error)]
pub enum AdapterError {
    /// A final precondition failed before the adapter sent input.
    #[error("input not sent: {reason}")]
    InputRejected {
        /// Observed mismatch.
        reason: String,
    },
    /// The adapter cannot do what was asked.
    #[error("unsupported capability {capability}: {reason}")]
    UnsupportedCapability {
        /// Capability.
        capability: Capability,
        /// Why it is unavailable.
        reason: String,
    },
    /// The target is unknown.
    #[error("target {target} not found")]
    TargetNotFound {
        /// Target route.
        target: TargetId,
    },
    /// The frame route is unavailable.
    #[error("frame {frame} in target {target} is unavailable: {reason}")]
    FrameUnavailable {
        /// Target route.
        target: TargetId,
        /// Frame route.
        frame: FrameId,
        /// Why it is unavailable.
        reason: String,
    },
    /// The protocol returned an error.
    #[error("CDP {method} failed: {message}")]
    Protocol {
        /// CDP method.
        method: String,
        /// Error message.
        message: String,
    },
    /// The connection is gone.
    #[error("adapter disconnected; resync required")]
    Disconnected,
    /// A bounded wait or call timed out.
    #[error("adapter timed out during {operation}")]
    Timeout {
        /// Operation name.
        operation: String,
    },
    /// The adapter returned a response it cannot interpret.
    #[error("invalid adapter response for {operation}: {reason}")]
    InvalidResponse {
        /// Operation name.
        operation: String,
        /// Why it is invalid.
        reason: String,
    },
}
