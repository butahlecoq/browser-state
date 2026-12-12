//! One browser session behind the MCP bridge.
//!
//! The session owns the adapter, the capture path, and the executor. Tools can
//! only read the projected state and act through an opaque action id. No tool
//! exposes a selector, a raw CDP method, or an unvalidated node.

use std::collections::BTreeSet;
use std::time::{Duration, Instant};

use adapter_api::{
    BrowserAdapter, DispatchRequest, EvalWorld, Input, TargetInfo, TargetKind, WaitOutcome,
    WaitPredicate,
};
use adapter_cdp::CdpAdapter;
use adapter_cdp::cdp::TARGET_URL_ENV;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use state_core::api::{ReadBinding, ReadContext, ReadRegistry, full_view_records};
use state_core::coverage::{Coverage, Freshness, ScopeId};
use state_core::delivery::{FactLimits, FactPolicy, deliver_entity_facts, searchable_fact};
use state_core::ids::{ConnectionEpoch, DocumentEpoch, ObservationId, TargetId};
use state_core::patch::{Patch, diff as patch_diff};
use state_core::projection::{
    ActionId, EntityId, FactSet, FactValue, ProjectedAction, Projection, ProjectionActionKind,
    SemanticProjector, control_delta,
};
use state_core::state::CanonicalState;
use state_engine::action::{
    ActionError, ActionInput, ActionOperation, DispatchStatus, EffectStatus, Executor,
    prepare_action,
};
use state_engine::session::CaptureSession;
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
    #[error("state {0} is not the current state")]
    UnknownState(u64),
    /// The handle belongs to an older delivered observation.
    #[error("observation {0} is not the current observation")]
    StaleObservation(u64),
    /// The action id is not in the current projection.
    #[error("action {0} is not in the current state")]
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
    /// Accessible role.
    pub role: String,
    /// Accessible name.
    pub name: String,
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

/// A bounded list of entities from the stored state.
#[derive(Clone, PartialEq, Eq, Debug, Serialize)]
pub struct EntityListView {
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

/// One semantic target predicate in a QA plan.
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
pub struct PlanTarget {
    /// Accessible role filter.
    pub role: Option<String>,
    /// Visible name filter.
    pub name: Option<String>,
    /// Region filter.
    pub region: Option<u32>,
    /// Action kind filter and the action to execute (click, fill, select, press).
    pub action: Option<String>,
}

/// One step in a QA plan.
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
pub struct PlanStep {
    /// Navigate to a URL instead of acting on a target.
    pub navigate: Option<String>,
    /// Semantic target for an action step.
    pub target: Option<PlanTarget>,
    /// Value for fill or select.
    pub value: Option<String>,
    /// Key for press.
    pub key: Option<String>,
    /// Physical code for press.
    pub code: Option<String>,
    /// Expected text, checked informationally after the step.
    pub expected: Option<String>,
    /// Maximum wait for the expected text after an action, in milliseconds.
    #[serde(default)]
    pub wait_ms: Option<u64>,
    /// Skip the step when the expected text is already present.
    #[serde(default)]
    pub skip_if_expected: bool,
}

/// One executed or stopped plan step.
#[derive(Clone, PartialEq, Eq, Debug, Serialize)]
pub struct PlanStepReport {
    /// Zero-based step index.
    pub index: usize,
    /// completed, skipped, or stopped.
    pub status: String,
    /// Resolved action id, when one ran.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub action_id: Option<u32>,
    /// Resolved entity, when one ran.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub entity: Option<u32>,
    /// Dispatch axis, when one ran.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dispatch: Option<String>,
    /// Effect axis, when one ran.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub effect: Option<String>,
    /// Compact observed change, when one ran.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    /// Informational expected-text result, when expected was set.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expected_observed: Option<bool>,
    /// URL after the step.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    /// Why the plan stopped, when it did.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

/// The result of one plan run.
#[derive(Clone, PartialEq, Eq, Debug, Serialize)]
pub struct PlanRun {
    /// Steps reported as completed or skipped.
    pub completed: usize,
    /// Steps in the plan.
    pub total: usize,
    /// Per-step reports.
    pub steps: Vec<PlanStepReport>,
    /// Why the plan stopped, when it did.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stopped_reason: Option<String>,
    /// Candidates that made a step ambiguous, when that stopped the plan.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub candidates: Vec<FindCandidate>,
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
    /// Action that was attempted.
    pub action_id: u32,
    /// State the action was validated against.
    pub state_id: u64,
    /// Dispatch axis.
    pub dispatch: String,
    /// Effect axis.
    pub effect: String,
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
    /// State the wait ended on.
    pub state_id: u64,
    /// Observation delivered with the result.
    pub observation_id: u64,
    /// `satisfied`, `timeout`, `settled`, `already_settled`, `navigation`, or
    /// `scope_unknown`.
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
    /// Pinned next state, when capture succeeded.
    #[serde(skip)]
    pub next: Option<ObservedState>,
    /// Capture failure after a dispatched batch. The actions may have happened.
    pub capture_error: Option<String>,
}

/// Owns the browser, the capture session, and the executor for one bridge.
pub struct BrowserSession {
    adapter: Box<dyn BrowserAdapter>,
    capture: CaptureSession,
    executor: Executor,
    target: Option<TargetId>,
    state: Option<CanonicalState>,
    projection: Option<Projection>,
    fact_set: FactSet,
    next_observation: u64,
    last_context: Option<ReadContext>,
    last_binding: Option<ReadBinding>,
    last_dirty: Vec<String>,
    registry: ReadRegistry,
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
            target: None,
            state: None,
            projection: None,
            fact_set: FactSet::Full,
            next_observation: 1,
            last_context: None,
            last_binding: None,
            last_dirty: Vec::new(),
            registry: ReadRegistry::new(64),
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
        self.target = Some(target);
        let mut observed = self.observe_state()?;
        if !outcome.satisfied {
            observed.navigation_error = Some("navigation did not complete".to_owned());
        }
        Ok(observed)
    }

    /// Captures the current page and returns a pinned handle.
    pub fn observe_state(&mut self) -> Result<ObservedState, SessionError> {
        self.page_target()?;
        let observed = self.capture.observe_best_effort(&mut *self.adapter)?;
        let projection = SemanticProjector::flat(&observed.state);
        let dirty = observed
            .outcome
            .dirty_scopes
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>();
        let observation_id = ObservationId::new(self.next_observation);
        self.next_observation = self.next_observation.saturating_add(1);
        let scope = capture_scope(&observed.state);
        let context = read_context(&observed.state, &projection, observation_id, scope.clone());
        let binding = read_binding(&projection, scope);
        let handle = handle_for(&observed.state, &projection, observation_id, dirty.clone());
        self.state = Some(observed.state);
        self.projection = Some(projection);
        self.last_context = Some(context);
        self.last_binding = Some(binding);
        self.last_dirty = dirty;
        Ok(handle)
    }

    /// Captures the current page and optionally returns a delta from a base.
    pub fn observe_with_delta(
        &mut self,
        base_observation_id: Option<u64>,
    ) -> Result<(ObservedState, Option<DeltaView>), SessionError> {
        let previous_projection = self.projection.clone();
        let previous_observation = self
            .last_context
            .as_ref()
            .map(|context| context.observation_id);
        let previous_epochs = self.state.as_ref().map(epoch_key);
        let observed = self.observe_state()?;
        let next_epochs = self.state.as_ref().map(epoch_key);
        let to_observation = self
            .last_context
            .as_ref()
            .map(|context| context.observation_id);
        let delta = base_observation_id.map(|base| {
            delta_view(
                base,
                previous_observation,
                previous_epochs.as_ref(),
                previous_projection.as_ref(),
                self.projection.as_ref(),
                next_epochs.as_ref(),
                to_observation,
                self.last_context.as_ref(),
            )
        });
        Ok((observed, delta))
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
        let projection = self.projection.as_ref().ok_or(SessionError::NoState)?;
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
            .last_context
            .as_ref()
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
        if let Some(epoch) = self.state.as_ref().map(epoch_key)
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
        if !network.satisfied {
            return Ok(wait_result(
                "timeout",
                Some(condition),
                network.last_value,
                Some("network did not become quiet".to_owned()),
                current,
            ));
        }
        current = self.observe_state()?;
        let Some(epoch) = self.state.as_ref().map(epoch_key) else {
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
            let Some(sample_epoch) = self.state.as_ref().map(epoch_key) else {
                return Ok(wait_result(
                    "scope_unknown",
                    Some(condition),
                    None,
                    Some("no captured state".to_owned()),
                    current,
                ));
            };
            let context_ok = self.last_context.as_ref().is_some_and(|context| {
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
                .projection
                .as_ref()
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
            let next_epoch = self.state.as_ref().map(epoch_key);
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
                .projection
                .as_ref()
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
        let state = self.state.as_ref().ok_or(SessionError::NoState)?;
        let projection = self.projection.as_ref().ok_or(SessionError::NoState)?;
        let observation_id = self
            .last_context
            .as_ref()
            .ok_or(SessionError::NoState)?
            .observation_id;
        Ok(handle_for(
            state,
            projection,
            observation_id,
            self.last_dirty.clone(),
        ))
    }

    /// Renders the full compatibility snapshot for a pinned handle.
    pub fn full_view(
        &self,
        observed: &ObservedState,
        cap: usize,
    ) -> Result<SnapshotView, SessionError> {
        self.check_observed(observed)?;
        let projection = self.projection.as_ref().ok_or(SessionError::NoState)?;
        Ok(surface::full(observed, projection, cap))
    }

    fn check_observed(&self, observed: &ObservedState) -> Result<(), SessionError> {
        let projection = self.projection.as_ref().ok_or(SessionError::NoState)?;
        let context = self.last_context.as_ref().ok_or(SessionError::NoState)?;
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
        let projection = self.projection.as_ref().ok_or(SessionError::NoState)?;
        if projection.state_id.get() != state_id {
            return Err(SessionError::UnknownState(state_id));
        }
        let state = self.state.as_ref().ok_or(SessionError::NoState)?;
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
        let projection = self.projection.as_ref().ok_or(SessionError::NoState)?;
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
        let projection = self.projection.as_ref().ok_or(SessionError::NoState)?;
        let context = self.last_context.as_ref().ok_or(SessionError::NoState)?;
        let binding = self.last_binding.as_ref().ok_or(SessionError::NoState)?;
        let mut view = surface::expand(
            projection,
            context,
            binding,
            self.fact_policy(),
            surface::ExpandRequest {
                region,
                query,
                cursor,
                cap,
            },
            &mut self.registry,
        )
        .map_err(|error| SessionError::Delivery(error.message()))?;
        if let Some(query) = query {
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
        let projection = self.projection.as_ref().ok_or(SessionError::NoState)?;
        let context = self.last_context.as_ref().ok_or(SessionError::NoState)?;
        let binding = self.last_binding.as_ref().ok_or(SessionError::NoState)?;
        surface::observe(
            observed,
            projection,
            context,
            binding,
            self.fact_policy(),
            cap,
            &mut self.registry,
        )
        .map_err(|error| SessionError::Delivery(error.message()))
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
        let projection = self.projection.as_ref().ok_or(SessionError::NoState)?;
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
        let projection = self.projection.as_ref().ok_or(SessionError::NoState)?;
        let modes = usize::from(region.is_some())
            + usize::from(query.is_some())
            + usize::from(ids.is_some());
        if modes != 1 {
            return Err(SessionError::Expand(
                "entities needs exactly one of region, query, or entity_ids".to_owned(),
            ));
        }
        let region_names = projection
            .regions
            .iter()
            .map(|entry| (entry.id.get(), entry.name.clone().unwrap_or_default()))
            .collect::<std::collections::BTreeMap<_, _>>();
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
            let needle = query.unwrap_or_default().trim().to_lowercase();
            if needle.is_empty() {
                return Err(SessionError::Expand("query must not be empty".to_owned()));
            }
            projection
                .entities
                .iter()
                .filter(|entity| entity_matches(entity, &region_names, &needle))
                .collect()
        };
        let matched = selected.len();
        let mut omitted_ids = Vec::new();
        let mut entities = Vec::new();
        for (index, entity) in selected.into_iter().enumerate() {
            if index < cap {
                entities.push(self.entity_view(projection, entity, include_fields));
            } else {
                omitted_ids.push(entity.id);
            }
        }
        let shown = entities.len();
        let context = self.last_context.as_ref().ok_or(SessionError::NoState)?;
        let fetch_base = if let Some(region_id) = region {
            format!("state_entities region={region_id}")
        } else if let Some(query) = query {
            format!("state_entities query={query}")
        } else {
            "state_entities entity_ids".to_owned()
        };
        let ledger = crate::surface::entity_ledger(
            context,
            matched,
            shown,
            query,
            cap,
            &fetch_base,
            &omitted_ids,
            &entities,
        );
        let hint = if matched > cap {
            format!(
                "{} more entities match; narrow the query, choose a smaller region, or raise cap.",
                matched - cap
            )
        } else {
            "Use state_read entity_id=<id> for one entity's full facts.".to_owned()
        };
        Ok(EntityListView {
            state_id: projection.state_id.get(),
            region,
            query: query.map(ToOwned::to_owned),
            matched,
            shown,
            entities,
            ledger,
            hint,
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
        let projection = self.projection.as_ref().ok_or(SessionError::NoState)?;
        if role.is_none() && name.is_none() && region.is_none() && action.is_none() {
            return Err(SessionError::Expand(
                "state_find needs at least one of role, name, region, or action".to_owned(),
            ));
        }
        let needle = name
            .map(|name| name.trim().to_lowercase())
            .filter(|name| !name.is_empty());
        let action = action.map(|action| action.trim().to_lowercase());
        let mut ranked: Vec<(u8, u8, bool, usize, &state_core::projection::Entity)> = Vec::new();
        for (index, entity) in projection.entities.iter().enumerate() {
            let direct_role = role.is_some_and(|role| entity.role.eq_ignore_ascii_case(role));
            if let Some(role) = role
                && !direct_role
                && !entity.actions.iter().any(|id| {
                    projection
                        .action(*id)
                        .is_some_and(|action| action.role.eq_ignore_ascii_case(role))
                })
            {
                continue;
            }
            if let Some(region) = region
                && entity.region.get() != region
            {
                continue;
            }
            if let Some(filter) = &action
                && !entity.actions.iter().any(|id| {
                    projection
                        .action(*id)
                        .is_some_and(|candidate| action_kind(candidate.kind) == *filter)
                })
            {
                continue;
            }
            let score = match &needle {
                Some(needle) => match find_score(projection, entity, needle) {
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
        Ok(FindView {
            state_id: projection.state_id.get(),
            matched,
            shown,
            candidates,
            hint,
        })
    }

    /// Whether the current page contains the expected text.
    ///
    /// This is an informational step check over the stored projection; it does
    /// not capture, click, or mutate anything.
    #[must_use]
    pub fn page_matches(&self, needle: &str) -> bool {
        let needle = needle.trim().to_lowercase();
        if needle.is_empty() {
            return false;
        }
        if let Some(state) = self.state.as_ref()
            && state.documents().iter().any(|document| {
                document.url().to_lowercase().contains(&needle)
                    || document.title().to_lowercase().contains(&needle)
            })
        {
            return true;
        }
        self.projection.as_ref().is_some_and(|projection| {
            projection.entities.iter().any(|entity| {
                entity
                    .label
                    .as_deref()
                    .is_some_and(|label| label.to_lowercase().contains(&needle))
                    || entity.facts.values().any(|fact| {
                        matches!(&fact.value, FactValue::Text(text)
                            if text.to_lowercase().contains(&needle))
                    })
            })
        })
    }

    /// Executes a known QA plan of semantic steps.
    ///
    /// Each action step resolves its target with [`Self::find`] and stops on a
    /// missing or ambiguous target instead of guessing. Expected text is an
    /// informational check; it never turns an action into a hard assertion.
    #[allow(
        clippy::too_many_lines,
        reason = "plan steps share one sequential state transition loop"
    )]
    pub fn run_plan(&mut self, steps: &[PlanStep]) -> PlanRun {
        let total = steps.len();
        let mut reports = Vec::new();
        let mut stopped_reason = None;
        let mut candidates = Vec::new();
        for (index, step) in steps.iter().enumerate() {
            if let Some(expected) = &step.expected
                && step.skip_if_expected
                && self.page_matches(expected)
            {
                let mut report = self.plan_report(index, "skipped", None, None, None);
                report.expected_observed = Some(true);
                reports.push(report);
                continue;
            }
            if let Some(url) = &step.navigate {
                match self.navigate_state(url) {
                    Ok(_) => {
                        let observed = step
                            .expected
                            .as_ref()
                            .map(|expected| self.page_matches(expected));
                        let mut report = self.plan_report(index, "completed", None, None, None);
                        report.expected_observed = observed;
                        reports.push(report);
                    }
                    Err(error) => {
                        stopped_reason = Some(format!("step {index} navigation failed: {error}"));
                        reports.push(self.plan_report(
                            index,
                            "stopped",
                            None,
                            None,
                            stopped_reason.clone(),
                        ));
                        break;
                    }
                }
                continue;
            }
            let Some(target) = &step.target else {
                stopped_reason = Some(format!("step {index} has neither navigate nor target"));
                break;
            };
            let view = match self.find(
                target.role.as_deref(),
                target.name.as_deref(),
                target.region,
                target.action.as_deref(),
                8,
            ) {
                Ok(view) => view,
                Err(error) => {
                    stopped_reason = Some(format!("step {index} resolve failed: {error}"));
                    break;
                }
            };
            if view.matched != 1 {
                stopped_reason = Some(if view.matched == 0 {
                    format!("step {index} matched no target")
                } else {
                    format!("step {index} matched {} targets; narrow it", view.matched)
                });
                candidates.clone_from(&view.candidates);
                reports.push(self.plan_report(
                    index,
                    "stopped",
                    None,
                    None,
                    stopped_reason.clone(),
                ));
                break;
            }
            let candidate = &view.candidates[0];
            let action = plan_action(candidate, target);
            let Some(action) = action else {
                stopped_reason = Some(format!("step {index} target has no action"));
                break;
            };
            let operation = if action.kind == "press" {
                ActionOperation::Press
            } else {
                ActionOperation::Default
            };
            let state_id = self
                .projection
                .as_ref()
                .map_or(0, |projection| projection.state_id.get());
            let request = ActRequest {
                operation,
                state_id,
                action_id: action.id,
                value: step.value.clone(),
                key: step.key.clone(),
                code: step.code.clone(),
            };
            match self.act_with_delta(&request, None) {
                Ok(result) => {
                    // A click can start a navigation after the action's own
                    // wait. Settle once so the next step resolves on the new
                    // document; a settle failure is not a step failure.
                    let _ = self.wait_for(&WaitRequest {
                        text: None,
                        text_disappears: false,
                        url: None,
                        url_match: UrlMatch::Contains,
                        settle: true,
                        timeout_ms: 2_000,
                    });
                    let expected_observed = match &step.expected {
                        None => None,
                        Some(expected) => {
                            let budget = step.wait_ms.unwrap_or(6_000);
                            let deadline = Instant::now() + Duration::from_millis(budget);
                            let mut observed = self.page_matches(expected);
                            while !observed {
                                let remaining = deadline.saturating_duration_since(Instant::now());
                                if remaining.is_zero() {
                                    break;
                                }
                                let slice = remaining.as_millis().clamp(1, 250) as u64;
                                let _ = self.wait_for(&WaitRequest {
                                    text: Some(expected.as_str()),
                                    text_disappears: false,
                                    url: None,
                                    url_match: UrlMatch::Contains,
                                    settle: false,
                                    timeout_ms: slice,
                                });
                                observed = self.page_matches(expected);
                            }
                            Some(observed)
                        }
                    };
                    let mut report = self.plan_report(
                        index,
                        "completed",
                        Some(action.id),
                        Some(candidate.entity),
                        None,
                    );
                    report.dispatch = Some(result.dispatch);
                    report.effect = Some(result.effect);
                    report.detail = result.detail;
                    report.expected_observed = expected_observed;
                    reports.push(report);
                }
                Err(error) => {
                    stopped_reason = Some(format!("step {index} action failed: {error}"));
                    reports.push(self.plan_report(
                        index,
                        "stopped",
                        Some(action.id),
                        Some(candidate.entity),
                        stopped_reason.clone(),
                    ));
                    break;
                }
            }
        }
        let completed = reports
            .iter()
            .filter(|report| report.status != "stopped")
            .count();
        PlanRun {
            completed,
            total,
            steps: reports,
            stopped_reason,
            candidates,
        }
    }

    fn plan_report(
        &self,
        index: usize,
        status: &str,
        action_id: Option<u32>,
        entity: Option<u32>,
        reason: Option<String>,
    ) -> PlanStepReport {
        PlanStepReport {
            index,
            status: status.to_owned(),
            action_id,
            entity,
            dispatch: None,
            effect: None,
            detail: None,
            expected_observed: None,
            url: self.current_url(),
            reason,
        }
    }

    fn current_url(&self) -> Option<String> {
        self.state.as_ref().and_then(|state| {
            state
                .documents()
                .first()
                .map(|document| document.url().to_owned())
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
        let delivery = deliver_entity_facts(projection, entity, policy);
        let facts = delivery
            .facts
            .iter()
            .map(|(name, fact)| (name.clone(), fact_json(fact)))
            .collect();
        let (actions, actions_omitted) = actions_for(projection, entity.id, MAX_ENTITY_ACTIONS);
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
    #[allow(
        clippy::too_many_lines,
        reason = "prepare, dispatch, capture, delta and effect share one pinned transaction"
    )]
    pub fn act_with_delta(
        &mut self,
        request: &ActRequest,
        base_observation_id: Option<u64>,
    ) -> Result<ActResult, SessionError> {
        let previous_projection = self.projection.clone();
        let previous_observation = self
            .last_context
            .as_ref()
            .map(|context| context.observation_id);
        let previous_epochs = self.state.as_ref().map(epoch_key);
        let previous_url = self.state.as_ref().and_then(|state| {
            state
                .documents()
                .first()
                .map(|document| document.url().to_owned())
        });
        let prepared = {
            let projection = self.projection.as_ref().ok_or(SessionError::NoState)?;
            if projection.state_id.get() != request.state_id {
                return Err(SessionError::UnknownState(request.state_id));
            }
            projection
                .action(ActionId::new(request.action_id))
                .ok_or(SessionError::UnknownAction(request.action_id))?;
            prepare_action(
                projection,
                request.action_id,
                ActionInput {
                    operation: request.operation,
                    value: request.value.clone(),
                    key: request.key.clone(),
                    code: request.code.clone(),
                },
            )
            .map_err(|error| match error {
                ActionError::MissingInput {
                    action_id,
                    kind,
                    argument,
                } => SessionError::MissingArgument {
                    action_id,
                    kind: kind.as_str(),
                    argument,
                },
                other => SessionError::Action(other),
            })?
        };

        // A retry of the same action against the same state reaches the
        // executor journal, not the browser. After a lost response the state
        // is still pinned to `request.state_id`, so the retry is idempotent.
        let request_id = request_id(request);
        let state = self.state.as_ref().ok_or(SessionError::NoState)?;
        let outcome =
            self.executor
                .execute_prepared(&mut *self.adapter, state, &prepared, &request_id)?;

        if let Some(target) = self.target {
            // A non-navigating action returns at once because the document is
            // already complete. A navigation gets a bounded wait.
            let _ = self
                .adapter
                .wait(&WaitPredicate::NavigationComplete { target });
        }

        let (next, capture_error) = match self.observe_state() {
            Ok(observed) => (Some(observed), None),
            Err(error) => (None, Some(error.to_string())),
        };
        let next_epochs = self.state.as_ref().map(epoch_key);
        let to_observation = self
            .last_context
            .as_ref()
            .map(|context| context.observation_id);
        // A caller-supplied base is exact; without one, the previous
        // observation is the informational diff base. The diff is a hint, not a
        // verdict; checkpoint_required still wins when the patch is not safe.
        let delta = base_observation_id.map(|base| {
            delta_view(
                base,
                previous_observation,
                previous_epochs.as_ref(),
                previous_projection.as_ref(),
                self.projection.as_ref(),
                next_epochs.as_ref(),
                to_observation,
                self.last_context.as_ref(),
            )
        });
        let current_url = self.state.as_ref().and_then(|state| {
            state
                .documents()
                .first()
                .map(|document| document.url().to_owned())
        });
        let change = observed_change(
            previous_projection.as_ref(),
            self.projection.as_ref(),
            previous_url.as_deref(),
            current_url.as_deref(),
            ActionId::new(request.action_id),
        )
        .unwrap_or_default();
        let (effect, detail) =
            if matches!(outcome.effect, EffectStatus::Inconclusive) && !change.is_empty() {
                (
                    EffectStatus::Satisfied,
                    Some(match outcome.detail {
                        Some(detail) => format!("{detail}; {change}"),
                        None => change,
                    }),
                )
            } else {
                (outcome.effect, outcome.detail)
            };

        Ok(ActResult {
            action_id: request.action_id,
            state_id: request.state_id,
            dispatch: dispatch_name(outcome.dispatch),
            effect: effect_name(effect),
            detail,
            delta,
            next,
            capture_error,
        })
    }

    /// Executes an ordered batch against one state.
    ///
    /// Each item is prepared and validated independently. A normal failure is
    /// reported for that item and the batch continues. A possible send with an
    /// unknown outcome stops the batch; later items are `not_attempted` and are
    /// never dispatched. The final capture verifies values that are still
    /// addressable by the original action ids.
    #[allow(clippy::too_many_lines)] // ordered execution plus final verification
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
        let prepared = {
            let projection = self.projection.as_ref().ok_or(SessionError::NoState)?;
            if projection.state_id.get() != state_id {
                return Err(SessionError::UnknownState(state_id));
            }
            let mut seen = BTreeSet::new();
            for request in requests {
                if !seen.insert(request.action_id) {
                    return Err(SessionError::Expand(format!(
                        "batch item {} repeats an action id",
                        request.action_id
                    )));
                }
                projection
                    .action(ActionId::new(request.action_id))
                    .ok_or(SessionError::UnknownAction(request.action_id))?;
            }
            requests
                .iter()
                .map(|request| {
                    prepare_action(
                        projection,
                        request.action_id,
                        ActionInput {
                            operation: request.operation,
                            value: request.value.clone(),
                            key: request.key.clone(),
                            code: request.code.clone(),
                        },
                    )
                    .map_err(|error| error.to_string())
                })
                .collect::<Vec<_>>()
        };

        let state = self.state.as_ref().ok_or(SessionError::NoState)?;
        let mut items = Vec::with_capacity(requests.len());
        let mut stop = false;
        for (index, (request, prepared)) in requests.iter().zip(prepared).enumerate() {
            if stop {
                items.push(not_attempted(
                    request.action_id,
                    "not attempted after an unknown dispatch".to_owned(),
                ));
                continue;
            }
            match prepared {
                Err(error) => items.push(not_attempted(request.action_id, error)),
                Ok(prepared) => {
                    let request_id = format!("tool:batch:{state_id}:{index}:{}", request.action_id);
                    match self.executor.execute_prepared(
                        &mut *self.adapter,
                        state,
                        &prepared,
                        &request_id,
                    ) {
                        Ok(outcome) => {
                            let unknown = outcome.dispatch == DispatchStatus::Unknown;
                            items.push(BatchItemResult {
                                action_id: request.action_id,
                                attempted: true,
                                dispatch: dispatch_name(outcome.dispatch),
                                effect: effect_name(outcome.effect),
                                observed_value: None,
                                verified: false,
                                error: None,
                                detail: outcome.detail,
                            });
                            if unknown {
                                stop = true;
                            }
                        }
                        Err(error) => items.push(BatchItemResult {
                            action_id: request.action_id,
                            attempted: true,
                            dispatch: dispatch_name(DispatchStatus::NotSent),
                            effect: effect_name(EffectStatus::Inconclusive),
                            observed_value: None,
                            verified: false,
                            error: Some(error.to_string()),
                            detail: None,
                        }),
                    }
                }
            }
        }

        let (next, capture_error) = match self.observe_state() {
            Ok(observed) => (Some(observed), None),
            Err(error) => (None, Some(error.to_string())),
        };
        if capture_error.is_none()
            && let Some(projection) = self.projection.as_ref()
        {
            for (item, request) in items.iter_mut().zip(requests) {
                if !item.attempted || item.error.is_some() || item.dispatch == "unknown" {
                    continue;
                }
                if let Some(expected) = &request.value {
                    if let Some(observed) = action_value(projection, request.action_id) {
                        item.observed_value = Some(observed.clone());
                        let matches = if request.operation == ActionOperation::Type {
                            observed.contains(expected)
                        } else {
                            observed == *expected
                        };
                        if matches {
                            item.verified = true;
                            item.effect = effect_name(EffectStatus::Satisfied);
                        }
                    }
                } else if item.effect == effect_name(EffectStatus::Satisfied) {
                    item.verified = true;
                }
            }
        }
        let status = batch_status(&items);
        Ok(BatchActResult {
            state_id,
            status,
            items,
            next,
            capture_error,
        })
    }

    fn page_target(&mut self) -> Result<TargetId, SessionError> {
        if let Some(target) = self.target {
            return Ok(target);
        }
        let targets = self.adapter.targets()?;
        let selector = match std::env::var(TARGET_URL_ENV) {
            Ok(value) if !value.trim().is_empty() => Some(value.trim().to_owned()),
            Ok(_) | Err(std::env::VarError::NotPresent) => None,
            Err(std::env::VarError::NotUnicode(_)) => {
                return Err(SessionError::TargetSelection(format!(
                    "{TARGET_URL_ENV} is not valid UTF-8"
                )));
            }
        };
        let target = select_page_target(&targets, selector.as_deref())?;
        self.target = Some(target);
        self.capture.set_target(Some(target));
        Ok(target)
    }
}

fn select_page_target(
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

fn handle_for(
    state: &CanonicalState,
    projection: &Projection,
    observation_id: ObservationId,
    dirty_scopes: Vec<String>,
) -> ObservedState {
    let (url, title) = state.documents().first().map_or_else(
        || (String::new(), String::new()),
        |document| (document.url().to_owned(), document.title().to_owned()),
    );
    ObservedState {
        state_id: projection.state_id.get(),
        observation_id: observation_id.get(),
        url,
        title,
        issues: state
            .issues()
            .iter()
            .map(|issue| format!("{:?}: {}", issue.kind, issue.reason))
            .collect(),
        dirty_scopes,
        navigation_error: None,
    }
}

fn find_score(
    projection: &Projection,
    entity: &state_core::projection::Entity,
    needle: &str,
) -> Option<u8> {
    let label = entity.label.as_deref().unwrap_or_default().to_lowercase();
    if !label.is_empty() {
        if label == needle {
            return Some(0);
        }
        if label.starts_with(needle) {
            return Some(1);
        }
        if label.contains(needle) {
            return Some(2);
        }
    }
    let mut best: Option<u8> = None;
    for id in &entity.actions {
        let Some(action) = projection.action(*id) else {
            continue;
        };
        let name = action.name.to_lowercase();
        if name.is_empty() {
            continue;
        }
        let score = if name == needle {
            3
        } else if name.starts_with(needle) {
            4
        } else if name.contains(needle) {
            5
        } else {
            continue;
        };
        best = Some(best.map_or(score, |current| current.min(score)));
    }
    if best.is_some() {
        return best;
    }
    for fact in ["text", "context"] {
        if let Some(FactValue::Text(text)) = entity.facts.get(fact).map(|fact| &fact.value)
            && text.to_lowercase().contains(needle)
        {
            return Some(6);
        }
    }
    None
}

fn entity_matches(
    entity: &state_core::projection::Entity,
    region_names: &std::collections::BTreeMap<u32, String>,
    needle: &str,
) -> bool {
    let mut haystack = format!(
        "{} {}",
        entity.role,
        entity.label.as_deref().unwrap_or_default()
    );
    if let Some(name) = region_names.get(&entity.region.get()) {
        haystack.push(' ');
        haystack.push_str(name);
    }
    for fact in entity.facts.values() {
        if let Some(text) = searchable_fact(&fact.value) {
            haystack.push(' ');
            haystack.push_str(&text);
        }
    }
    haystack.to_lowercase().contains(needle)
}

#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Debug)]
struct EpochKey {
    connection: ConnectionEpoch,
    documents: Vec<DocumentEpoch>,
}

fn epoch_key(state: &CanonicalState) -> EpochKey {
    EpochKey {
        connection: state.connection_epoch(),
        documents: state
            .documents()
            .iter()
            .map(state_core::state::DocumentState::document_epoch)
            .collect(),
    }
}

#[allow(clippy::too_many_arguments)] // base identity plus the two projections
fn delta_view(
    base: u64,
    old_observation: Option<ObservationId>,
    old_epochs: Option<&EpochKey>,
    previous: Option<&Projection>,
    next: Option<&Projection>,
    new_epochs: Option<&EpochKey>,
    to_observation: Option<ObservationId>,
    context: Option<&ReadContext>,
) -> DeltaView {
    let mut view = DeltaView {
        base_observation_id: base,
        to_observation_id: to_observation.map_or(0, ObservationId::get),
        from_state_id: previous.map_or(0, |projection| projection.state_id.get()),
        to_state_id: next.map_or(0, |projection| projection.state_id.get()),
        patch: None,
        checkpoint_required: false,
        reason: None,
    };
    let (
        Some(old_observation),
        Some(old_epochs),
        Some(previous),
        Some(next),
        Some(new_epochs),
        Some(to_observation),
    ) = (
        old_observation,
        old_epochs,
        previous,
        next,
        new_epochs,
        to_observation,
    )
    else {
        view.checkpoint_required = true;
        view.reason = Some("base or capture is unavailable".to_owned());
        return view;
    };
    if old_observation.get() != base {
        view.checkpoint_required = true;
        view.reason = Some("stale base observation".to_owned());
        return view;
    }
    if old_epochs != new_epochs {
        view.checkpoint_required = true;
        view.reason = Some("document or connection epoch changed".to_owned());
        return view;
    }
    let Some(context) = context else {
        view.checkpoint_required = true;
        view.reason = Some("scope context is unavailable".to_owned());
        return view;
    };
    if !context.coverage.is_complete() || !context.freshness.is_observed() {
        view.checkpoint_required = true;
        view.reason = Some("scope is unknown or stale; a delta cannot certify it".to_owned());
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
        verified: false,
        error: Some(error),
        detail: None,
    }
}

fn action_value(projection: &Projection, action_id: u32) -> Option<String> {
    let action = projection.action(ActionId::new(action_id))?;
    let entity = projection.entity(action.entity)?;
    match &entity.facts.get("value")?.value {
        FactValue::Text(text) => Some(text.clone()),
        _ => None,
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

fn actions_for(projection: &Projection, entity: EntityId, cap: usize) -> (Vec<ActionView>, usize) {
    let mut actions = Vec::new();
    let mut omitted = 0;
    for action in projection
        .actions
        .iter()
        .filter(|action| action.entity == entity)
    {
        if actions.len() < cap {
            actions.push(action_view(action));
        } else {
            omitted += 1;
        }
    }
    (actions, omitted)
}

pub(crate) fn action_view(action: &ProjectedAction) -> ActionView {
    ActionView {
        id: action.id.get(),
        entity: action.entity.get(),
        kind: action_kind(action.kind),
        role: action.role.clone(),
        name: action.name.clone(),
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
        request.operation, request.state_id, request.action_id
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

fn capture_scope(state: &CanonicalState) -> ScopeId {
    let page = ScopeId::from("page");
    if state.scopes().contains_key(&page) {
        return page;
    }
    state.scopes().keys().next().cloned().unwrap_or(page)
}

fn read_context(
    state: &CanonicalState,
    projection: &Projection,
    observation_id: ObservationId,
    scope: ScopeId,
) -> ReadContext {
    let status = state.scopes().get(&scope);
    ReadContext {
        state_id: projection.state_id,
        observation_id,
        scope,
        coverage: status.map_or(
            Coverage::Unobserved,
            state_core::coverage::ScopeStatus::coverage,
        ),
        freshness: status.map_or(
            Freshness::Unknown,
            state_core::coverage::ScopeStatus::freshness,
        ),
        projection: projection.algorithm.clone(),
    }
}

fn read_binding(projection: &Projection, scope: ScopeId) -> ReadBinding {
    ReadBinding {
        state_id: projection.state_id,
        scope,
        projection: projection.algorithm.clone(),
        query: "none".to_owned(),
        order: "page".to_owned(),
    }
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

fn plan_action<'a>(candidate: &'a FindCandidate, target: &PlanTarget) -> Option<&'a ActionView> {
    let kind = target.action.as_deref();
    let name = target.name.as_deref().map(str::to_lowercase);
    let mut fallback = None;
    for action in &candidate.actions {
        if let Some(kind) = kind
            && action.kind != kind
        {
            continue;
        }
        fallback.get_or_insert(action);
        if let Some(name) = &name
            && action.name.to_lowercase() == *name
        {
            return Some(action);
        }
    }
    if let Some(name) = &name {
        for action in &candidate.actions {
            if let Some(kind) = kind
                && action.kind != kind
            {
                continue;
            }
            if action.name.to_lowercase().contains(name) {
                return Some(action);
            }
        }
    }
    fallback.or_else(|| candidate.actions.first())
}

fn observed_change(
    before: Option<&Projection>,
    after: Option<&Projection>,
    previous_url: Option<&str>,
    current_url: Option<&str>,
    action_id: ActionId,
) -> Option<String> {
    let control = before
        .zip(after)
        .and_then(|(before, after)| control_delta(before, after, action_id));
    let url = match (previous_url, current_url) {
        (Some(before), Some(after)) if before != after => Some(format!("url {before} -> {after}")),
        _ => None,
    };
    let change = [control, url]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join("; ");
    (!change.is_empty()).then_some(change)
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
