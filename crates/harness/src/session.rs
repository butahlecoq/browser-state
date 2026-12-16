//! One browser session behind the MCP bridge.
//!
//! The session owns the adapter, the capture path, and the executor. Tools can
//! only read the projected state and act through an opaque action id. No tool
//! exposes a selector, a raw CDP method, or an unvalidated node.

mod changes;
mod checks;
mod document_wait;
mod interaction;
mod material;
mod options;
mod recovery;
mod selects;
pub use changes::{ChangeSummary, ContentView, ControlChanges, SelectionChanges};
pub use checks::Check;
pub use selects::SelectArguments;
mod evidence;
pub use evidence::ActionEvidence;
use evidence::Attempt;

use std::collections::BTreeSet;
use std::time::{Duration, Instant};

use adapter_api::{
    BrowserAdapter, DispatchRequest, EvalWorld, Input, TargetInfo, TargetKind, WaitOutcome,
    WaitPredicate,
};
use adapter_cdp::CdpAdapter;
use adapter_cdp::cdp::TARGET_URL_ENV;
use serde::Serialize;
use serde_json::{Map, Value};
use state_core::api::full_view_records;
use state_core::delivery::{FactLimits, FactPolicy, deliver_entity};
use state_core::expectation::Expectation;
use state_core::ids::{ConnectionEpoch, DocumentEpoch, FrameId, ObservationId, TargetId};
use state_core::option_scope::OptionScope;
use state_core::patch::{DeltaBasis, Patch, delta_checkpoint_reason, diff as patch_diff};
use state_core::projection::{
    ActionId, EntityId, FactSet, FactValue, ProjectedAction, Projection, ProjectionActionKind,
};
use state_core::search::{SearchQuery, SearchScope, search_action, search_entity};
use state_core::state::CanonicalState;
use state_engine::action::{
    ActionError, ActionInput, ActionOperation, DispatchStatus, EffectStatus, Executor,
    prepare_action, prepare_live_action,
};
use state_engine::session::CaptureSession;

use crate::scope::{ObservationLedger, ObservationRecord, TabLease};
use thiserror::Error;

use crate::surface::{self, ExpandView, ObserveView};

/// The bridge could not complete a tool call.
#[derive(Debug, Error)]
pub enum SessionError {
    /// The adapter failed.
    #[error(transparent)]
    Adapter(#[from] adapter_api::AdapterError),
    /// Chromium could not be launched.
    #[error("could not launch Chromium: {0}")]
    Launch(String),
    /// The capture path rejected the state.
    #[error(transparent)]
    Capture(#[from] state_engine::session::SessionError),
    /// The browser has no page target.
    #[error("the browser has no page target")]
    NoPageTarget,
    /// The configured target selector matched no page.
    #[error("{0}")]
    TargetSelection(String),
    /// Navigation did not reach a complete document.
    #[error("navigation did not complete")]
    NavigationTimeout,
    /// No state has been observed yet.
    #[error("no state is available; call state_navigate or state_snapshot first")]
    NoState,
    /// The caller used an action id from another state.
    #[error(
        "state {0} is not the current state; use state_observe(refresh=false) and choose a current action_id"
    )]
    UnknownState(u64),
    /// The handle belongs to an older delivered observation.
    #[error("observation {0} is not the current observation")]
    StaleObservation(u64),
    /// The action id is not in the current projection.
    #[error("action {0} is not in the current state; use state_find to get a current action_id")]
    UnknownAction(u32),
    /// The action kind needs an argument.
    #[error("action {action_id} of kind {kind} needs {argument}")]
    MissingArgument {
        /// Action id.
        action_id: u32,
        /// Kind name.
        kind: &'static str,
        /// Argument name.
        argument: &'static str,
    },
    /// The entity id is not in the current projection.
    #[error("entity {0} is not in the current state")]
    UnknownEntity(u32),
    /// The executor rejected the action before dispatch.
    #[error(transparent)]
    Action(#[from] ActionError),
    /// An expansion request was invalid.
    #[error("{0}")]
    Expand(String),
    /// A bounded delivery could not be built.
    #[error("{0}")]
    Delivery(String),
}

/// A compact region in a snapshot.
#[derive(Clone, PartialEq, Eq, Debug, Serialize)]
pub struct RegionView {
    /// Projection-local id.
    pub id: u32,
    /// Region kind.
    pub kind: String,
    /// Region name, when known.
    pub name: Option<String>,
    /// Entities in business order.
    pub entities: Vec<u32>,
}

/// A compact action in a snapshot or entity view.
#[derive(Clone, PartialEq, Eq, Debug, Serialize)]
pub struct ActionView {
    /// Projection-local id.
    pub id: u32,
    /// Owning entity.
    pub entity: u32,
    /// Action kind.
    pub kind: String,
    /// Argument for the projected operation; explicit overrides have their own schema.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub requires: Option<&'static str>,
    /// Accessible role.
    pub role: String,
    /// Accessible name.
    pub name: String,
    /// Nearby structural heading for repeated controls.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub heading: Option<String>,
}

/// A compact entity in a snapshot.
#[derive(Clone, PartialEq, Eq, Debug, Serialize)]
pub struct EntitySummary {
    /// Projection-local id.
    pub id: u32,
    /// Owning region.
    pub region: u32,
    /// Accessible role.
    pub role: String,
    /// Computed label before the fact-level clip; the identifier stays whole.
    pub label: Option<String>,
    /// Actions available on this entity.
    pub actions: Vec<u32>,
    /// Actions on this entity that were not delivered.
    #[serde(skip_serializing_if = "is_zero")]
    pub actions_omitted: usize,
}

/// The state visible to a tool caller.
#[derive(Clone, PartialEq, Eq, Debug, Serialize)]
pub struct SnapshotView {
    /// Exact argument previews from the same observation.
    #[serde(skip_serializing_if = "SelectArguments::is_empty")]
    pub select_arguments: SelectArguments,
    /// Individually addressable targets inside composite entities.
    #[serde(skip_serializing_if = "crate::surface::ControlGroups::is_empty")]
    pub control_groups: crate::surface::ControlGroups,
    /// Opaque state id. Actions from another state are rejected.
    pub state_id: u64,
    /// Delivery version, distinct from `state_id`.
    pub observation_id: u64,
    /// Current page URL.
    pub url: String,
    /// Current page title.
    pub title: String,
    /// Regions in document order.
    pub regions: Vec<RegionView>,
    /// Entities in business order.
    pub entities: Vec<EntitySummary>,
    /// Actions in entity order.
    pub actions: Vec<ActionView>,
    /// Actions beyond the delivery cap.
    #[serde(skip_serializing_if = "is_zero")]
    pub actions_omitted: usize,
    /// Entities beyond the delivery cap.
    #[serde(skip_serializing_if = "is_zero")]
    pub entities_omitted: usize,
    /// How to reach the omitted items, when any.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub hint: String,
    /// Known page-wide signals.
    pub global: Vec<String>,
    /// Explicit capture gaps, when any.
    pub issues: Vec<String>,
    /// Scopes that were invalidated during capture and are not fresh.
    pub dirty_scopes: Vec<String>,
    /// Navigation did not reach a complete document. The snapshot still
    /// describes the reached page so the caller can inspect it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub navigation_error: Option<String>,
}

/// A pinned observation handle.
///
/// Rendering is separate: the same handle can produce the full snapshot or the
/// compact surface without capturing again or materializing the other form.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct ObservedState {
    /// Opaque state id.
    pub state_id: u64,
    /// Delivery version, distinct from `state_id`.
    pub observation_id: u64,
    /// Current page URL.
    pub url: String,
    /// Current page title.
    pub title: String,
    /// Explicit capture gaps, when any.
    pub issues: Vec<String>,
    /// Scopes invalidated during capture and not fresh.
    pub dirty_scopes: Vec<String>,
    /// Navigation did not reach a complete document.
    pub navigation_error: Option<String>,
}

/// Maximum actions delivered with one entity.
///
/// The canonical projection keeps every action; delivery is bounded so a
/// page-level container cannot return the whole action inventory in one
/// response. Omitted actions stay reachable through `state_expand`.
pub const MAX_ENTITY_ACTIONS: usize = 24;
pub(crate) const ENTITY_PAGE_BYTES: usize = 16 * 1024;

/// One entity with its facts and actions.
#[derive(Clone, PartialEq, Eq, Debug, Serialize)]
pub struct EntityView {
    /// Opaque state id.
    pub state_id: u64,
    /// Projection-local id.
    pub id: u32,
    /// Owning region.
    pub region: u32,
    /// Accessible role.
    pub role: String,
    /// Computed label before the fact-level clip; the identifier stays whole.
    pub label: Option<String>,
    /// Observed facts. Unknown stays explicitly unknown.
    pub facts: Map<String, Value>,
    /// Facts hidden by the selected delivery policy, each with a reason.
    pub omitted_facts: Vec<state_core::bounded::FactOmission>,
    /// Kept facts whose text was clipped, each with a truncation reason.
    pub truncated_facts: Vec<state_core::bounded::FactTruncation>,
    /// Actions available on this entity.
    pub actions: Vec<ActionView>,
    /// Actions on this entity that were not delivered.
    #[serde(skip_serializing_if = "is_zero")]
    pub actions_omitted: usize,
    /// How to reach the omitted actions, when any.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub actions_hint: String,
}

#[allow(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde passes the field by reference"
)]
fn is_zero(value: &usize) -> bool {
    *value == 0
}

const TEXT_HINT: &str =
    "See rendered_text for stored layout excerpts. They are not action or entity matches.";

#[derive(Serialize)]
pub(crate) struct LinkEvidence {
    state_id: u64,
    observation_id: u64,
    coverage: state_core::coverage::Coverage,
    #[serde(flatten)]
    destinations: state_core::content::LinkDestinations,
}

/// Layout evidence in the stored main document. Never an actionable match.
#[derive(Clone, PartialEq, Eq, Debug, Serialize)]
pub struct RenderedText {
    observation_id: u64,
    coverage: state_core::coverage::Coverage,
    #[serde(flatten)]
    matches: state_core::content::TextMatches,
}

/// A bounded list of entities from the stored state.
#[derive(Clone, PartialEq, Eq, Debug, Serialize)]
pub struct EntityListView {
    /// Position in the ordered selection, not an entity ID.
    #[serde(skip_serializing_if = "is_zero")]
    pub offset: usize,
    /// Continue with this offset and the same selection and state pin.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next_offset: Option<usize>,
    /// A single item too large for this page; read directly by ID.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub oversized_entity_id: Option<u32>,
    /// Separate positive text evidence when no entity matched.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rendered_text: Option<RenderedText>,
    /// Opaque state id.
    pub state_id: u64,
    /// Region filter, when the request used one.
    pub region: Option<u32>,
    /// Text filter, when the request used one.
    pub query: Option<String>,
    /// Number of entities that matched before the cap.
    pub matched: usize,
    /// Number of entities delivered.
    pub shown: usize,
    /// Matching entities in page order.
    pub entities: Vec<EntityView>,
    /// Accounting for delivered, omitted, and truncated items.
    pub ledger: crate::surface::OmissionLedger,
    /// How to narrow or widen the result.
    pub hint: String,
}

/// One ranked target candidate from the stored state.
#[derive(Clone, PartialEq, Eq, Debug, Serialize)]
pub struct FindCandidate {
    /// Projection-local entity id.
    pub entity: u32,
    /// Owning region.
    pub region: u32,
    /// Accessible role.
    pub role: String,
    /// Computed label.
    pub label: Option<String>,
    /// Actions available on this entity.
    pub actions: Vec<ActionView>,
    /// Actions beyond the delivery cap.
    #[serde(skip_serializing_if = "is_zero")]
    pub actions_omitted: usize,
    /// Decision facts useful for grounding.
    pub facts: Map<String, Value>,
}

/// Ranked target candidates for one semantic step.
#[derive(Clone, PartialEq, Eq, Debug, Serialize)]
pub struct FindView {
    /// Choice evidence limited to matching delivered actions.
    #[serde(skip_serializing_if = "SelectArguments::is_empty")]
    pub select_arguments: SelectArguments,
    /// Opaque state id.
    pub state_id: u64,
    /// Number of candidates before the cap.
    pub matched: usize,
    /// Number of candidates delivered.
    pub shown: usize,
    /// Ranked candidates, best first.
    pub candidates: Vec<FindCandidate>,
    /// How to narrow or act.
    pub hint: String,
}

/// One page target visible to the harness.
#[derive(Clone, PartialEq, Eq, Debug, Serialize)]
pub struct TabView {
    /// Adapter-local target id, usable in `state_tabs`.
    pub tab: u64,
    /// Backend key, stable across clients when the adapter exposes one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
    /// Current URL.
    pub url: String,
    /// Document title.
    pub title: String,
    /// Whether this is the target the session is bound to.
    pub current: bool,
}

/// The page targets and the session's current one.
#[derive(Clone, PartialEq, Eq, Debug, Serialize)]
pub struct TabsView {
    /// Page targets, in adapter order.
    pub tabs: Vec<TabView>,
    /// Current target, when one is bound.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub current: Option<u64>,
}

/// A tab operation that leaves the session bound to a captured page.
#[derive(Clone, PartialEq, Eq, Debug, Serialize)]
pub struct TabSwitch {
    /// Target the session is bound to.
    pub tab: u64,
    /// Backend key, stable across clients when the adapter exposes one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
    /// Current URL.
    pub url: String,
    /// Document title.
    pub title: String,
    /// New state id.
    pub state_id: u64,
    /// New observation id.
    pub observation_id: u64,
}

/// One item in the harness checklist.
#[derive(Clone, PartialEq, Eq, Debug, Serialize)]
pub struct PlanItem {
    /// Stable item id.
    pub id: u32,
    /// Short description.
    pub text: String,
    /// Current status.
    pub status: PlanStatus,
}

/// Checklist status.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PlanStatus {
    /// Not started.
    Pending,
    /// Currently being worked on.
    InProgress,
    /// Completed.
    Done,
}

impl PlanStatus {
    fn parse(value: &str) -> Option<Self> {
        match value {
            "pending" => Some(Self::Pending),
            "in_progress" => Some(Self::InProgress),
            "done" => Some(Self::Done),
            _ => None,
        }
    }
}

/// A compact checklist view attached to every read surface.
#[derive(Clone, PartialEq, Eq, Debug, Serialize)]
pub struct PlanView {
    /// Items in order.
    pub items: Vec<PlanItem>,
    /// Items not yet done.
    pub remaining: usize,
    /// Whether every item is done.
    pub complete: bool,
}

/// A delta from a caller-held observation, or an explicit checkpoint request.
#[derive(Clone, PartialEq, Eq, Debug, Serialize)]
pub struct DeltaView {
    /// Bounded observations, independent of whether the patch is usable.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub changes: Option<ChangeSummary>,
    /// Observation the caller said it held.
    pub base_observation_id: u64,
    /// Observation produced by the read.
    pub to_observation_id: u64,
    /// State the caller said it held.
    pub from_state_id: u64,
    /// State produced by the read.
    pub to_state_id: u64,
    /// Patch from the base to the new observation, when one is usable.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub patch: Option<Patch>,
    /// Whether the caller must take a full checkpoint.
    pub checkpoint_required: bool,
    /// Why a checkpoint is required.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

/// The result of one validated action.
#[derive(Clone, PartialEq, Eq, Debug, Serialize)]
pub struct ActResult {
    /// Optional caller assertion; independent of dispatch and effect.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expectation: Option<Check>,
    /// Action that was attempted.
    pub action_id: u32,
    /// State the action was validated against.
    pub state_id: u64,
    /// Dispatch axis.
    pub dispatch: String,
    /// Effect axis.
    pub effect: String,
    /// Current target value, bounded as described by `evidence`.
    pub observed_value: Option<String>,
    /// What the pinned observations established, including any gap.
    pub evidence: Option<ActionEvidence>,
    /// Observed control transitions, independent of the requested effect.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub control_changes: Option<ControlChanges>,
    /// Bounded rendered text observed after the action.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub content_changes: Option<ContentView>,
    /// Observed changes on other single-select controls.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub selection_changes: Option<SelectionChanges>,
    /// Extra detail, such as a lost response.
    pub detail: Option<String>,
    /// Optional delta from the caller's base observation.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub delta: Option<DeltaView>,
    /// Pinned next state, when capture succeeded. Rendered by the caller.
    #[serde(skip)]
    pub next: Option<ObservedState>,
    /// Capture failure after a dispatched action. The action may have happened.
    pub capture_error: Option<String>,
}

/// Arguments for one action.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct ActRequest {
    /// Explicit operation, or the projected action kind by default.
    pub operation: ActionOperation,
    /// State the caller observed.
    pub state_id: u64,
    /// Action id from that state.
    pub action_id: u32,
    /// Text for fill and select actions.
    pub value: Option<String>,
    /// Key for press actions.
    pub key: Option<String>,
    /// Physical code for press actions.
    pub code: Option<String>,
}

/// One item in an ordered batch action.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct BatchItemRequest {
    /// Explicit operation, or the projected action kind by default.
    pub operation: ActionOperation,
    /// Action id from the batch state.
    pub action_id: u32,
    /// Text for fill, type, or select.
    pub value: Option<String>,
    /// Key for press.
    pub key: Option<String>,
    /// Physical code for press.
    pub code: Option<String>,
}

/// The result of one batch item.
#[derive(Clone, PartialEq, Eq, Debug, Serialize)]
pub struct BatchItemResult {
    /// Action id from the batch state.
    pub action_id: u32,
    /// Whether the item reached dispatch.
    pub attempted: bool,
    /// Dispatch axis.
    pub dispatch: String,
    /// Effect axis.
    pub effect: String,
    /// Value observed after the batch, when the action is still addressable.
    pub observed_value: Option<String>,
    /// Final capture evidence. Absent for rejected or skipped items.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub evidence: Option<ActionEvidence>,
    /// Whether the observed value or effect verified the item.
    pub verified: bool,
    /// Preparation or dispatch error for this item.
    pub error: Option<String>,
    /// Extra detail, such as a lost response.
    pub detail: Option<String>,
}

/// How a URL wait matches.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum UrlMatch {
    /// Substring match.
    Contains,
    /// JavaScript regular expression.
    Regex,
}

/// One explicit wait request.
#[derive(Clone, Copy, Debug)]
pub struct WaitRequest<'a> {
    /// Text that must appear.
    pub text: Option<&'a str>,
    /// Interpret `text` as text that must disappear.
    pub text_disappears: bool,
    /// URL that must match.
    pub url: Option<&'a str>,
    /// URL matching mode.
    pub url_match: UrlMatch,
    /// Run a bounded per-document settle after the condition.
    pub settle: bool,
    /// Condition timeout in milliseconds.
    pub timeout_ms: u64,
}

/// The result of one explicit JavaScript evaluation.
#[derive(Clone, PartialEq, Eq, Debug, Serialize)]
pub struct EvalResult {
    /// State the evaluation was requested against.
    pub state_id: u64,
    /// Observation produced after the evaluation.
    pub observation_id: u64,
    /// `isolated` or `main`.
    pub world: String,
    /// Serialized result, when a value was returned.
    pub value: Option<String>,
    /// Exception text, when the expression threw.
    pub exception: Option<String>,
    /// Whether the evaluation exceeded its deadline.
    pub timed_out: bool,
    /// Whether the serialized result was clipped.
    pub truncated: bool,
    /// Dispatch axis.
    pub dispatch: String,
    /// Effect axis.
    pub effect: String,
    /// Capture failure after the evaluation. The expression may have run.
    pub capture_error: Option<String>,
    /// Pinned next state, when capture succeeded.
    #[serde(skip)]
    pub next: Option<ObservedState>,
}

/// The result of one wait.
#[derive(Clone, PartialEq, Eq, Debug, Serialize)]
pub struct WaitResult {
    /// Predicate evidence for an explicit expectation wait.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expectation: Option<Check>,
    /// State the wait ended on.
    pub state_id: u64,
    /// Observation delivered with the result.
    pub observation_id: u64,
    /// `satisfied`, `timeout`, `settled`, `already_settled`, `navigation`, or
    /// `scope_unknown` or `inconclusive`.
    pub status: String,
    /// Description of the requested condition.
    pub condition: Option<String>,
    /// Last observed value or stability evidence.
    pub evidence: Option<String>,
    /// Extra detail, such as a timeout reason.
    pub detail: Option<String>,
    /// Pinned next state, when capture succeeded.
    #[serde(skip)]
    pub next: Option<ObservedState>,
}

/// The result of an ordered batch action.
#[derive(Clone, PartialEq, Eq, Debug, Serialize)]
pub struct BatchActResult {
    /// State the batch was validated against.
    pub state_id: u64,
    /// `complete`, `partial`, `failed`, or `unknown`.
    pub status: String,
    /// Per-item outcomes in request order.
    pub items: Vec<BatchItemResult>,
    /// One shared comparison, never attributed to individual items.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub control_changes: Option<ControlChanges>,
    /// Shared final rendered text, not per-item proof.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub content_changes: Option<ContentView>,
    /// Changes outside the batch targets, shared by the batch.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub selection_changes: Option<SelectionChanges>,
    /// Pinned next state, when capture succeeded.
    #[serde(skip)]
    pub next: Option<ObservedState>,
    /// Capture failure after a dispatched batch. The actions may have happened.
    pub capture_error: Option<String>,
}

struct ActionTransaction<'a> {
    record: &'a ObservationRecord,
    executor: &'a mut Executor,
    adapter: &'a mut dyn BrowserAdapter,
}

enum TransactionError {
    Prepare(ActionError),
    Dispatch(ActionError),
}

enum Pending {
    Dispatched(Attempt),
    Rejected(Box<BatchItemResult>),
}

struct ActionCapture<'a> {
    displaced: Option<ObservationRecord>,
    error: Option<String>,
    held: Option<&'a ObservationRecord>,
}

impl<'a> ActionCapture<'a> {
    fn before(&self) -> Option<&ObservationRecord> {
        self.displaced
            .as_ref()
            .or_else(|| self.error.as_ref().and(self.held))
    }

    fn after(&self) -> Option<&'a ObservationRecord> {
        self.held.filter(|_| self.error.is_none())
    }
}

impl<'a> ActionTransaction<'a> {
    fn pin(session: &'a mut BrowserSession, state_id: u64) -> Result<Self, SessionError> {
        let record = session.ledger.current().ok_or(SessionError::NoState)?;
        if record.handle.state_id != state_id {
            return Err(SessionError::UnknownState(state_id));
        }
        Ok(Self {
            record,
            executor: &mut session.executor,
            adapter: &mut *session.adapter,
        })
    }

    fn check_batch(&self, requests: &[BatchItemRequest]) -> Result<(), SessionError> {
        let mut seen = BTreeSet::new();
        for request in requests {
            if !seen.insert(request.action_id) {
                return Err(SessionError::Expand(format!(
                    "batch item {} repeats an action id; use separate state_act calls with the returned next.state_id",
                    request.action_id
                )));
            }
            let action = self
                .record
                .projection
                .action(ActionId::new(request.action_id))
                .ok_or(SessionError::UnknownAction(request.action_id))?;
            request
                .operation
                .check_assertion(
                    action,
                    request.value.is_some(),
                    request.key.is_some() || request.code.is_some(),
                )
                .map_err(SessionError::Action)?;
        }
        Ok(())
    }

    fn execute(
        &mut self,
        request: ActRequest,
        scope: Option<OptionScope>,
        child_label: Option<&str>,
    ) -> Result<Attempt, TransactionError> {
        // A scope adds a precondition to the same click. Changing or dropping
        // the assertion must not buy another send on the same pin.
        let key = request_id(&request);
        let input = ActionInput {
            operation: request.operation,
            value: request.value,
            key: request.key,
            code: request.code,
        };
        let prepared = if let Some(label) = child_label {
            let mut prepared = prepare_action(&self.record.projection, request.action_id, input)
                .map_err(TransactionError::Prepare)?;
            prepared
                .bind_child(&self.record.state, &self.record.projection, label)
                .map_err(TransactionError::Prepare)?;
            prepared
        } else if let Some(scope) = scope {
            // Scoped clicks never need native select option polling.
            let mut prepared = prepare_action(&self.record.projection, request.action_id, input)
                .map_err(TransactionError::Prepare)?;
            let action = self
                .record
                .projection
                .action(ActionId::new(request.action_id))
                .ok_or(TransactionError::Prepare(
                    ActionError::UnknownProjectedAction {
                        action_id: request.action_id,
                    },
                ))?;
            prepared
                .bind_option(&self.record.state, action, scope)
                .map_err(TransactionError::Prepare)?;
            prepared
        } else {
            prepare_live_action(
                &self.record.projection,
                request.action_id,
                input,
                self.adapter,
            )
            .map_err(TransactionError::Prepare)?
        };
        let outcome = self
            .executor
            .execute_prepared(self.adapter, &self.record.state, &prepared, &key)
            .map_err(TransactionError::Dispatch)?;
        let mut attempt = Attempt::new(
            request.action_id,
            self.record.handle.observation_id,
            &prepared.descriptor().kind,
            outcome,
        );
        attempt.child = child_label.is_some();
        Ok(attempt)
    }
}

/// Owns the browser, the capture session, and the executor for one bridge.
pub struct BrowserSession {
    adapter: Box<dyn BrowserAdapter>,
    capture: CaptureSession,
    executor: Executor,
    lease: TabLease,
    ledger: ObservationLedger,
    changed_domains: BTreeSet<ActionId>,
    fact_set: FactSet,
    settled_epochs: BTreeSet<EpochKey>,
    plan: Vec<PlanItem>,
    next_plan_id: u32,
}

impl BrowserSession {
    /// Wraps an adapter. Used by tests and by callers with a shared transport.
    #[must_use]
    pub fn new(adapter: Box<dyn BrowserAdapter>, connection_epoch: ConnectionEpoch) -> Self {
        Self {
            adapter,
            capture: CaptureSession::new(connection_epoch),
            executor: Executor::new(),
            lease: TabLease::new(),
            ledger: ObservationLedger::new(),
            changed_domains: BTreeSet::new(),
            fact_set: FactSet::Full,
            settled_epochs: BTreeSet::new(),
            plan: Vec::new(),
            next_plan_id: 1,
        }
    }

    /// Selects which facts every later observation delivers.
    ///
    /// This changes delivery only: entity ids, action ids, and validation
    /// material stay the same, so a caller can compare fact sets without
    /// changing addressing.
    pub fn set_fact_set(&mut self, fact_set: FactSet) {
        self.fact_set = fact_set;
    }

    /// Launches headless Chromium and connects the bridge to it.
    pub fn launch() -> Result<Self, SessionError> {
        let adapter =
            CdpAdapter::launch().map_err(|error| SessionError::Launch(error.to_string()))?;
        Ok(Self::new(Box::new(adapter), ConnectionEpoch::new(1)))
    }

    /// Navigates to a URL, waits for the document, and returns a pinned handle.
    pub fn navigate_state(&mut self, url: &str) -> Result<ObservedState, SessionError> {
        let target = self.page_target()?;
        self.adapter.navigate(target, url)?;
        let outcome = self
            .adapter
            .wait(&WaitPredicate::NavigationComplete { target })?;
        let mut observed = self.observe_state()?;
        if !outcome.satisfied {
            observed.navigation_error = Some("navigation did not complete".to_owned());
        }
        Ok(observed)
    }

    /// Lists page targets and marks the session's current one.
    pub fn tabs(&mut self) -> Result<TabsView, SessionError> {
        let current = self.lease.current();
        let tabs = self
            .adapter
            .targets()?
            .into_iter()
            .filter(|target| target.kind == TargetKind::Page)
            .map(|target| TabView {
                tab: target.target.get(),
                key: self.adapter.target_key(target.target),
                url: target.url,
                title: target.title,
                current: Some(target.target) == current,
            })
            .collect();
        Ok(TabsView {
            tabs,
            current: current.map(TargetId::get),
        })
    }

    /// Opens a new owned tab and captures it.
    pub fn open_tab(&mut self, url: &str) -> Result<TabSwitch, SessionError> {
        let target = self.adapter.open_target(url)?;
        self.capture_tab(target)
    }

    /// Activates an existing page target before capturing it.
    pub fn switch_tab(&mut self, tab: u64) -> Result<TabSwitch, SessionError> {
        let target = TargetId::new(tab);
        self.require_page(target)?;
        self.adapter.activate_target(target)?;
        self.capture_tab(target)
    }

    /// A compatibility tool's tab selector routes the request without
    /// changing foreground focus just to read a background document.
    pub(crate) fn route_tab(&mut self, tab: u64) -> Result<TabSwitch, SessionError> {
        let target = TargetId::new(tab);
        self.require_page(target)?;
        self.capture_tab(target)
    }

    fn capture_tab(&mut self, target: TargetId) -> Result<TabSwitch, SessionError> {
        self.bind_target(Some(target));
        self.observe_state()?;
        self.tab_switch(target)
    }

    /// Closes a page target. Closing the current tab leaves the session
    /// unbound; the next observation opens a fresh owned tab.
    pub fn close_tab(&mut self, tab: u64) -> Result<TabsView, SessionError> {
        let target = TargetId::new(tab);
        self.adapter.close_target(target)?;
        if self.lease.current() == Some(target) {
            self.bind_target(None);
        }
        self.tabs()
    }

    pub(crate) fn current_state_id(&self) -> Option<u64> {
        self.ledger.projection().map(|view| view.state_id.get())
    }

    pub(crate) fn check_single_select(&self, id: u32, wanted: &str) -> Result<(), String> {
        let record = self.ledger.current().ok_or("missing observation")?;
        let action = record
            .projection
            .action(ActionId::new(id))
            .ok_or("missing action")?;
        let node = record.state.node(action.node_ref).ok_or("missing select")?;
        if node.attributes.contains_key("multiple") {
            return Err("multiple selection is unsupported".into());
        }
        let mut matches = action
            .options
            .iter()
            .filter(|o| o.value == wanted || o.label == wanted);
        let option = matches.next().ok_or("missing option")?;
        if option.disabled
            || matches.next().is_some()
            || action
                .options
                .iter()
                .filter(|o| o.value == option.value)
                .count()
                != 1
        {
            return Err("disabled or ambiguous option".into());
        }
        Ok(())
    }

    fn bind_target(&mut self, target: Option<TargetId>) {
        self.lease.bind(target);
        self.capture.set_target(target);
        self.ledger.reset();
        self.changed_domains.clear();
        self.settled_epochs.clear();
    }

    fn require_page(&mut self, target: TargetId) -> Result<(), SessionError> {
        let known = self
            .adapter
            .targets()?
            .iter()
            .any(|candidate| candidate.target == target && candidate.kind == TargetKind::Page);
        if known {
            Ok(())
        } else {
            Err(SessionError::TargetSelection(format!(
                "tab {} is not a page target",
                target.get()
            )))
        }
    }

    fn tab_switch(&mut self, target: TargetId) -> Result<TabSwitch, SessionError> {
        let info = self
            .adapter
            .targets()?
            .into_iter()
            .find(|candidate| candidate.target == target)
            .ok_or_else(|| {
                SessionError::TargetSelection(format!("tab {} disappeared", target.get()))
            })?;
        let state_id = self.current_state_id().unwrap_or(0);
        let observation_id = self
            .ledger
            .context()
            .map_or(0, |context| context.observation_id.get());
        Ok(TabSwitch {
            tab: target.get(),
            key: self.adapter.target_key(target),
            url: info.url,
            title: info.title,
            state_id,
            observation_id,
        })
    }

    /// Captures the current page and returns a pinned handle.
    pub fn observe_state(&mut self) -> Result<ObservedState, SessionError> {
        self.capture_page()?;
        self.stored_state()
    }

    fn capture_page(&mut self) -> Result<Option<ObservationRecord>, SessionError> {
        self.ledger.start_capture();
        self.page_target()?;
        let observed = self.capture.observe_best_effort(&mut *self.adapter)?;
        let previous = self.ledger.commit(observed);
        self.changed_domains = selects::changed_domains(previous.as_ref(), self.ledger.current());
        Ok(previous)
    }

    fn capture_after_action(&mut self) -> ActionCapture<'_> {
        let (displaced, error) = match self.capture_page() {
            Ok(record) => (record, None),
            Err(error) => (None, Some(error.to_string())),
        };
        ActionCapture {
            displaced,
            error,
            held: self.ledger.current(),
        }
    }

    /// Captures the current page and optionally returns a delta from a base.
    pub fn observe_with_delta(
        &mut self,
        base_observation_id: Option<u64>,
    ) -> Result<(ObservedState, Option<DeltaView>), SessionError> {
        let previous = self.capture_page()?;
        let delta = base_observation_id
            .map(|base| delta_view(base, previous.as_ref(), self.ledger.current()));
        Ok((self.stored_state()?, delta))
    }

    /// Evaluates explicit JavaScript and captures the resulting state.
    pub fn eval(
        &mut self,
        state_id: u64,
        expression: &str,
        world: EvalWorld,
        timeout_ms: u64,
        observe: bool,
    ) -> Result<EvalResult, SessionError> {
        if expression.trim().is_empty() {
            return Err(SessionError::Expand(
                "state_eval expression must not be empty".to_owned(),
            ));
        }
        let projection = self.ledger.projection().ok_or(SessionError::NoState)?;
        if projection.state_id.get() != state_id {
            return Err(SessionError::UnknownState(state_id));
        }
        let target = self.page_target()?;
        let outcome = self
            .adapter
            .evaluate(target, expression, world, timeout_ms)?;
        let (next, capture_error) = if observe {
            match self.observe_state() {
                Ok(observed) => (Some(observed), None),
                Err(error) => (None, Some(error.to_string())),
            }
        } else {
            (None, None)
        };
        let observation_id = self
            .ledger
            .context()
            .map_or(0, |context| context.observation_id.get());
        let (value, truncated) = match outcome.value {
            Some(value) if value.chars().count() > 8_000 => {
                let mut clipped = value.chars().take(8_000).collect::<String>();
                clipped.push('…');
                (Some(clipped), true)
            }
            value => (value, false),
        };
        Ok(EvalResult {
            state_id,
            observation_id,
            world: match outcome.world {
                EvalWorld::Main => "main".to_owned(),
                EvalWorld::Isolated => "isolated".to_owned(),
            },
            value,
            exception: outcome.exception,
            timed_out: outcome.timed_out,
            truncated,
            dispatch: if outcome.timed_out {
                "unknown".to_owned()
            } else {
                "acknowledged".to_owned()
            },
            effect: "inconclusive".to_owned(),
            capture_error,
            next,
        })
    }

    /// Waits for an explicit condition and optionally a bounded document settle.
    #[allow(clippy::too_many_lines)] // condition and bounded settle share one deadline
    pub fn wait_for(&mut self, request: &WaitRequest<'_>) -> Result<WaitResult, SessionError> {
        let (condition, expression) = wait_condition(request)?;
        let timeout_ms = request.timeout_ms.clamp(1, 10_000);
        let target = self.page_target()?;
        let outcome = if let Some(expression) = expression {
            self.adapter.wait(&WaitPredicate::BoundedExpression {
                target,
                expression,
                expected: None,
                timeout_ms,
            })?
        } else {
            WaitOutcome {
                satisfied: true,
                timed_out: false,
                last_value: None,
            }
        };
        let mut current = self.observe_state()?;
        if !outcome.satisfied {
            return Ok(wait_result(
                "timeout",
                Some(condition),
                outcome.last_value,
                Some("condition timed out".to_owned()),
                current,
            ));
        }
        if !request.settle {
            return Ok(wait_result(
                "satisfied",
                Some(condition),
                outcome.last_value,
                None,
                current,
            ));
        }
        if let Some(epoch) = self.ledger.state().map(epoch_key)
            && self.settled_epochs.contains(&epoch)
        {
            return Ok(wait_result(
                "already_settled",
                Some(condition),
                Some("document epoch already settled".to_owned()),
                None,
                current,
            ));
        }
        let network = self.adapter.wait(&WaitPredicate::NetworkIdle {
            target,
            quiet_ms: 120,
            timeout_ms: 1_000,
        })?;
        // The page can change during the wait even if unrelated traffic never stops.
        current = self.observe_state()?;
        if !network.satisfied {
            return Ok(wait_result(
                "timeout",
                Some(condition),
                network.last_value,
                Some("network did not become quiet".to_owned()),
                current,
            ));
        }
        let Some(epoch) = self.ledger.state().map(epoch_key) else {
            return Ok(wait_result(
                "scope_unknown",
                Some(condition),
                None,
                Some("no captured state".to_owned()),
                current,
            ));
        };
        if self.settled_epochs.contains(&epoch) {
            return Ok(wait_result(
                "already_settled",
                Some(condition),
                Some("document epoch already settled".to_owned()),
                None,
                current,
            ));
        }
        let deadline = Instant::now() + Duration::from_secs(1);
        loop {
            let Some(sample_epoch) = self.ledger.state().map(epoch_key) else {
                return Ok(wait_result(
                    "scope_unknown",
                    Some(condition),
                    None,
                    Some("no captured state".to_owned()),
                    current,
                ));
            };
            let context_ok = self.ledger.context().is_some_and(|context| {
                context.coverage.is_complete() && context.freshness.is_observed()
            });
            if !context_ok {
                return Ok(wait_result(
                    "scope_unknown",
                    Some(condition),
                    None,
                    Some("coverage or freshness cannot support a settle claim".to_owned()),
                    current,
                ));
            }
            let before = self
                .ledger
                .projection()
                .and_then(|projection| serde_json::to_vec(&full_view_records(projection)).ok());
            if Instant::now() >= deadline {
                return Ok(wait_result(
                    "timeout",
                    Some(condition),
                    Some("document kept changing".to_owned()),
                    Some("settle deadline expired".to_owned()),
                    current,
                ));
            }
            std::thread::sleep(Duration::from_millis(120));
            let next = self.observe_state()?;
            let next_epoch = self.ledger.state().map(epoch_key);
            if Some(&sample_epoch) != next_epoch.as_ref() {
                return Ok(wait_result(
                    "navigation",
                    Some(condition),
                    Some("document epoch changed during settle".to_owned()),
                    None,
                    next,
                ));
            }
            let after = self
                .ledger
                .projection()
                .and_then(|projection| serde_json::to_vec(&full_view_records(projection)).ok());
            if before.is_some() && before == after {
                self.settled_epochs.insert(sample_epoch);
                return Ok(wait_result(
                    "scope_stable",
                    Some(condition),
                    Some(
                        "DOM stable for 120 ms; network quiet was not independently observed"
                            .to_owned(),
                    ),
                    None,
                    next,
                ));
            }
            current = next;
        }
    }

    /// Returns the pinned handle of the stored state without capturing.
    pub fn stored_state(&self) -> Result<ObservedState, SessionError> {
        self.ledger
            .current()
            .map(|record| record.handle.clone())
            .ok_or(SessionError::NoState)
    }

    /// Renders the full compatibility snapshot for a pinned handle.
    pub fn full_view(
        &self,
        observed: &ObservedState,
        cap: usize,
    ) -> Result<SnapshotView, SessionError> {
        self.check_observed(observed)?;
        let projection = self.ledger.projection().ok_or(SessionError::NoState)?;
        let mut view = surface::full(observed, projection, cap);
        view.select_arguments = self.select_arguments(&mut [], None);
        Ok(view)
    }

    fn check_observed(&self, observed: &ObservedState) -> Result<(), SessionError> {
        let projection = self.ledger.projection().ok_or(SessionError::NoState)?;
        let context = self.ledger.context().ok_or(SessionError::NoState)?;
        if observed.state_id != projection.state_id.get() {
            return Err(SessionError::UnknownState(observed.state_id));
        }
        if observed.observation_id != context.observation_id.get() {
            return Err(SessionError::StaleObservation(observed.observation_id));
        }
        Ok(())
    }

    /// Scrolls the page viewport and returns the recaptured state.
    ///
    /// Scrolling changes the viewport, not the document, so it is not an
    /// action id. The caller keeps the same semantic state and can act on a
    /// target that was previously offscreen.
    pub fn scroll(
        &mut self,
        state_id: u64,
        delta_x: f64,
        delta_y: f64,
    ) -> Result<ObservedState, SessionError> {
        let projection = self.ledger.projection().ok_or(SessionError::NoState)?;
        if projection.state_id.get() != state_id {
            return Err(SessionError::UnknownState(state_id));
        }
        let state = self.ledger.state().ok_or(SessionError::NoState)?;
        let root = state
            .documents()
            .first()
            .and_then(|document| document.nodes().first())
            .ok_or(SessionError::NoState)?;
        self.adapter.dispatch(&DispatchRequest {
            node_ref: root.node_ref,
            input: Input::Scroll { delta_x, delta_y },
            request_id: format!("tool:scroll:{state_id}:{delta_x}:{delta_y}"),
        })?;
        std::thread::sleep(std::time::Duration::from_millis(250));
        self.observe_state()
    }

    /// Scrolls one action or entity into the viewport and recaptures.
    pub fn scroll_to(
        &mut self,
        state_id: u64,
        action_id: Option<u32>,
        entity_id: Option<u32>,
    ) -> Result<ObservedState, SessionError> {
        let projection = self.ledger.projection().ok_or(SessionError::NoState)?;
        if projection.state_id.get() != state_id {
            return Err(SessionError::UnknownState(state_id));
        }
        let node_ref = match (action_id, entity_id) {
            (Some(action_id), None) => projection
                .action(ActionId::new(action_id))
                .map(|action| action.node_ref)
                .ok_or(SessionError::UnknownAction(action_id))?,
            (None, Some(entity_id)) => projection
                .entity(EntityId::new(entity_id))
                .map(|entity| entity.node_ref)
                .ok_or(SessionError::UnknownEntity(entity_id))?,
            _ => {
                return Err(SessionError::Expand(
                    "state_scroll needs exactly one of action_id or entity_id, or neither for a page scroll"
                        .to_owned(),
                ));
            }
        };
        self.adapter.scroll_into_view(node_ref)?;
        std::thread::sleep(std::time::Duration::from_millis(200));
        self.observe_state()
    }

    /// Navigates and returns the full compatibility snapshot.
    pub fn navigate(&mut self, url: &str) -> Result<SnapshotView, SessionError> {
        let observed = self.navigate_state(url)?;
        self.full_view(&observed, crate::surface::DEFAULT_CAP)
    }

    /// Captures the current page and returns the full compatibility snapshot.
    pub fn snapshot(&mut self) -> Result<SnapshotView, SessionError> {
        let observed = self.observe_state()?;
        self.full_view(&observed, crate::surface::DEFAULT_CAP)
    }

    /// Expands one region or searches the stored projection by text.
    ///
    /// This never observes or mutates the browser.
    pub fn expand(
        &mut self,
        region: Option<u32>,
        query: Option<&str>,
        cursor: Option<&str>,
        cap: usize,
    ) -> Result<ExpandView, SessionError> {
        let policy = self.fact_policy();
        let Some((projection, context, binding, registry)) = self.ledger.parts_mut() else {
            return Err(SessionError::NoState);
        };
        let mut view = surface::expand(
            projection,
            context,
            binding,
            policy,
            surface::ExpandRequest {
                region,
                query,
                cursor,
                cap,
            },
            registry,
        )
        .map_err(|error| SessionError::Delivery(error.message()))?;
        if let Some(query) = query {
            if view.matched == 0 && region.is_none() && cursor.is_none() {
                view.rendered_text = self.rendered_text(query, cap);
                if view.rendered_text.is_some() {
                    TEXT_HINT.clone_into(&mut view.hint);
                }
            }
            let found = self.find(None, Some(query), None, None, 3)?;
            if found.matched > 0 {
                view.entities = found
                    .candidates
                    .into_iter()
                    .map(|candidate| EntitySummary {
                        id: candidate.entity,
                        region: candidate.region,
                        role: candidate.role,
                        label: candidate.label,
                        actions: candidate.actions.iter().map(|action| action.id).collect(),
                        actions_omitted: candidate.actions_omitted,
                    })
                    .collect();
                view.hint = format!(
                    "{} text entities also match; read one with state_read. {}",
                    found.matched, view.hint
                );
            }
        }
        Ok(view)
    }

    /// Renders the compact surface for a pinned handle.
    pub fn compact_view(
        &mut self,
        observed: &ObservedState,
        cap: usize,
    ) -> Result<ObserveView, SessionError> {
        self.check_observed(observed)?;
        let policy = self.fact_policy();
        let Some((projection, context, binding, registry)) = self.ledger.parts_mut() else {
            return Err(SessionError::NoState);
        };
        let mut view = surface::observe(
            observed, projection, context, binding, policy, cap, registry,
        )
        .map_err(|error| SessionError::Delivery(error.message()))?;
        view.select_arguments = self.select_arguments(&mut view.controls, None);
        Ok(view)
    }

    fn fact_policy(&self) -> FactPolicy {
        FactPolicy {
            set: self.fact_set,
            include_fields: false,
            limits: FactLimits::default(),
        }
    }

    /// Reads one entity from the stored projection. It never touches the browser.
    pub fn read(&self, entity_id: u32) -> Result<EntityView, SessionError> {
        let projection = self.ledger.projection().ok_or(SessionError::NoState)?;
        let entity = projection
            .entity(EntityId::new(entity_id))
            .ok_or(SessionError::UnknownEntity(entity_id))?;
        Ok(self.entity_view(projection, entity, false))
    }

    /// Lists entities by region, text query, or explicit ids.
    ///
    /// This reads the stored projection. It never captures, scrolls, or clicks,
    /// and it includes text-only rows that have no action.
    pub fn entities(
        &self,
        region: Option<u32>,
        query: Option<&str>,
        ids: Option<&[u32]>,
        include_fields: bool,
        cap: usize,
    ) -> Result<EntityListView, SessionError> {
        self.entity_page(
            region,
            query,
            ids,
            include_fields,
            0..cap,
            ENTITY_PAGE_BYTES,
        )
    }

    fn select_entities(
        &self,
        region: Option<u32>,
        query: Option<&str>,
        ids: Option<&[u32]>,
    ) -> Result<Vec<&state_core::projection::Entity>, SessionError> {
        let projection = self.ledger.projection().ok_or(SessionError::NoState)?;
        let modes = usize::from(region.is_some())
            + usize::from(query.is_some())
            + usize::from(ids.is_some());
        if modes != 1 {
            return Err(SessionError::Expand(
                "entities needs exactly one of region, query, or entity_ids".to_owned(),
            ));
        }
        let selected: Vec<&state_core::projection::Entity> = if let Some(ids) = ids {
            ids.iter()
                .map(|id| {
                    projection
                        .entity(EntityId::new(*id))
                        .ok_or(SessionError::UnknownEntity(*id))
                })
                .collect::<Result<_, _>>()?
        } else if let Some(region_id) = region {
            if !projection
                .regions
                .iter()
                .any(|entry| entry.id.get() == region_id)
            {
                return Err(SessionError::Expand(format!(
                    "region {region_id} is not in the current state"
                )));
            }
            projection
                .entities
                .iter()
                .filter(|entity| entity.region.get() == region_id)
                .collect()
        } else {
            let region_names = projection
                .regions
                .iter()
                .map(|entry| (entry.id.get(), entry.name.clone().unwrap_or_default()))
                .collect();
            let needle = SearchQuery::new(query.unwrap_or_default())
                .ok_or_else(|| SessionError::Expand("query must not be empty".to_owned()))?;
            matching_entities(projection, &region_names, &needle)
        };
        Ok(selected)
    }

    pub(crate) fn entity_page(
        &self,
        region: Option<u32>,
        query: Option<&str>,
        ids: Option<&[u32]>,
        include_fields: bool,
        window: std::ops::Range<usize>,
        budget: usize,
    ) -> Result<EntityListView, SessionError> {
        let projection = self.ledger.projection().ok_or(SessionError::NoState)?;
        let selected = self.select_entities(region, query, ids)?;
        let offset = window.start;
        let cap = window.len();
        let matched = selected.len();
        if offset != 0 && offset >= matched {
            return Err(SessionError::Expand(
                "offset outside entity selection".into(),
            ));
        }
        let selected = &selected[offset..];
        let context = self.ledger.context().ok_or(SessionError::NoState)?;
        let fetch_base = if let Some(region_id) = region {
            format!("state_entities region={region_id}")
        } else if let Some(query) = query {
            format!("state_entities query={query}")
        } else {
            "state_entities entity_ids".to_owned()
        };
        let mut entities = Vec::new();
        let mut bytes = 0;
        for entity in selected.iter().take(cap) {
            let view = self.entity_view(projection, entity, include_fields);
            bytes += serde_json::to_vec(&view)
                .expect("serializable entity")
                .len();
            if bytes > budget && !entities.is_empty() {
                break;
            }
            entities.push(view);
        }
        let rendered_text = query
            .filter(|_| matched == 0)
            .and_then(|q| self.rendered_text(q, cap));
        let state_id = projection.state_id.get();
        // The ledger and its query-relevant entries also cost bytes. Fit
        // whole records only, rebuilding the omission counts after each cut.
        loop {
            let shown = entities.len();
            let oversized_entity_id = selected.first().filter(|_| shown == 0).map(|e| e.id.get());
            let end = offset + shown + usize::from(oversized_entity_id.is_some());
            let next_offset = (end < matched).then_some(end);
            let hint = if rendered_text.is_some() {
                TEXT_HINT.to_owned()
            } else if let Some(id) = oversized_entity_id {
                format!(
                    "Entity exceeds page budget; use state_read entity_id={id}. Continue with next_offset if present."
                )
            } else if let Some(next) = next_offset {
                format!(
                    "Repeat the same selection with state_id={state_id} offset={next} for {} more.",
                    matched - end
                )
            } else {
                "Use state_read entity_id=<id> for one entity's full facts.".to_owned()
            };
            let ledger = crate::surface::entity_ledger(
                context,
                selected.len(),
                query.is_some(),
                &format!("{fetch_base} state_id={state_id} offset={end}"),
                selected.get(shown).map(|e| e.id),
                oversized_entity_id,
                &entities,
            );
            let mut view = EntityListView {
                offset,
                next_offset,
                oversized_entity_id,
                rendered_text: rendered_text.clone(),
                state_id,
                region,
                query: query.map(ToOwned::to_owned),
                matched,
                shown,
                entities,
                ledger,
                hint,
            };
            if serde_json::to_vec(&view).expect("serializable page").len() <= budget {
                return Ok(view);
            }
            if view.entities.pop().is_none() {
                return Err(SessionError::Expand(
                    "entity page metadata exceeds budget; shorten query or plan".into(),
                ));
            }
            entities = view.entities;
        }
    }

    fn observed_dom(&self) -> Option<&ObservationRecord> {
        let record = self.ledger.current()?;
        (!self.ledger.capture_pending() && Self::complete_dom(record)).then_some(record)
    }

    fn complete_dom(record: &ObservationRecord) -> bool {
        use state_core::coverage::DataKind;
        !record.checkpoint_required
            && changes::observed(record)
            && record.handle.navigation_error.is_none()
            && record
                .state
                .scopes()
                .get(&record.context.scope)
                .and_then(|scope| scope.kind(DataKind::Dom))
                .is_some_and(|s| s.coverage.is_complete() && s.freshness.is_observed())
    }

    pub(crate) fn link_destinations<'a>(
        &self,
        actions: impl Iterator<Item = &'a ActionView>,
    ) -> Option<LinkEvidence> {
        use state_core::coverage::DataKind;
        let record = self.observed_dom()?;
        let layout = record
            .state
            .scopes()
            .get(&record.context.scope)?
            .kind(DataKind::Layout)?;
        if !layout.coverage.is_complete() || !layout.freshness.is_observed() {
            return None;
        }
        let doc = record.state.documents().first()?;
        let links = actions
            .filter(|a| a.role == "link")
            .filter_map(|a| record.projection.action(ActionId::new(a.id)));
        Some(LinkEvidence {
            state_id: record.handle.state_id,
            observation_id: record.handle.observation_id,
            coverage: record.context.coverage,
            destinations: state_core::content::link_destinations(doc, links)?,
        })
    }

    fn rendered_text(&self, query: &str, cap: usize) -> Option<RenderedText> {
        let record = self.ledger.current()?;
        if self.ledger.capture_pending() || record.checkpoint_required || !changes::observed(record)
        {
            return None;
        }
        let doc = record.state.documents().first()?;
        Some(RenderedText {
            observation_id: record.handle.observation_id,
            coverage: record.context.coverage,
            matches: state_core::content::search(doc, &SearchQuery::new(query)?, cap)?,
        })
    }

    /// Finds ranked target candidates by role, name, region, or action kind.
    ///
    /// This reads the stored projection. It never captures, scrolls, or clicks.
    #[allow(
        clippy::too_many_lines,
        reason = "role, region, action, name and ranking share one scan"
    )]
    pub fn find(
        &self,
        role: Option<&str>,
        name: Option<&str>,
        region: Option<u32>,
        action: Option<&str>,
        cap: usize,
    ) -> Result<FindView, SessionError> {
        let projection = self.ledger.projection().ok_or(SessionError::NoState)?;
        if role.is_none() && name.is_none() && region.is_none() && action.is_none() {
            return Err(SessionError::Expand(
                "state_find needs at least one of role, name, region, or action".to_owned(),
            ));
        }
        let query = name.and_then(SearchQuery::new);
        let action = action.map(|action| action.trim().to_lowercase());
        let mut ranked: Vec<(u8, u8, bool, usize, &state_core::projection::Entity)> = Vec::new();
        for (index, entity) in projection.entities.iter().enumerate() {
            let direct_role = role.is_some_and(|role| entity.role.eq_ignore_ascii_case(role));
            if let Some(role) = role
                && !direct_role
                && !entity_actions(projection, entity).any(|a| a.role.eq_ignore_ascii_case(role))
            {
                continue;
            }
            if let Some(region) = region
                && entity.region.get() != region
            {
                continue;
            }
            if let Some(filter) = &action
                && !entity_actions(projection, entity).any(|a| action_kind(a.kind) == *filter)
            {
                continue;
            }
            let score = match &query {
                Some(query) => match find_score(projection, entity, query) {
                    Some(score) => score,
                    None => continue,
                },
                None if entity.actions.is_empty() => 1,
                None => 0,
            };
            let visibility = match entity.facts.get("visibility").map(|fact| &fact.value) {
                Some(FactValue::Text(text)) if text.eq_ignore_ascii_case("visible") => 0,
                Some(FactValue::Text(_)) => 1,
                _ => 2,
            };
            ranked.push((score, visibility, !direct_role, index, entity));
        }
        ranked.sort_by_key(|(score, visibility, indirect, index, _)| {
            (*score, *visibility, *indirect, *index)
        });
        // A real entity of the requested role wins over a container that only
        // carries a matching action role. This keeps a page-level wrapper from
        // making every target ambiguous.
        if role.is_some() && ranked.iter().any(|(_, _, indirect, _, _)| !*indirect) {
            ranked.retain(|(_, _, indirect, _, _)| !*indirect);
        }
        let matched = ranked.len();
        let candidates = ranked
            .into_iter()
            .take(cap)
            .map(|(_, _, _, _, entity)| {
                let view = self.entity_view(projection, entity, false);
                let facts = view
                    .facts
                    .into_iter()
                    .filter(|(name, _)| {
                        matches!(
                            name.as_str(),
                            "visibility"
                                | "disabled"
                                | "value"
                                | "checked"
                                | "selected"
                                | "expanded"
                                | "aria-expanded"
                        )
                    })
                    .collect();
                FindCandidate {
                    entity: view.id,
                    region: view.region,
                    role: view.role,
                    label: view.label,
                    actions: view.actions,
                    actions_omitted: view.actions_omitted,
                    facts,
                }
            })
            .collect::<Vec<_>>();
        let shown = candidates.len();
        let hint = if matched == 0 {
            "No entity matched; use a shorter name, a role, or state_entities for text.".to_owned()
        } else if matched > shown {
            format!(
                "{} more candidates match; narrow the query or raise cap.",
                matched - shown
            )
        } else {
            "Use state_act with one candidate's action id.".to_owned()
        };
        let ids = candidates
            .iter()
            .flat_map(|c| &c.actions)
            .filter(|a| {
                a.kind == "select"
                    && action.as_deref().is_none_or(|k| k == "select")
                    && role.is_none_or(|r| a.role.eq_ignore_ascii_case(r))
                    && query
                        .as_ref()
                        .is_none_or(|q| a.name.to_lowercase().contains(q.needle()))
            })
            .map(|a| a.id)
            .collect();
        Ok(FindView {
            select_arguments: self.select_arguments(&mut [], Some(&ids)),
            state_id: projection.state_id.get(),
            matched,
            shown,
            candidates,
            hint,
        })
    }

    /// Replaces the harness checklist.
    pub fn plan_set(
        &mut self,
        items: Vec<(Option<u32>, String, String)>,
    ) -> Result<PlanView, SessionError> {
        let mut plan = Vec::with_capacity(items.len());
        for (id, text, status) in items {
            let status = PlanStatus::parse(status.trim()).ok_or_else(|| {
                SessionError::Expand(format!(
                    "unknown plan status {status}; use pending, in_progress, or done"
                ))
            })?;
            let id = id.unwrap_or(self.next_plan_id);
            self.next_plan_id = self.next_plan_id.max(id.saturating_add(1));
            if plan.iter().any(|item: &PlanItem| item.id == id) {
                return Err(SessionError::Expand(format!("duplicate plan id {id}")));
            }
            let text = text.trim().to_owned();
            if text.is_empty() {
                return Err(SessionError::Expand("plan item text is empty".to_owned()));
            }
            plan.push(PlanItem { id, text, status });
        }
        self.plan = plan;
        Ok(self.plan_view_inner())
    }

    /// Updates one checklist item.
    pub fn plan_update(&mut self, id: u32, status: &str) -> Result<PlanView, SessionError> {
        let status = PlanStatus::parse(status.trim()).ok_or_else(|| {
            SessionError::Expand(format!(
                "unknown plan status {status}; use pending, in_progress, or done"
            ))
        })?;
        let item = self
            .plan
            .iter_mut()
            .find(|item| item.id == id)
            .ok_or_else(|| SessionError::Expand(format!("unknown plan id {id}")))?;
        item.status = status;
        Ok(self.plan_view_inner())
    }

    /// Clears the checklist.
    pub fn plan_clear(&mut self) -> PlanView {
        self.plan.clear();
        self.plan_view_inner()
    }

    /// Returns the current checklist, when one exists.
    #[must_use]
    pub fn plan_view(&self) -> Option<PlanView> {
        (!self.plan.is_empty()).then(|| self.plan_view_inner())
    }

    fn plan_view_inner(&self) -> PlanView {
        let remaining = self
            .plan
            .iter()
            .filter(|item| item.status != PlanStatus::Done)
            .count();
        PlanView {
            items: self.plan.clone(),
            remaining,
            complete: remaining == 0,
        }
    }

    fn entity_view(
        &self,
        projection: &Projection,
        entity: &state_core::projection::Entity,
        include_fields: bool,
    ) -> EntityView {
        let policy = FactPolicy {
            include_fields,
            ..self.fact_policy()
        };
        let delivery = deliver_entity(projection, entity, policy);
        let facts = delivery
            .facts
            .iter()
            .map(|(name, fact)| (name.clone(), fact_json(fact)))
            .collect();
        let actions: Vec<_> = entity_actions(projection, entity)
            .take(MAX_ENTITY_ACTIONS)
            .map(action_view)
            .collect();
        let actions_omitted = entity.actions.len() - actions.len();
        EntityView {
            state_id: projection.state_id.get(),
            id: entity.id.get(),
            region: entity.region.get(),
            role: entity.role.clone(),
            label: entity.label.clone(),
            facts,
            omitted_facts: delivery.omissions,
            truncated_facts: delivery.truncated,
            actions,
            actions_omitted,
            actions_hint: if actions_omitted == 0 {
                String::new()
            } else {
                format!(
                    "{actions_omitted} more actions on this entity; use state_expand query=<text> or region={} to reach them.",
                    entity.region.get()
                )
            },
        }
    }

    /// Validates and executes one action, then captures the resulting state.
    pub fn act(&mut self, request: &ActRequest) -> Result<ActResult, SessionError> {
        self.act_with_delta(request, None)
    }

    /// Validates and executes one action, optionally returning a delta from the
    /// caller's base observation.
    pub fn act_with_delta(
        &mut self,
        request: &ActRequest,
        base_observation_id: Option<u64>,
    ) -> Result<ActResult, SessionError> {
        self.act_checked(request, base_observation_id, None, None, None, None)
    }

    pub(crate) fn act_checked(
        &mut self,
        request: &ActRequest,
        base_observation_id: Option<u64>,
        expect: Option<&Expectation>,
        wait_ms: Option<u64>,
        controlled_by: Option<u32>,
        child_label: Option<&str>,
    ) -> Result<ActResult, SessionError> {
        if child_label.is_some() && (controlled_by.is_some() || self.observed_dom().is_none()) {
            return Err(SessionError::Expand(
                "child_label needs fresh complete DOM and excludes controlled_by".into(),
            ));
        }
        let scope = controlled_by.map(|id| self.option_scope(id)).transpose()?;
        let mut transaction = ActionTransaction::pin(self, request.state_id)?;
        let outcome = transaction
            .execute(request.clone(), scope, child_label)
            .map_err(|error| match error {
                TransactionError::Prepare(ActionError::UnknownProjectedAction { action_id }) => {
                    SessionError::UnknownAction(action_id)
                }
                TransactionError::Prepare(ActionError::MissingInput {
                    action_id,
                    kind,
                    argument,
                }) => SessionError::MissingArgument {
                    action_id,
                    kind: kind.as_str(),
                    argument,
                },
                TransactionError::Prepare(other) | TransactionError::Dispatch(other) => {
                    SessionError::Action(other)
                }
            })?;

        Ok(self.finish_action(
            request.state_id,
            request.action_id,
            outcome,
            base_observation_id,
            expect,
            wait_ms,
        ))
    }

    fn finish_action(
        &mut self,
        state_id: u64,
        action_id: u32,
        outcome: Attempt,
        base_observation_id: Option<u64>,
        expect: Option<&Expectation>,
        wait_ms: Option<u64>,
    ) -> ActResult {
        if let Some(target) = self.lease.current() {
            // A non-navigating action returns at once because the document is
            // already complete. A navigation gets a bounded wait.
            let _ = self
                .adapter
                .wait(&WaitPredicate::NavigationComplete { target });
        }

        let (capture, expectation) = if let Some(expr) = expect {
            let (capture, check) = self.capture_checked(expr, Some(outcome.dispatch), wait_ms);
            (capture, Some(check))
        } else {
            (self.capture_after_action(), None)
        };
        let delta =
            base_observation_id.map(|base| delta_view(base, capture.before(), capture.after()));
        let changes = capture.changes([&outcome]);
        let item = outcome.finish(&capture);

        ActResult {
            expectation,
            action_id,
            state_id,
            dispatch: item.dispatch,
            effect: item.effect,
            detail: item.detail,
            evidence: item.evidence,
            control_changes: changes.controls,
            content_changes: changes.content,
            selection_changes: changes.selections,
            observed_value: item.observed_value,
            delta,
            next: capture.after().map(|record| record.handle.clone()),
            capture_error: capture.error,
        }
    }

    /// Executes an ordered batch against one state.
    ///
    /// Each item is prepared and validated independently. A normal failure is
    /// reported for that item and the batch continues. A possible send with an
    /// unknown outcome stops the batch; later items are `not_attempted` and are
    /// never dispatched. The final capture verifies values that are still
    /// addressable by their original node refs.
    pub fn act_batch(
        &mut self,
        state_id: u64,
        requests: &[BatchItemRequest],
    ) -> Result<BatchActResult, SessionError> {
        if requests.is_empty() {
            return Err(SessionError::Expand(
                "state_act_batch needs at least one item".to_owned(),
            ));
        }
        let mut transaction = ActionTransaction::pin(self, state_id)?;
        transaction.check_batch(requests)?;
        let mut pending = Vec::with_capacity(requests.len());
        let mut stop = false;
        for request in requests {
            if stop {
                pending.push(Pending::Rejected(Box::new(not_attempted(
                    request.action_id,
                    "not attempted after an unknown dispatch".to_owned(),
                ))));
                continue;
            }
            let outcome = transaction.execute(
                ActRequest {
                    state_id,
                    action_id: request.action_id,
                    operation: request.operation,
                    value: request.value.clone(),
                    key: request.key.clone(),
                    code: request.code.clone(),
                },
                None,
                None,
            );
            match outcome {
                Err(TransactionError::Prepare(error)) => {
                    pending.push(Pending::Rejected(Box::new(not_attempted(
                        request.action_id,
                        error.to_string(),
                    ))));
                }
                Ok(attempt) => {
                    stop = attempt.dispatch == DispatchStatus::Unknown;
                    pending.push(Pending::Dispatched(attempt));
                }
                Err(TransactionError::Dispatch(error)) => {
                    pending.push(Pending::Rejected(Box::new(BatchItemResult {
                        action_id: request.action_id,
                        attempted: true,
                        dispatch: dispatch_name(DispatchStatus::NotSent),
                        effect: effect_name(EffectStatus::Inconclusive),
                        observed_value: None,
                        evidence: None,
                        verified: false,
                        error: Some(error.to_string()),
                        detail: None,
                    })));
                }
            }
        }

        let capture = self.capture_after_action();
        let changes = capture.changes(pending.iter().filter_map(|item| match item {
            Pending::Dispatched(attempt) => Some(attempt),
            Pending::Rejected(_) => None,
        }));
        let items: Vec<_> = pending
            .into_iter()
            .map(|item| match item {
                Pending::Dispatched(attempt) => attempt.finish(&capture),
                Pending::Rejected(item) => *item,
            })
            .collect();
        let status = batch_status(&items);
        Ok(BatchActResult {
            state_id,
            status,
            items,
            control_changes: changes.controls,
            content_changes: changes.content,
            selection_changes: changes.selections,
            next: capture.after().map(|record| record.handle.clone()),
            capture_error: capture.error,
        })
    }

    fn page_target(&mut self) -> Result<TargetId, SessionError> {
        let target = self.lease.page_target(&mut *self.adapter)?;
        self.capture.set_target(Some(target));
        Ok(target)
    }
}

pub(crate) fn select_page_target(
    targets: &[TargetInfo],
    selector: Option<&str>,
) -> Result<TargetId, SessionError> {
    if let Some(selector) = selector {
        return targets
            .iter()
            .find(|target| target.kind == TargetKind::Page && target.url.contains(selector))
            .map(|target| target.target)
            .ok_or_else(|| {
                let urls = targets
                    .iter()
                    .filter(|target| target.kind == TargetKind::Page)
                    .map(|target| target.url.as_str())
                    .collect::<Vec<_>>()
                    .join(" | ");
                SessionError::TargetSelection(format!(
                    "{TARGET_URL_ENV} {selector:?} matched no page target; pages: {urls}"
                ))
            });
    }
    targets
        .iter()
        .find(|target| target.kind == TargetKind::Page)
        .map(|target| target.target)
        .ok_or(SessionError::NoPageTarget)
}

// The ledger holds dense, projector-built action lists. Verify the ID and
// owner before using a slot, even if a future projector changes the order.
fn entity_actions<'a>(
    projection: &'a Projection,
    entity: &'a state_core::projection::Entity,
) -> impl Iterator<Item = &'a ProjectedAction> {
    entity.actions.iter().filter_map(move |&id| {
        projection
            .actions
            .get(id.get() as usize)
            .filter(|a| a.id == id)
            .or_else(|| projection.action(id))
            .filter(|a| a.entity == entity.id)
    })
}

fn find_score(
    projection: &Projection,
    entity: &state_core::projection::Entity,
    query: &SearchQuery,
) -> Option<u8> {
    // Entity facts contribute the same score for every child action.
    let mut best = search_entity(entity, None, query, SearchScope::Target).map(|hit| hit.score);
    for action in entity_actions(projection, entity) {
        if let Some(hit) = search_action(action, None, None, query, SearchScope::Target) {
            best = Some(best.map_or(hit.score, |current| current.min(hit.score)));
        }
    }
    best
}

fn matching_entities<'a>(
    projection: &'a Projection,
    region_names: &std::collections::BTreeMap<u32, String>,
    query: &SearchQuery,
) -> Vec<&'a state_core::projection::Entity> {
    let heading_matches: BTreeSet<_> = projection
        .actions
        .iter()
        .filter(|action| query.matches_heading(action))
        .map(|action| action.entity)
        .collect();
    projection
        .entities
        .iter()
        .filter(|entity| {
            let region = region_names.get(&entity.region.get()).map(String::as_str);
            heading_matches.contains(&entity.id)
                || search_entity(entity, region, query, SearchScope::Text).is_some()
        })
        .collect()
}

#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Debug)]
struct EpochKey {
    connection: ConnectionEpoch,
    documents: Vec<(TargetId, FrameId, DocumentEpoch)>,
}

fn epoch_key(state: &CanonicalState) -> EpochKey {
    EpochKey {
        connection: state.connection_epoch(),
        documents: state
            .documents()
            .iter()
            .map(|doc| (doc.target(), doc.frame(), doc.document_epoch()))
            .collect(),
    }
}

fn delta_view(
    base: u64,
    before: Option<&ObservationRecord>,
    after: Option<&ObservationRecord>,
) -> DeltaView {
    let mut view = DeltaView {
        changes: None,
        base_observation_id: base,
        to_observation_id: after.map_or(0, |record| record.handle.observation_id),
        from_state_id: before.map_or(0, |record| record.handle.state_id),
        to_state_id: after.map_or(0, |record| record.handle.state_id),
        patch: None,
        checkpoint_required: false,
        reason: None,
    };
    let Some((before, after)) = before.zip(after) else {
        view.checkpoint_required = true;
        view.reason = Some("base or capture is unavailable".to_owned());
        return view;
    };
    let previous = &before.projection;
    let next = &after.projection;
    let context = &after.context;
    let old_observation = before.context.observation_id;
    if base == before.handle.observation_id && changes::comparable(before, after) {
        view.changes = Some(ChangeSummary::compare(before, after));
    }
    let to_observation = context.observation_id;
    let basis = DeltaBasis {
        base: ObservationId::new(base),
        held: old_observation,
        held_state: previous.state_id,
        patch_from_state: previous.state_id,
        patch_to_state: next.state_id,
        projection_state: next.state_id,
        epochs_match: epoch_key(&before.state) == epoch_key(&after.state),
        coverage_complete: before.context.coverage.is_complete() && context.coverage.is_complete(),
        freshness_observed: before.context.freshness.is_observed()
            && context.freshness.is_observed(),
    };
    if let Some(reason) = delta_checkpoint_reason(basis) {
        view.checkpoint_required = true;
        view.reason = Some(reason.description().to_owned());
        return view;
    }
    if after.checkpoint_required {
        view.checkpoint_required = true;
        view.reason = Some("capture requires resynchronization".to_owned());
        return view;
    }
    if view.changes.is_none() {
        view.checkpoint_required = true;
        view.reason = Some("observation pair is not comparable".into());
        return view;
    }
    let mut patch = patch_diff(previous, next, old_observation, to_observation);
    patch.scope.clone_from(&context.scope);
    let full_bytes =
        serde_json::to_vec(&full_view_records(next)).map_or(usize::MAX, |bytes| bytes.len());
    if patch.serialized_cost() >= full_bytes {
        view.checkpoint_required = true;
        view.reason = Some("patch is not smaller than the full observation".to_owned());
        return view;
    }
    view.patch = Some(patch);
    view
}

fn wait_condition(request: &WaitRequest<'_>) -> Result<(String, Option<String>), SessionError> {
    let mut clauses = Vec::new();
    let mut descriptions = Vec::new();
    if let Some(text) = request.text {
        if text.trim().is_empty() {
            return Err(SessionError::Expand(
                "wait text must not be empty".to_owned(),
            ));
        }
        let encoded = serde_json::to_string(text).unwrap_or_else(|_| "\"\"".to_owned());
        if request.text_disappears {
            clauses.push(format!(
                "document.body && !document.body.innerText.includes({encoded})"
            ));
            descriptions.push(format!("text {text:?} disappears"));
        } else {
            clauses.push(format!(
                "document.body && document.body.innerText.includes({encoded})"
            ));
            descriptions.push(format!("text {text:?} appears"));
        }
    }
    if let Some(url) = request.url {
        if url.trim().is_empty() {
            return Err(SessionError::Expand(
                "wait url must not be empty".to_owned(),
            ));
        }
        let encoded = serde_json::to_string(url).unwrap_or_else(|_| "\"\"".to_owned());
        match request.url_match {
            UrlMatch::Contains => {
                clauses.push(format!("location.href.includes({encoded})"));
                descriptions.push(format!("url contains {url:?}"));
            }
            UrlMatch::Regex => {
                clauses.push(format!("new RegExp({encoded}).test(location.href)"));
                descriptions.push(format!("url matches /{url}/"));
            }
        }
    }
    if clauses.is_empty() && !request.settle {
        return Err(SessionError::Expand(
            "state_wait needs text, url, or settle".to_owned(),
        ));
    }
    let description = if descriptions.is_empty() {
        "settle".to_owned()
    } else {
        descriptions.join(" and ")
    };
    Ok((
        description,
        (!clauses.is_empty()).then(|| clauses.join(" && ")),
    ))
}

fn wait_result(
    status: &str,
    condition: Option<String>,
    evidence: Option<String>,
    detail: Option<String>,
    observed: ObservedState,
) -> WaitResult {
    WaitResult {
        expectation: None,
        state_id: observed.state_id,
        observation_id: observed.observation_id,
        status: status.to_owned(),
        condition,
        evidence,
        detail,
        next: Some(observed),
    }
}

fn not_attempted(action_id: u32, error: String) -> BatchItemResult {
    BatchItemResult {
        action_id,
        attempted: false,
        dispatch: dispatch_name(DispatchStatus::NotSent),
        effect: effect_name(EffectStatus::Inconclusive),
        observed_value: None,
        evidence: None,
        verified: false,
        error: Some(error),
        detail: None,
    }
}

fn batch_status(items: &[BatchItemResult]) -> String {
    if items.iter().any(|item| item.dispatch == "unknown") {
        return "unknown".to_owned();
    }
    if items.iter().all(|item| item.verified) {
        return "complete".to_owned();
    }
    if items.iter().any(|item| item.verified) {
        return "partial".to_owned();
    }
    "failed".to_owned()
}

pub(crate) fn action_view(action: &ProjectedAction) -> ActionView {
    ActionView {
        id: action.id.get(),
        entity: action.entity.get(),
        kind: action_kind(action.kind),
        requires: action.kind.required_input(),
        role: action.role.clone(),
        name: action.name.clone(),
        heading: action.heading.clone(),
    }
}

fn fact_json(value: &FactValue) -> Value {
    serde_json::to_value(value).unwrap_or(Value::Null)
}

fn action_kind(kind: ProjectionActionKind) -> String {
    kind.as_str().to_owned()
}

fn request_id(request: &ActRequest) -> String {
    let mut id = format!(
        "tool:{:?}:{}:{}",
        request.operation.canonical(),
        request.state_id,
        request.action_id
    );
    for argument in [&request.value, &request.key, &request.code] {
        match argument {
            Some(value) => {
                id.push(':');
                id.push_str(&value.len().to_string());
                id.push(':');
                id.push_str(value);
            }
            None => id.push_str(":-"),
        }
    }
    id
}

fn dispatch_name(status: DispatchStatus) -> String {
    match status {
        DispatchStatus::NotSent => "not_sent",
        DispatchStatus::Sent => "sent",
        DispatchStatus::Acknowledged => "acknowledged",
        DispatchStatus::Unknown => "unknown",
    }
    .to_owned()
}

fn effect_name(status: EffectStatus) -> String {
    match status {
        EffectStatus::Satisfied => "satisfied",
        EffectStatus::Unsatisfied => "unsatisfied",
        EffectStatus::Timeout => "timeout",
        EffectStatus::Inconclusive => "inconclusive",
    }
    .to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn target(id: u64, kind: TargetKind, url: &str) -> TargetInfo {
        TargetInfo {
            target: TargetId::new(id),
            kind,
            url: url.to_owned(),
            title: String::new(),
        }
    }

    #[test]
    fn selects_the_first_page_target_without_a_selector() {
        let targets = [
            target(1, TargetKind::Iframe, "https://example.com/frame"),
            target(2, TargetKind::Page, "https://example.com/one"),
            target(3, TargetKind::Page, "https://example.com/two"),
        ];
        assert_eq!(
            select_page_target(&targets, None).expect("page target"),
            TargetId::new(2)
        );
    }

    #[test]
    fn selects_a_page_target_by_url_substring() {
        let targets = [
            target(1, TargetKind::Iframe, "https://example.com/other"),
            target(2, TargetKind::Page, "https://example.com/one"),
            target(3, TargetKind::Page, "https://example.com/two"),
        ];
        assert_eq!(
            select_page_target(&targets, Some("two")).expect("selected target"),
            TargetId::new(3)
        );
    }

    #[test]
    fn rejects_a_selector_that_matches_no_page() {
        let targets = [
            target(1, TargetKind::Page, "https://example.com/one"),
            target(2, TargetKind::Page, "https://example.com/two"),
        ];
        let error = select_page_target(&targets, Some("missing")).expect_err("must not fall back");
        let message = error.to_string();
        assert!(message.contains("matched no page target"), "{message}");
        assert!(message.contains("https://example.com/one"), "{message}");
    }

    #[test]
    fn rejects_an_empty_target_list() {
        let error = select_page_target(&[], None).expect_err("no target");
        assert!(matches!(error, SessionError::NoPageTarget));
    }

    #[test]
    fn request_id_changes_when_the_input_changes() {
        let base = ActRequest {
            operation: ActionOperation::Default,
            state_id: 1,
            action_id: 2,
            value: Some("Tokyo".to_owned()),
            key: None,
            code: None,
        };
        let same = ActRequest {
            value: Some("Tokyo".to_owned()),
            ..base.clone()
        };
        let different = ActRequest {
            value: Some("Osaka".to_owned()),
            ..base.clone()
        };
        assert_eq!(request_id(&base), request_id(&same));
        assert_ne!(request_id(&base), request_id(&different));
        let insertion = ActRequest {
            operation: ActionOperation::Type,
            ..base.clone()
        };
        assert_ne!(request_id(&base), request_id(&insertion));
    }

    fn batch_item(dispatch: &str, verified: bool) -> BatchItemResult {
        BatchItemResult {
            action_id: 1,
            attempted: true,
            dispatch: dispatch.to_owned(),
            effect: "inconclusive".to_owned(),
            observed_value: None,
            evidence: None,
            verified,
            error: None,
            detail: None,
        }
    }

    #[test]
    fn batch_status_is_conservative() {
        assert_eq!(
            batch_status(&[
                batch_item("acknowledged", true),
                batch_item("acknowledged", true)
            ]),
            "complete"
        );
        assert_eq!(
            batch_status(&[
                batch_item("acknowledged", true),
                batch_item("acknowledged", false)
            ]),
            "partial"
        );
        assert_eq!(
            batch_status(&[batch_item("not_sent", false), batch_item("not_sent", false)]),
            "failed"
        );
        assert_eq!(
            batch_status(&[batch_item("unknown", true), batch_item("not_sent", false)]),
            "unknown"
        );
    }

    #[test]
    fn rejects_a_selector_that_only_matches_an_iframe() {
        let targets = [target(1, TargetKind::Iframe, "https://example.com/frame")];
        let error = select_page_target(&targets, Some("frame")).expect_err("no page target");
        assert!(matches!(error, SessionError::TargetSelection(_)));
    }
}
