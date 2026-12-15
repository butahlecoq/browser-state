//! Resynchronization after loss, epochs, and invariant violations.
//!
//! A resync request names the affected routes and scopes. Re-capturing one
//! scope does not make an untouched scope fresh again, and a scope whose data
//! cannot be recovered becomes `unknown` instead of serving a stale success.

use std::collections::{BTreeMap, BTreeSet};

use adapter_api::{AdapterEvent, AdapterEventKind};
use serde::{Deserialize, Serialize};
use state_core::coverage::{Coverage, Freshness, ScopeId, Timestamp};
use state_core::ids::{
    ConnectionEpoch, DocumentEpoch, FrameId, NodeRef, ObservationId, StateId, TargetId,
};
use state_core::state::CanonicalState;

/// A target/frame route.
pub type Route = (TargetId, FrameId);

/// Why a scope needs resynchronization.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(tag = "trigger", rename_all = "snake_case")]
pub enum ResyncTrigger {
    /// The browser connection was lost.
    ConnectionLost,
    /// The adapter dropped events.
    QueueOverflow,
    /// A structural reference is unknown or from another epoch.
    UnknownReference {
        /// The rejected reference.
        node: String,
    },
    /// The connection epoch changed.
    EpochChanged {
        /// Previously observed epoch.
        from: ConnectionEpoch,
        /// New epoch.
        to: ConnectionEpoch,
    },
    /// A builder or executor invariant failed.
    InvariantViolation {
        /// Failed invariant.
        reason: String,
    },
    /// A document was replaced or a child document attached.
    DocumentChanged {
        /// Affected route.
        target: TargetId,
        /// Affected frame.
        frame: Option<FrameId>,
    },
    /// A known node's subtree changed.
    NodesChanged {
        /// Affected route.
        target: TargetId,
        /// Affected frame.
        frame: Option<FrameId>,
    },
    /// A frame or target detached.
    Detached {
        /// Affected route.
        target: TargetId,
        /// Affected frame.
        frame: Option<FrameId>,
    },
    /// The accepted capture reported this scope as dirty.
    CaptureDirty,
    /// The accepted capture did not observe or could not use this scope.
    CaptureUnknown,
    /// The version or read lease expired.
    Expired,
    /// Model history was compacted or the session was restored cold.
    ColdContext,
    /// A patch base predates the last checkpoint.
    PatchOlderThanCheckpoint,
}

/// Health of one scope in the current engine view.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum ScopeHealth {
    /// Re-captured and not known to be stale.
    Current {
        /// State that produced it.
        state_id: StateId,
        /// Capture end.
        checked_at: Timestamp,
    },
    /// A change was signalled; the scope awaits capture.
    Dirty {
        /// Why.
        trigger: ResyncTrigger,
        /// When the change was signalled.
        checked_at: Timestamp,
    },
    /// The scope cannot be trusted and must not be served as fresh.
    Unknown {
        /// Why.
        trigger: ResyncTrigger,
        /// When it became unknown.
        checked_at: Timestamp,
    },
}

impl ScopeHealth {
    /// Whether the scope is safe to read as current.
    #[must_use]
    pub const fn is_current(&self) -> bool {
        matches!(self, Self::Current { .. })
    }

    /// Whether the scope is explicitly unknown.
    #[must_use]
    pub const fn is_unknown(&self) -> bool {
        matches!(self, Self::Unknown { .. })
    }
}

/// Configuration for expiry and cold-context behavior.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct ResyncPolicy {
    /// A current scope goes dirty after this many milliseconds without a
    /// confirming capture.
    pub scope_ttl_ms: u64,
    /// Require a checkpoint after history compaction or a cold restore.
    pub checkpoint_on_cold: bool,
}

impl Default for ResyncPolicy {
    fn default() -> Self {
        Self {
            scope_ttl_ms: 60_000,
            checkpoint_on_cold: true,
        }
    }
}

/// A capture request produced by resync.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct ResyncRequest {
    /// Why resync was requested.
    pub trigger: ResyncTrigger,
    /// Routes to re-capture. Empty means every known route.
    pub routes: Vec<Route>,
    /// Scopes to re-capture. Empty means every known scope.
    pub scopes: Vec<ScopeId>,
    /// Whether the client needs a checkpoint before continuing.
    pub checkpoint_required: bool,
    /// Whether the whole view is affected.
    pub full: bool,
}

/// Tracks scope and route health across captures and adapter events.
#[derive(Clone, Debug)]
pub struct ResyncCoordinator {
    policy: ResyncPolicy,
    epoch: ConnectionEpoch,
    scopes: BTreeMap<ScopeId, ScopeHealth>,
    routes: BTreeMap<Route, DocumentEpoch>,
    assignments: BTreeMap<ScopeId, BTreeSet<Route>>,
    dirty_routes: BTreeMap<Route, ResyncTrigger>,
    checkpoint: Option<ObservationId>,
}

impl ResyncCoordinator {
    /// Starts a coordinator for one connection epoch.
    #[must_use]
    pub fn new(epoch: ConnectionEpoch, policy: ResyncPolicy) -> Self {
        Self {
            policy,
            epoch,
            scopes: BTreeMap::new(),
            routes: BTreeMap::new(),
            assignments: BTreeMap::new(),
            dirty_routes: BTreeMap::new(),
            checkpoint: None,
        }
    }

    /// The connection epoch this coordinator accepts.
    #[must_use]
    pub const fn epoch(&self) -> ConnectionEpoch {
        self.epoch
    }

    /// Maps a scope to the routes that can invalidate it. Without an explicit
    /// mapping, a route change only dirties the scope that contains it.
    pub fn assign(&mut self, scope: ScopeId, routes: impl IntoIterator<Item = Route>) {
        self.assignments.entry(scope).or_default().extend(routes);
    }

    /// Records an accepted canonical state. A scope is current only when the
    /// capture observed it with complete or partial coverage; a dirty or
    /// unobserved scope becomes `Dirty` or `Unknown`. Scopes absent from the
    /// state keep their previous health.
    pub fn observe(&mut self, state: &CanonicalState) {
        for (scope, status) in state.scopes() {
            let health = match status.freshness() {
                Freshness::Observed { checked_at }
                    if matches!(
                        status.coverage(),
                        Coverage::CompleteInScope | Coverage::Partial
                    ) =>
                {
                    ScopeHealth::Current {
                        state_id: state.id(),
                        checked_at,
                    }
                }
                Freshness::Observed { checked_at } => ScopeHealth::Unknown {
                    trigger: ResyncTrigger::CaptureUnknown,
                    checked_at,
                },
                Freshness::Dirty { checked_at } => ScopeHealth::Dirty {
                    trigger: ResyncTrigger::CaptureDirty,
                    checked_at,
                },
                Freshness::Unknown => ScopeHealth::Unknown {
                    trigger: ResyncTrigger::CaptureUnknown,
                    checked_at: status.captured_to(),
                },
            };
            self.scopes.insert(scope.clone(), health);
        }
        for document in state.documents() {
            let route = (document.target(), document.frame());
            self.routes.insert(route, document.document_epoch());
            self.dirty_routes.remove(&route);
        }
    }

    /// Maps one adapter event, marking only the affected routes and scopes.
    pub fn on_event(&mut self, event: &AdapterEvent) -> ResyncRequest {
        let trigger = match event.kind {
            AdapterEventKind::Disconnected => ResyncTrigger::ConnectionLost,
            AdapterEventKind::QueueOverflow => ResyncTrigger::QueueOverflow,
            AdapterEventKind::DocumentUpdated | AdapterEventKind::ChildDocumentAttached => {
                ResyncTrigger::DocumentChanged {
                    target: event.target,
                    frame: event.frame,
                }
            }
            AdapterEventKind::NodesUpdated => ResyncTrigger::NodesChanged {
                target: event.target,
                frame: event.frame,
            },
            AdapterEventKind::Detached => ResyncTrigger::Detached {
                target: event.target,
                frame: event.frame,
            },
        };
        match trigger {
            ResyncTrigger::ConnectionLost | ResyncTrigger::QueueOverflow => {
                self.mark_all_unknown(&trigger, event.at);
                self.request(trigger, true, true)
            }
            _ => {
                let routes = self.affected_routes(event.target, event.frame);
                for route in &routes {
                    self.dirty_routes.insert(*route, trigger.clone());
                }
                let scopes = self.affected_scopes(&routes);
                for scope in &scopes {
                    self.scopes.insert(
                        scope.clone(),
                        ScopeHealth::Dirty {
                            trigger: trigger.clone(),
                            checked_at: event.at,
                        },
                    );
                }
                ResyncRequest {
                    trigger,
                    routes,
                    scopes,
                    checkpoint_required: false,
                    full: false,
                }
            }
        }
    }

    /// Handles a connection epoch change. Old references are unusable.
    pub fn on_epoch(&mut self, epoch: ConnectionEpoch, at: Timestamp) -> ResyncRequest {
        if epoch == self.epoch {
            return ResyncRequest {
                trigger: ResyncTrigger::Expired,
                routes: Vec::new(),
                scopes: Vec::new(),
                checkpoint_required: false,
                full: false,
            };
        }
        let trigger = ResyncTrigger::EpochChanged {
            from: self.epoch,
            to: epoch,
        };
        self.epoch = epoch;
        self.mark_all_unknown(&trigger, at);
        self.request(trigger, true, true)
    }

    /// Rejects a reference from another document epoch or one the state does
    /// not contain, and marks the affected route unknown.
    pub fn check_ref(
        &mut self,
        state: &CanonicalState,
        node: NodeRef,
        at: Timestamp,
    ) -> Result<(), ResyncRequest> {
        if state.node(node).is_some() {
            return Ok(());
        }
        let trigger = ResyncTrigger::UnknownReference {
            node: node.to_string(),
        };
        self.dirty_routes
            .insert((node.target(), node.frame()), trigger.clone());
        self.scopes.insert(
            ScopeId::from("page"),
            ScopeHealth::Unknown {
                trigger: trigger.clone(),
                checked_at: at,
            },
        );
        Err(ResyncRequest {
            trigger,
            routes: vec![(node.target(), node.frame())],
            scopes: vec![ScopeId::from("page")],
            checkpoint_required: false,
            full: false,
        })
    }

    /// Handles an invariant violation. Nothing in the view is trusted.
    pub fn invariant_violation(
        &mut self,
        reason: impl Into<String>,
        at: Timestamp,
    ) -> ResyncRequest {
        let trigger = ResyncTrigger::InvariantViolation {
            reason: reason.into(),
        };
        self.mark_all_unknown(&trigger, at);
        self.request(trigger, true, true)
    }

    /// Expires current scopes that have not been confirmed within the TTL.
    pub fn expire(&mut self, now: Timestamp) -> Vec<ScopeId> {
        let mut expired = Vec::new();
        for (scope, health) in &mut self.scopes {
            let stale = match health {
                ScopeHealth::Current { checked_at, .. } => {
                    now.as_millis().saturating_sub(checked_at.as_millis())
                        > self.policy.scope_ttl_ms
                }
                ScopeHealth::Dirty { .. } | ScopeHealth::Unknown { .. } => false,
            };
            if stale {
                *health = ScopeHealth::Dirty {
                    trigger: ResyncTrigger::Expired,
                    checked_at: now,
                };
                expired.push(scope.clone());
            }
        }
        expired
    }

    /// A cold context needs a checkpoint before any delta continues.
    #[must_use]
    pub fn cold_context(&self) -> ResyncRequest {
        ResyncRequest {
            trigger: ResyncTrigger::ColdContext,
            routes: Vec::new(),
            scopes: Vec::new(),
            checkpoint_required: self.policy.checkpoint_on_cold,
            full: true,
        }
    }

    /// Records that a checkpoint was delivered.
    pub fn note_checkpoint(&mut self, observation: ObservationId) {
        self.checkpoint = Some(observation);
    }

    /// Whether a patch from `from_observation` may continue the held view.
    ///
    /// A patch older than the last checkpoint is replaced by the checkpoint,
    /// even if the store happens to still hold the base.
    #[must_use]
    pub fn patch_allowed(&self, from_observation: ObservationId, held: ObservationId) -> bool {
        from_observation == held
            && self
                .checkpoint
                .is_none_or(|checkpoint| from_observation >= checkpoint)
    }

    /// Health of one scope.
    #[must_use]
    pub fn scope_health(&self, scope: &ScopeId) -> Option<&ScopeHealth> {
        self.scopes.get(scope)
    }

    /// Every scope whose data cannot be trusted.
    #[must_use]
    pub fn unknown_scopes(&self) -> Vec<ScopeId> {
        self.scopes
            .iter()
            .filter(|(_, health)| !health.is_current())
            .map(|(scope, _)| scope.clone())
            .collect()
    }

    /// Known routes and their document epochs.
    #[must_use]
    pub fn routes(&self) -> &BTreeMap<Route, DocumentEpoch> {
        &self.routes
    }

    fn mark_all_unknown(&mut self, trigger: &ResyncTrigger, at: Timestamp) {
        for health in self.scopes.values_mut() {
            *health = ScopeHealth::Unknown {
                trigger: trigger.clone(),
                checked_at: at,
            };
        }
        for route in self.routes.keys() {
            self.dirty_routes.insert(*route, trigger.clone());
        }
    }

    fn affected_routes(&self, target: TargetId, frame: Option<FrameId>) -> Vec<Route> {
        match frame {
            Some(frame) => vec![(target, frame)],
            None => self
                .routes
                .keys()
                .filter(|(route_target, _)| *route_target == target)
                .copied()
                .collect(),
        }
    }

    fn affected_scopes(&self, routes: &[Route]) -> Vec<ScopeId> {
        self.assignments
            .iter()
            .filter(|(_, assigned)| assigned.iter().any(|route| routes.contains(route)))
            .map(|(scope, _)| scope.clone())
            .collect()
    }

    fn request(&self, trigger: ResyncTrigger, full: bool, checkpoint: bool) -> ResyncRequest {
        ResyncRequest {
            trigger,
            routes: if full {
                Vec::new()
            } else {
                self.dirty_routes.keys().copied().collect()
            },
            scopes: if full {
                Vec::new()
            } else {
                self.unknown_scopes()
            },
            checkpoint_required: checkpoint,
            full,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use state_core::builder::{CaptureEnvelope, StateBuilder};
    use state_core::capture::{DocumentCapture, DomNodeCapture, NodeType, PageCapture, Rect};
    use state_core::coverage::{Consistency, Coverage};

    use super::*;

    fn state(scope: &str, frame: u64, epoch: u64) -> CanonicalState {
        state_with_coverage(scope, frame, epoch, Coverage::CompleteInScope)
    }

    fn state_with_coverage(
        scope: &str,
        frame: u64,
        epoch: u64,
        coverage: Coverage,
    ) -> CanonicalState {
        let capture = PageCapture {
            connection_epoch: ConnectionEpoch::new(1),
            captured_from: Timestamp::from_millis(1),
            captured_to: Timestamp::from_millis(2),
            consistency: Consistency::BestEffort,
            documents: vec![DocumentCapture {
                base_url: None,
                target: TargetId::new(1),
                frame: FrameId::new(frame),
                document_epoch: DocumentEpoch::new(epoch),
                url: "https://example.test/".to_owned(),
                title: "Page".to_owned(),
                nodes: vec![DomNodeCapture {
                    backend_node_id: 1,
                    parent: None,
                    node_type: NodeType::Document,
                    node_name: "#document".to_owned(),
                    node_value: None,
                    current_value: None,
                    selected_option: None,
                    attributes: BTreeMap::new(),
                    ax_node_id: None,
                    layout: Some(Rect {
                        x: 0.0,
                        y: 0.0,
                        width: 10.0,
                        height: 10.0,
                    }),
                    computed_style: BTreeMap::new(),
                    click_listener: None,
                }],
            }],
            ax_nodes: Vec::new(),
            scopes: [(ScopeId::from(scope), coverage)].into_iter().collect(),
            evidence: BTreeMap::default(),
            issues: Vec::new(),
        };
        StateBuilder::new(ConnectionEpoch::new(1))
            .accept(&CaptureEnvelope {
                generation: epoch,
                capture,
            })
            .expect("state")
            .state
    }

    fn event(target: u64, frame: Option<u64>, kind: AdapterEventKind) -> AdapterEvent {
        AdapterEvent {
            at: Timestamp::from_millis(5),
            target: TargetId::new(target),
            frame: frame.map(FrameId::new),
            document_epoch: None,
            kind,
        }
    }

    #[test]
    fn queue_loss_marks_every_scope_unknown_and_requires_a_checkpoint() {
        let mut coordinator =
            ResyncCoordinator::new(ConnectionEpoch::new(1), ResyncPolicy::default());
        coordinator.observe(&state("page", 1, 1));
        let request = coordinator.on_event(&event(1, None, AdapterEventKind::QueueOverflow));
        assert!(request.full);
        assert!(request.checkpoint_required);
        assert_eq!(request.trigger, ResyncTrigger::QueueOverflow);
        assert!(
            coordinator
                .unknown_scopes()
                .contains(&ScopeId::from("page"))
        );
        assert!(
            coordinator
                .scope_health(&ScopeId::from("page"))
                .is_some_and(ScopeHealth::is_unknown)
        );
    }

    #[test]
    fn an_unsupported_scope_is_not_current() {
        let mut coordinator =
            ResyncCoordinator::new(ConnectionEpoch::new(1), ResyncPolicy::default());
        coordinator.observe(&state_with_coverage("page", 1, 1, Coverage::Unsupported));
        assert!(matches!(
            coordinator.scope_health(&ScopeId::from("page")),
            Some(ScopeHealth::Unknown {
                trigger: ResyncTrigger::CaptureUnknown,
                ..
            })
        ));
    }

    #[test]
    fn a_route_change_dirties_only_the_assigned_scope() {
        let mut coordinator =
            ResyncCoordinator::new(ConnectionEpoch::new(1), ResyncPolicy::default());
        coordinator.assign(ScopeId::from("page"), [(TargetId::new(1), FrameId::new(1))]);
        coordinator.assign(ScopeId::from("list"), [(TargetId::new(1), FrameId::new(2))]);
        coordinator.observe(&state("page", 1, 1));
        coordinator.observe(&state("list", 2, 1));

        let request = coordinator.on_event(&event(1, Some(2), AdapterEventKind::NodesUpdated));
        assert_eq!(request.routes, vec![(TargetId::new(1), FrameId::new(2))]);
        assert_eq!(request.scopes, vec![ScopeId::from("list")]);
        assert!(
            coordinator
                .scope_health(&ScopeId::from("page"))
                .is_some_and(ScopeHealth::is_current)
        );
        assert!(
            coordinator
                .scope_health(&ScopeId::from("list"))
                .is_some_and(|health| !health.is_current())
        );
    }

    #[test]
    fn recapturing_one_scope_keeps_the_untouched_scope_current() {
        let mut coordinator =
            ResyncCoordinator::new(ConnectionEpoch::new(1), ResyncPolicy::default());
        coordinator.observe(&state("page", 1, 1));
        coordinator.observe(&state("list", 2, 1));
        coordinator.assign(ScopeId::from("list"), [(TargetId::new(1), FrameId::new(2))]);
        coordinator.on_event(&event(1, Some(2), AdapterEventKind::NodesUpdated));

        coordinator.observe(&state("list", 2, 2));
        assert!(
            coordinator
                .scope_health(&ScopeId::from("page"))
                .is_some_and(ScopeHealth::is_current),
            "the unaffected scope stays current"
        );
        assert!(
            coordinator
                .scope_health(&ScopeId::from("list"))
                .is_some_and(ScopeHealth::is_current)
        );
    }

    #[test]
    fn epoch_change_and_unknown_reference_force_resync() {
        let mut coordinator =
            ResyncCoordinator::new(ConnectionEpoch::new(1), ResyncPolicy::default());
        let state = state("page", 1, 1);
        coordinator.observe(&state);
        let request = coordinator.on_epoch(ConnectionEpoch::new(2), Timestamp::from_millis(9));
        assert!(request.full);
        assert_eq!(coordinator.epoch(), ConnectionEpoch::new(2));

        let stale_ref = NodeRef::new(TargetId::new(1), FrameId::new(1), DocumentEpoch::new(99), 1);
        let request = coordinator
            .check_ref(&state, stale_ref, Timestamp::from_millis(10))
            .expect_err("unknown ref");
        assert!(matches!(
            request.trigger,
            ResyncTrigger::UnknownReference { .. }
        ));
    }

    #[test]
    fn expiry_and_cold_context_do_not_serve_stale_success() {
        let mut coordinator = ResyncCoordinator::new(
            ConnectionEpoch::new(1),
            ResyncPolicy {
                scope_ttl_ms: 10,
                checkpoint_on_cold: true,
            },
        );
        coordinator.observe(&state("page", 1, 1));
        assert!(
            coordinator
                .scope_health(&ScopeId::from("page"))
                .is_some_and(ScopeHealth::is_current)
        );
        let expired = coordinator.expire(Timestamp::from_millis(50));
        assert_eq!(expired, vec![ScopeId::from("page")]);
        assert!(
            coordinator
                .scope_health(&ScopeId::from("page"))
                .is_some_and(|health| !health.is_current())
        );

        let cold = coordinator.cold_context();
        assert!(cold.checkpoint_required);
        assert!(cold.full);
    }

    #[test]
    fn a_patch_older_than_the_checkpoint_is_replaced() {
        let mut coordinator =
            ResyncCoordinator::new(ConnectionEpoch::new(1), ResyncPolicy::default());
        coordinator.note_checkpoint(ObservationId::new(5));
        assert!(coordinator.patch_allowed(ObservationId::new(5), ObservationId::new(5)));
        assert!(coordinator.patch_allowed(ObservationId::new(6), ObservationId::new(6)));
        assert!(
            !coordinator.patch_allowed(ObservationId::new(4), ObservationId::new(4)),
            "older than the checkpoint"
        );
        assert!(
            !coordinator.patch_allowed(ObservationId::new(4), ObservationId::new(6)),
            "base is not held"
        );
    }
}
