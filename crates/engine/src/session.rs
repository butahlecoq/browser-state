//! The live capture path: adapter events, invalidation, capture, and resync.
//!
//! Every accepted state goes through this path so a DOM/AX event is never
//! silently ignored. Events drained before and after a capture are recorded as
//! invalidations; a capture that races an event is retried a bounded number of
//! times. A queue overflow or disconnect is returned as `checkpoint_required`
//! instead of being hidden.

use adapter_api::{AdapterEvent, BrowserAdapter};
use thiserror::Error;

use state_core::builder::{BuildError, BuildOutcome, CaptureEnvelope, Invalidation, StateBuilder};
use state_core::capture::PageCapture;
use state_core::coverage::{ScopeId, Timestamp};
use state_core::ids::{ConnectionEpoch, TargetId};
use state_core::state::CanonicalState;

use crate::resync::{ResyncCoordinator, ResyncPolicy};

/// How many captures one observation may attempt after a race.
pub const DEFAULT_REFRESH_ATTEMPTS: usize = 2;

/// One accepted capture and the signals that shaped it.
#[derive(Clone, PartialEq, Debug)]
pub struct Observed {
    /// Canonical state.
    pub state: CanonicalState,
    /// Builder outcome, including dirty scopes when recovery failed.
    pub outcome: BuildOutcome,
    /// Capture that produced the state.
    pub capture: PageCapture,
    /// Events drained around the capture.
    pub events: Vec<AdapterEvent>,
    /// Invalidations noted from those events.
    pub invalidations: Vec<Invalidation>,
    /// Captures attempted for this observation.
    pub attempts: usize,
    /// Delivery must restart from a checkpoint.
    pub checkpoint_required: bool,
}

/// The session could not produce a usable state.
#[derive(Debug, Error)]
pub enum SessionError {
    /// The adapter failed.
    #[error(transparent)]
    Adapter(#[from] adapter_api::AdapterError),
    /// The builder rejected a capture.
    #[error(transparent)]
    Build(#[from] BuildError),
    /// A scope remained dirty after the bounded refresh attempts.
    #[error("scope stayed dirty after {attempts} captures: {scopes:?}")]
    DirtyAfterRefresh {
        /// Scopes that remained dirty.
        scopes: Vec<String>,
        /// Captures attempted.
        attempts: usize,
    },
}

/// What to do when a scope stays dirty after the bounded retries.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum DirtyPolicy {
    /// Return `DirtyAfterRefresh`; the caller has no state.
    Strict,
    /// Return the last state with dirty scopes and `checkpoint_required`.
    BestEffort,
}

/// Computed styles the projector needs to exclude hidden nodes from delivery.
///
/// Without them a control that is `display:none` still carries layout and an
/// action, so the model can pick a date cell from a closed calendar or a stale
/// hidden search form.
const CAPTURE_STYLES: [&str; 2] = ["display", "visibility"];

fn capture_request(target: Option<TargetId>) -> adapter_api::CaptureRequest {
    let mut request = adapter_api::CaptureRequest::initial();
    request.targets = target.map(|target| vec![target]);
    request.computed_styles = CAPTURE_STYLES
        .iter()
        .map(|style| (*style).to_owned())
        .collect();
    request
}

/// Owns one builder and resync coordinator for a live run.
#[derive(Debug)]
pub struct CaptureSession {
    builder: StateBuilder,
    coordinator: ResyncCoordinator,
    generation: u64,
    refresh_attempts: usize,
    target: Option<TargetId>,
}

impl CaptureSession {
    /// Starts a session for one connection epoch.
    #[must_use]
    pub fn new(connection_epoch: ConnectionEpoch) -> Self {
        Self {
            builder: StateBuilder::new(connection_epoch),
            coordinator: ResyncCoordinator::new(connection_epoch, ResyncPolicy::default()),
            generation: 0,
            refresh_attempts: DEFAULT_REFRESH_ATTEMPTS,
            target: None,
        }
    }

    /// Restricts later captures to one page target.
    ///
    /// `None` captures every page target. A target that disappears is reported
    /// as a capture issue by the adapter, not silently merged with another tab.
    pub fn set_target(&mut self, target: Option<TargetId>) {
        if self.target != target {
            self.builder.reset_page();
            self.coordinator =
                ResyncCoordinator::new(self.builder.connection_epoch(), ResyncPolicy::default());
        }
        self.target = target;
    }

    /// The builder, for diagnostics.
    #[must_use]
    pub const fn builder(&self) -> &StateBuilder {
        &self.builder
    }

    /// The resync coordinator, for diagnostics.
    #[must_use]
    pub const fn coordinator(&self) -> &ResyncCoordinator {
        &self.coordinator
    }

    /// The last capture generation.
    #[must_use]
    pub const fn generation(&self) -> u64 {
        self.generation
    }

    /// Captures one state and resolves events around it.
    ///
    /// A scope that stays dirty after the bounded retries is an error. Use
    /// [`Self::observe_best_effort`] when a live caller prefers an explicitly
    /// dirty state over no state.
    pub fn observe(&mut self, adapter: &mut dyn BrowserAdapter) -> Result<Observed, SessionError> {
        self.observe_with(adapter, DirtyPolicy::Strict)
    }

    /// Captures one state and keeps a dirty result instead of failing.
    ///
    /// The returned state always carries the dirty scopes in its scope status,
    /// and `checkpoint_required` is set. It is never presented as fresh.
    pub fn observe_best_effort(
        &mut self,
        adapter: &mut dyn BrowserAdapter,
    ) -> Result<Observed, SessionError> {
        self.observe_with(adapter, DirtyPolicy::BestEffort)
    }

    /// Drains pending events, assigns them to scopes, and notes invalidations.
    ///
    /// Returns whether a checkpoint is required. A full invalidation stays
    /// full: it is never reduced to a per-scope dirty flag.
    fn drain(
        &mut self,
        adapter: &mut dyn BrowserAdapter,
        events: &mut Vec<AdapterEvent>,
        invalidations: &mut Vec<Invalidation>,
    ) -> bool {
        let mut checkpoint_required = false;
        for event in adapter.drain_events() {
            if self.is_stale(&event) {
                events.push(event);
                continue;
            }
            let request = self.coordinator.on_event(&event);
            checkpoint_required |= request.checkpoint_required;
            let scopes = if request.full || request.scopes.is_empty() {
                vec![None]
            } else {
                request.scopes.iter().cloned().map(Some).collect()
            };
            for scope in scopes {
                let invalidation = Invalidation {
                    scope,
                    at: event.at,
                    reason: format!("{:?}", event.kind),
                };
                self.builder.note_invalidation(
                    invalidation.scope.clone(),
                    invalidation.at,
                    invalidation.reason.clone(),
                );
                invalidations.push(invalidation);
            }
            events.push(event);
        }
        checkpoint_required
    }

    /// Whether an event predates the document epoch already assigned to its route.
    fn is_stale(&self, event: &AdapterEvent) -> bool {
        let (Some(frame), Some(epoch)) = (event.frame, event.document_epoch) else {
            return false;
        };
        self.coordinator
            .routes()
            .get(&(event.target, frame))
            .is_some_and(|known| epoch < *known)
    }

    #[allow(
        clippy::too_many_lines,
        reason = "the retry loop keeps the capture, invalidation, and dirty policy in one place"
    )]
    fn observe_with(
        &mut self,
        adapter: &mut dyn BrowserAdapter,
        dirty_policy: DirtyPolicy,
    ) -> Result<Observed, SessionError> {
        let mut events = Vec::new();
        let mut invalidations = Vec::new();
        let mut checkpoint_required = false;
        let mut attempts = 0_usize;

        loop {
            attempts = attempts.saturating_add(1);
            checkpoint_required |= self.drain(adapter, &mut events, &mut invalidations);

            self.generation = self.generation.saturating_add(1);
            let request = capture_request(self.target);
            let capture = adapter.capture(&request)?;

            // Events that arrived during the capture are part of the race
            // check, not the next observation.
            checkpoint_required |= self.drain(adapter, &mut events, &mut invalidations);

            let envelope = CaptureEnvelope {
                generation: self.generation,
                capture,
            };
            let outcome = self.builder.accept(&envelope)?;
            let capture = envelope.capture;
            self.coordinator.observe(&outcome.state);
            let page = ScopeId::from("page");
            if outcome.state.scopes().contains_key(&page) {
                let routes = outcome
                    .state
                    .documents()
                    .iter()
                    .map(|document| (document.target(), document.frame()))
                    .collect::<Vec<_>>();
                self.coordinator.assign(page, routes);
            }

            if !outcome.requires_retry() {
                return Ok(Observed {
                    state: outcome.state.clone(),
                    outcome,
                    capture,
                    events,
                    invalidations,
                    attempts,
                    checkpoint_required,
                });
            }
            if attempts >= self.refresh_attempts.saturating_add(1) {
                if dirty_policy == DirtyPolicy::BestEffort {
                    return Ok(Observed {
                        state: outcome.state.clone(),
                        outcome,
                        capture,
                        events,
                        invalidations,
                        attempts,
                        checkpoint_required: true,
                    });
                }
                return Err(SessionError::DirtyAfterRefresh {
                    scopes: outcome
                        .dirty_scopes
                        .iter()
                        .map(ToString::to_string)
                        .collect(),
                    attempts,
                });
            }
        }
    }
}

/// Converts a wall-clock timestamp for a synthetic signal.
///
/// This exists so callers do not have to fabricate a `Timestamp` inline.
#[must_use]
pub const fn timestamp(millis: u64) -> Timestamp {
    Timestamp::from_millis(millis)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use adapter_api::mock::MockAdapter;
    use adapter_api::{AdapterEvent, AdapterEventKind, TargetInfo, TargetKind};
    use state_core::capture::{DocumentCapture, DomNodeCapture, PageCapture};
    use state_core::coverage::{Consistency, Coverage};
    use state_core::ids::{DocumentEpoch, FrameId, TargetId};

    use super::*;

    fn capture() -> PageCapture {
        PageCapture {
            connection_epoch: ConnectionEpoch::new(1),
            captured_from: Timestamp::from_millis(1),
            captured_to: Timestamp::from_millis(2),
            consistency: Consistency::BestEffort,
            documents: vec![DocumentCapture {
                base_url: None,
                target: TargetId::new(1),
                frame: FrameId::new(1),
                document_epoch: DocumentEpoch::new(1),
                url: "data:text/html,session".to_owned(),
                title: "Session".to_owned(),
                nodes: vec![DomNodeCapture {
                    backend_node_id: 1,
                    parent: None,
                    node_type: state_core::capture::NodeType::Document,
                    node_name: "#document".to_owned(),
                    node_value: None,
                    current_value: None,
                    selected_option: None,
                    attributes: BTreeMap::default(),
                    ax_node_id: None,
                    layout: None,
                    computed_style: BTreeMap::default(),
                    click_listener: None,
                }],
            }],
            ax_nodes: Vec::new(),
            scopes: [(ScopeId::from("page"), Coverage::CompleteInScope)]
                .into_iter()
                .collect(),
            evidence: BTreeMap::default(),
            issues: Vec::new(),
        }
    }

    fn adapter() -> MockAdapter {
        MockAdapter::new()
            .with_target(TargetInfo {
                target: TargetId::new(1),
                kind: TargetKind::Page,
                url: "data:text/html,session".to_owned(),
                title: "Session".to_owned(),
            })
            .with_capture(capture())
    }

    #[test]
    fn an_event_during_capture_forces_a_retry() {
        let mut adapter = adapter();
        adapter.push_event(AdapterEvent {
            at: Timestamp::from_millis(2),
            target: TargetId::new(1),
            frame: Some(FrameId::new(1)),
            document_epoch: None,
            kind: AdapterEventKind::NodesUpdated,
        });
        let mut session = CaptureSession::new(ConnectionEpoch::new(1));
        let observed = session.observe(&mut adapter).expect("recovered");
        assert_eq!(observed.attempts, 2);
        assert!(!observed.outcome.requires_retry());
        assert!(observed.invalidations.iter().any(|invalidation| {
            invalidation.at == Timestamp::from_millis(2)
                && invalidation.reason.contains("NodesUpdated")
        }));
    }

    #[test]
    fn a_stale_document_event_is_ignored() {
        let mut adapter = adapter();
        let mut session = CaptureSession::new(ConnectionEpoch::new(1));
        session.observe(&mut adapter).expect("assign page");
        adapter.push_event(AdapterEvent {
            at: Timestamp::from_millis(3),
            target: TargetId::new(1),
            frame: Some(FrameId::new(1)),
            document_epoch: Some(DocumentEpoch::new(0)),
            kind: AdapterEventKind::NodesUpdated,
        });
        let observed = session.observe(&mut adapter).expect("capture");
        assert_eq!(observed.attempts, 1);
        assert!(
            observed.invalidations.is_empty(),
            "a stale event is not applied: {:?}",
            observed.invalidations
        );
    }

    #[test]
    fn an_event_during_capture_dirties_the_assigned_scope_once() {
        let mut adapter = adapter();
        let mut session = CaptureSession::new(ConnectionEpoch::new(1));
        session.observe(&mut adapter).expect("assign page");
        adapter.push_event_on_capture_once(AdapterEvent {
            at: Timestamp::from_millis(12),
            target: TargetId::new(1),
            frame: Some(FrameId::new(1)),
            document_epoch: Some(DocumentEpoch::new(1)),
            kind: AdapterEventKind::NodesUpdated,
        });
        let observed = session.observe(&mut adapter).expect("recovered");
        assert_eq!(observed.attempts, 2);
        assert!(!observed.outcome.requires_retry());
        assert_eq!(
            observed.invalidations.len(),
            1,
            "{:?}",
            observed.invalidations
        );
        assert_eq!(observed.invalidations[0].scope, Some(ScopeId::from("page")));
    }

    #[test]
    fn a_persistently_dirty_scope_fails_strict_and_survives_best_effort() {
        let mut adapter = adapter();
        adapter.push_event_on_capture(AdapterEvent {
            at: Timestamp::from_millis(u64::MAX / 2),
            target: TargetId::new(1),
            frame: Some(FrameId::new(1)),
            document_epoch: None,
            kind: AdapterEventKind::NodesUpdated,
        });
        let mut session = CaptureSession::new(ConnectionEpoch::new(1));
        let strict = session.observe(&mut adapter).expect_err("strict must fail");
        assert!(matches!(strict, SessionError::DirtyAfterRefresh { .. }));

        let observed = session
            .observe_best_effort(&mut adapter)
            .expect("best effort state");
        assert!(observed.checkpoint_required);
        assert_ne!(observed.outcome.dirty_scopes.len(), 0);
        assert_eq!(observed.attempts, DEFAULT_REFRESH_ATTEMPTS + 1);
    }

    #[test]
    fn best_effort_dirty_scope_stays_non_current() {
        let mut adapter = adapter();
        adapter.push_event_on_capture(AdapterEvent {
            at: Timestamp::from_millis(u64::MAX / 2),
            target: TargetId::new(1),
            frame: Some(FrameId::new(1)),
            document_epoch: Some(DocumentEpoch::new(1)),
            kind: AdapterEventKind::NodesUpdated,
        });
        let mut session = CaptureSession::new(ConnectionEpoch::new(1));
        let observed = session
            .observe_best_effort(&mut adapter)
            .expect("best effort");
        assert!(observed.checkpoint_required);
        assert!(
            matches!(
                session.coordinator().scope_health(&ScopeId::from("page")),
                Some(crate::resync::ScopeHealth::Dirty {
                    trigger: crate::resync::ResyncTrigger::CaptureDirty,
                    ..
                })
            ),
            "a dirty best-effort scope must stay dirty"
        );
    }

    #[test]
    fn queue_overflow_requires_a_checkpoint() {
        let mut adapter = adapter();
        let mut session = CaptureSession::new(ConnectionEpoch::new(1));
        session.observe(&mut adapter).expect("assign page");
        adapter.push_event(AdapterEvent {
            at: Timestamp::from_millis(1),
            target: TargetId::new(0),
            frame: None,
            document_epoch: None,
            kind: AdapterEventKind::QueueOverflow,
        });
        let observed = session
            .observe(&mut adapter)
            .expect("capture after overflow");
        assert!(observed.checkpoint_required);
        assert!(
            observed
                .invalidations
                .iter()
                .all(|invalidation| invalidation.scope.is_none()),
            "a full invalidation is not downgraded: {:?}",
            observed.invalidations
        );
    }

    #[test]
    fn capture_requests_visibility_styles() {
        let request = capture_request(Some(TargetId::new(1)));
        assert_eq!(request.computed_styles, vec!["display", "visibility"]);
        assert_eq!(request.targets, Some(vec![TargetId::new(1)]));
    }
}
