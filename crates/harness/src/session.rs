//! One browser session behind the MCP bridge.
//!
//! The session owns the adapter, the capture path, and the executor. Tools can
//! only read the projected state and act through an opaque action id. No tool
//! exposes a selector, a raw CDP method, or an unvalidated node.

use adapter_api::{BrowserAdapter, TargetInfo, TargetKind, WaitPredicate};
use adapter_cdp::CdpAdapter;
use adapter_cdp::cdp::TARGET_URL_ENV;
use serde::Serialize;
use serde_json::{Map, Value};
use state_core::api::{ReadBinding, ReadContext, ReadRegistry};
use state_core::coverage::{Coverage, Freshness, ScopeId};
use state_core::ids::{
    ActionRef, ActionRevision, BindingRevision, ConnectionEpoch, EntityRef, ObservationId, TargetId,
};
use state_core::projection::{
    ActionId, EntityId, FactSet, FactValue, ProjectedAction, Projection, ProjectionActionKind,
    SemanticProjector,
};
use state_core::state::CanonicalState;
use state_engine::action::{
    ActionCatalog, ActionDescriptor, ActionError, ActionKind, DispatchStatus, EffectStatus,
    Executor, MaterialContext, Precondition,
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
    /// The action id is not in the current projection.
    #[error("action {0} is not in the current state")]
    UnknownAction(u32),
    /// The entity id is not in the current projection.
    #[error("entity {0} is not in the current state")]
    UnknownEntity(u32),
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
    /// Computed label.
    pub label: Option<String>,
    /// Actions available on this entity.
    pub actions: Vec<u32>,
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
    /// Computed label.
    pub label: Option<String>,
    /// Observed facts. Unknown stays explicitly unknown.
    pub facts: Map<String, Value>,
    /// Facts the selected fact set removed, each with a reason.
    pub omitted_facts: Vec<state_core::bounded::FactOmission>,
    /// Actions available on this entity.
    pub actions: Vec<ActionView>,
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
    /// State after the action, when capture succeeded.
    pub next: Option<SnapshotView>,
    /// Capture failure after a dispatched action. The action may have happened.
    pub capture_error: Option<String>,
}

/// The result of one validated action with a compact next state.
#[derive(Clone, PartialEq, Eq, Debug, Serialize)]
pub struct CompactActResult {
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
    /// Compact state after the action, when capture succeeded.
    pub next: Option<ObserveView>,
    /// Capture failure after a dispatched action. The action may have happened.
    pub capture_error: Option<String>,
}

/// Arguments for one action.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct ActRequest {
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

    /// Navigates to a URL, waits for the document, and captures the new state.
    pub fn navigate(&mut self, url: &str) -> Result<SnapshotView, SessionError> {
        let target = self.page_target()?;
        self.adapter.navigate(target, url)?;
        let outcome = self
            .adapter
            .wait(&WaitPredicate::NavigationComplete { target })?;
        self.target = Some(target);
        let mut snapshot = self.observe()?;
        if !outcome.satisfied {
            snapshot.navigation_error = Some("navigation did not complete".to_owned());
        }
        Ok(snapshot)
    }

    /// Captures the current page without navigating.
    pub fn snapshot(&mut self) -> Result<SnapshotView, SessionError> {
        self.page_target()?;
        self.observe()
    }

    /// Navigates and returns the compact observation of the new state.
    pub fn navigate_compact(&mut self, url: &str, cap: usize) -> Result<ObserveView, SessionError> {
        let snapshot = self.navigate(url)?;
        self.compact_view(&snapshot, cap)
    }

    /// Captures the current page and returns the compact observation.
    pub fn observe_compact(&mut self, cap: usize) -> Result<ObserveView, SessionError> {
        let snapshot = self.snapshot()?;
        self.compact_view(&snapshot, cap)
    }

    /// Returns the compact observation of the stored state without capturing.
    ///
    /// The probe uses this after `state_snapshot` so the full snapshot and the
    /// compact surface describe the same observation. This never touches the
    /// browser.
    pub fn observe_stored(&mut self, cap: usize) -> Result<ObserveView, SessionError> {
        let snapshot = self.stored_view()?;
        self.compact_view(&snapshot, cap)
    }

    fn stored_view(&self) -> Result<SnapshotView, SessionError> {
        let state = self.state.as_ref().ok_or(SessionError::NoState)?;
        let projection = self.projection.as_ref().ok_or(SessionError::NoState)?;
        let observation_id = self
            .last_context
            .as_ref()
            .ok_or(SessionError::NoState)?
            .observation_id;
        Ok(snapshot_view(
            state,
            projection,
            self.last_dirty.clone(),
            observation_id.get(),
        ))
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
        surface::expand(
            projection,
            context,
            binding,
            surface::ExpandRequest {
                region,
                query,
                cursor,
                cap,
            },
            &mut self.registry,
        )
        .map_err(|error| SessionError::Delivery(error.message()))
    }

    fn compact_view(
        &mut self,
        snapshot: &SnapshotView,
        cap: usize,
    ) -> Result<ObserveView, SessionError> {
        let projection = self.projection.as_ref().ok_or(SessionError::NoState)?;
        let context = self.last_context.as_ref().ok_or(SessionError::NoState)?;
        let binding = self.last_binding.as_ref().ok_or(SessionError::NoState)?;
        surface::observe(
            snapshot,
            projection,
            context,
            binding,
            cap,
            &mut self.registry,
        )
        .map_err(|error| SessionError::Delivery(error.message()))
    }

    /// Reads one entity from the stored projection. It never touches the browser.
    pub fn read(&self, entity_id: u32) -> Result<EntityView, SessionError> {
        let projection = self.projection.as_ref().ok_or(SessionError::NoState)?;
        let entity = projection
            .entity(EntityId::new(entity_id))
            .ok_or(SessionError::UnknownEntity(entity_id))?;
        let facts = entity
            .facts
            .iter()
            .map(|(name, fact)| (name.clone(), fact_json(&fact.value)))
            .collect();
        let prefix = format!("entity:{}:", entity.id.get());
        let omitted_facts = projection
            .fact_omissions
            .iter()
            .filter_map(|(key, reason)| {
                key.strip_prefix(&prefix)
                    .map(|name| state_core::bounded::FactOmission {
                        name: name.to_owned(),
                        reason: reason.clone(),
                    })
            })
            .collect();
        Ok(EntityView {
            state_id: projection.state_id.get(),
            id: entity.id.get(),
            region: entity.region.get(),
            role: entity.role.clone(),
            label: entity.label.clone(),
            facts,
            omitted_facts,
            actions: actions_for(projection, entity.id),
        })
    }

    /// Validates and executes one action, then captures the resulting state.
    pub fn act(&mut self, request: &ActRequest) -> Result<ActResult, SessionError> {
        let (descriptor, catalog) = {
            let projection = self.projection.as_ref().ok_or(SessionError::NoState)?;
            if projection.state_id.get() != request.state_id {
                return Err(SessionError::UnknownState(request.state_id));
            }
            let action = projection
                .action(ActionId::new(request.action_id))
                .ok_or(SessionError::UnknownAction(request.action_id))?;
            (
                descriptor_for(action, request)?,
                ActionCatalog::from_projection(projection),
            )
        };

        // A retry of the same action against the same state reaches the
        // executor journal, not the browser. After a lost response the state
        // is still pinned to `request.state_id`, so the retry is idempotent.
        let request_id = format!("tool:{}:{}", request.state_id, request.action_id);
        let state = self.state.as_ref().ok_or(SessionError::NoState)?;
        let outcome = self.executor.execute(
            &mut *self.adapter,
            state,
            &catalog,
            &descriptor,
            &request_id,
        )?;

        if let Some(target) = self.target {
            // A non-navigating action returns at once because the document is
            // already complete. A navigation gets a bounded wait.
            let _ = self
                .adapter
                .wait(&WaitPredicate::NavigationComplete { target });
        }

        let (next, capture_error) = match self.observe() {
            Ok(snapshot) => (Some(snapshot), None),
            Err(error) => (None, Some(error.to_string())),
        };

        Ok(ActResult {
            action_id: request.action_id,
            state_id: request.state_id,
            dispatch: dispatch_name(outcome.dispatch),
            effect: effect_name(outcome.effect),
            detail: outcome.detail,
            next,
            capture_error,
        })
    }

    /// Validates and executes one action, then returns the compact next state.
    pub fn act_compact(
        &mut self,
        request: &ActRequest,
        cap: usize,
    ) -> Result<CompactActResult, SessionError> {
        let result = self.act(request)?;
        let next = match result.next.as_ref() {
            Some(snapshot) => Some(self.compact_view(snapshot, cap)?),
            None => None,
        };
        Ok(CompactActResult {
            action_id: result.action_id,
            state_id: result.state_id,
            dispatch: result.dispatch,
            effect: result.effect,
            detail: result.detail,
            next,
            capture_error: result.capture_error,
        })
    }

    fn observe(&mut self) -> Result<SnapshotView, SessionError> {
        let observed = self.capture.observe_best_effort(&mut *self.adapter)?;
        let projection = SemanticProjector::flat(&observed.state).with_fact_set(self.fact_set);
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
        let snapshot = snapshot_view(
            &observed.state,
            &projection,
            dirty.clone(),
            observation_id.get(),
        );
        self.state = Some(observed.state);
        self.projection = Some(projection);
        self.last_context = Some(context);
        self.last_binding = Some(binding);
        self.last_dirty = dirty;
        Ok(snapshot)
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

fn snapshot_view(
    state: &CanonicalState,
    projection: &Projection,
    dirty_scopes: Vec<String>,
    observation_id: u64,
) -> SnapshotView {
    let (url, title) = state.documents().first().map_or_else(
        || (String::new(), String::new()),
        |document| (document.url().to_owned(), document.title().to_owned()),
    );
    SnapshotView {
        state_id: projection.state_id.get(),
        observation_id,
        url,
        title,
        regions: projection
            .regions
            .iter()
            .map(|region| RegionView {
                id: region.id.get(),
                kind: region.kind.as_str().to_owned(),
                name: region.name.clone(),
                entities: region.entities.iter().map(|id| id.get()).collect(),
            })
            .collect(),
        entities: projection
            .entities
            .iter()
            .map(|entity| EntitySummary {
                id: entity.id.get(),
                region: entity.region.get(),
                role: entity.role.clone(),
                label: entity.label.clone(),
                actions: entity.actions.iter().map(|id| id.get()).collect(),
            })
            .collect(),
        actions: projection.actions.iter().map(action_view).collect(),
        global: projection
            .global
            .iter()
            .map(|change| format!("{:?}: {}", change.kind, change.detail))
            .collect(),
        issues: state
            .issues()
            .iter()
            .map(|issue| format!("{:?}: {}", issue.kind, issue.reason))
            .collect(),
        dirty_scopes,
        navigation_error: None,
    }
}

fn actions_for(projection: &Projection, entity: EntityId) -> Vec<ActionView> {
    projection
        .actions
        .iter()
        .filter(|action| action.entity == entity)
        .map(action_view)
        .collect()
}

fn action_view(action: &ProjectedAction) -> ActionView {
    ActionView {
        id: action.id.get(),
        entity: action.entity.get(),
        kind: action_kind(action.kind),
        role: action.role.clone(),
        name: action.name.clone(),
    }
}

fn descriptor_for(
    action: &ProjectedAction,
    request: &ActRequest,
) -> Result<ActionDescriptor, SessionError> {
    let (kind, preconditions) = match action.kind {
        ProjectionActionKind::Click => (
            ActionKind::Click { count: 1 },
            vec![Precondition::NodeExists, Precondition::HasLayout],
        ),
        ProjectionActionKind::Fill => (
            ActionKind::Fill {
                text: required(request.value.clone(), action.id.get(), "fill", "value")?,
            },
            vec![Precondition::NodeExists],
        ),
        ProjectionActionKind::Select => (
            ActionKind::Select {
                value: required(request.value.clone(), action.id.get(), "select", "value")?,
            },
            vec![Precondition::NodeExists],
        ),
        ProjectionActionKind::Press => {
            let key = request
                .key
                .clone()
                .or_else(|| request.value.clone())
                .ok_or(SessionError::MissingArgument {
                    action_id: action.id.get(),
                    kind: "press",
                    argument: "key",
                })?;
            (
                ActionKind::Press {
                    code: request.code.clone().unwrap_or_else(|| key.clone()),
                    key,
                    modifiers: 0,
                },
                vec![Precondition::NodeExists],
            )
        }
    };

    Ok(ActionDescriptor {
        action_ref: ActionRef::new(u64::from(action.id.get()) + 1),
        action_revision: ActionRevision::new(u64::from(action.id.get())),
        node_ref: action.node_ref,
        entity_ref: Some(EntityRef::new(u64::from(action.entity.get()))),
        binding_revision: BindingRevision::new(u64::from(action.entity.get())),
        kind,
        material: MaterialContext {
            role: Some(action.role.clone()),
            name: Some(action.name.clone()),
            ..MaterialContext::default()
        },
        preconditions,
        postcondition: None,
    })
}

fn required(
    value: Option<String>,
    action_id: u32,
    kind: &'static str,
    argument: &'static str,
) -> Result<String, SessionError> {
    value.ok_or(SessionError::MissingArgument {
        action_id,
        kind,
        argument,
    })
}

fn fact_json(value: &FactValue) -> Value {
    serde_json::to_value(value).unwrap_or(Value::Null)
}

fn action_kind(kind: ProjectionActionKind) -> String {
    kind.as_str().to_owned()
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
    fn rejects_a_selector_that_only_matches_an_iframe() {
        let targets = [target(1, TargetKind::Iframe, "https://example.com/frame")];
        let error = select_page_target(&targets, Some("frame")).expect_err("no page target");
        assert!(matches!(error, SessionError::TargetSelection(_)));
    }
}
