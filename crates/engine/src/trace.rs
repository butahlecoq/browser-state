//! Trace recording and deterministic core replay.
//!
//! The trace has an agent-facing view and a separate operator/oracle section.
//! Oracle results are never part of the agent view.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use state_core::builder::{BuildError, CaptureEnvelope, Invalidation, StateBuilder};
use state_core::capture::PageCapture;
use state_core::coverage::{ScopeId, ScopeStatus, Timestamp};
use state_core::ids::{ActionRef, ConnectionEpoch, ObservationId, StateId};
use thiserror::Error;

fn default_attempts() -> u32 {
    1
}

fn default_schema() -> String {
    "v0.1".to_owned()
}

/// Versions that must be pinned for a run.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct Versions {
    /// State-core version.
    pub core: String,
    /// Adapter version.
    pub adapter: String,
    /// Browser version.
    pub browser: String,
    /// Model identifier and parameters.
    pub model: String,
    /// API/transport version.
    pub protocol: String,
    /// Projection algorithm version.
    pub projection: String,
}

impl Default for Versions {
    fn default() -> Self {
        Self {
            core: env!("CARGO_PKG_VERSION").to_owned(),
            adapter: "unknown".to_owned(),
            browser: "unknown".to_owned(),
            model: "none".to_owned(),
            protocol: "cdp".to_owned(),
            projection: "none".to_owned(),
        }
    }
}

/// One observation from the agent's side of the run.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum AgentEvent {
    /// A new canonical state became current.
    StateTransition {
        /// When it happened.
        at: Timestamp,
        /// Previous state, when known.
        from: Option<StateId>,
        /// New state.
        to: StateId,
        /// Why the state changed.
        reason: String,
    },
    /// The agent read from a pinned state.
    Read {
        /// When it happened.
        at: Timestamp,
        /// Pinned state.
        state_id: StateId,
        /// Operation name.
        operation: String,
        /// Requested scope.
        scope: Option<String>,
        /// Serialized response size, when known.
        bytes: Option<usize>,
    },
    /// The agent attempted an action.
    Action {
        /// When it happened.
        at: Timestamp,
        /// Idempotency key.
        request_id: String,
        /// Action reference.
        action_ref: ActionRef,
        /// Dispatch status.
        dispatch: String,
        /// Effect status.
        effect: String,
    },
    /// A state or adapter error.
    Error {
        /// When it happened.
        at: Timestamp,
        /// Stable error code.
        code: String,
        /// Affected scope.
        scope: Option<String>,
    },
}

/// An operator-only oracle record.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct OracleEvent {
    /// When the result was recorded.
    pub at: Timestamp,
    /// Task id.
    pub task_id: String,
    /// Success, when the oracle could decide.
    pub success: Option<bool>,
    /// Human-readable detail.
    pub detail: String,
}

/// A capture recorded for deterministic replay.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct RecordedCapture {
    /// Adapter capture generation.
    pub generation: u64,
    /// Connection epoch of the capture.
    pub connection_epoch: ConnectionEpoch,
    /// Captured records.
    pub capture: PageCapture,
    /// State id the builder assigned during the run.
    pub state_id: StateId,
    /// Captures the session attempted for this observation. Retries consume
    /// state ids without being delivered, so replay must account for them.
    #[serde(default = "default_attempts")]
    pub attempts: u32,
    /// Invalidations pending before this capture was accepted.
    #[serde(default)]
    pub invalidations: Vec<Invalidation>,
    /// Scopes the builder reported dirty.
    #[serde(default)]
    pub dirty_scopes: Vec<ScopeId>,
    /// Per-kind scope statuses the builder produced.
    #[serde(default)]
    pub scopes: BTreeMap<ScopeId, ScopeStatus>,
}

/// One materialized observation recorded for replay.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct RecordedObservation {
    /// Delivered observation id.
    pub observation_id: ObservationId,
    /// Pinned state.
    pub state_id: StateId,
    /// Delivery sequence.
    pub sequence: u64,
    /// Serialized delivered records.
    pub payload: String,
}

/// One read request and response recorded for replay.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct RecordedRead {
    /// When it happened.
    pub at: Timestamp,
    /// Pinned state.
    pub state_id: StateId,
    /// Observation id used for the read.
    pub observation_id: ObservationId,
    /// Operation name.
    pub operation: String,
    /// Serialized request.
    pub request: String,
    /// Serialized response.
    pub response: String,
}

/// The complete recorded run.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct Trace {
    /// Trace schema version.
    #[serde(default = "default_schema")]
    pub schema: String,
    /// Pinned versions.
    pub versions: Versions,
    /// Pinned configuration.
    pub config: BTreeMap<String, String>,
    /// Agent-facing events.
    pub agent: Vec<AgentEvent>,
    /// Operator-only oracle events.
    pub oracle: Vec<OracleEvent>,
    /// Captures used for replay.
    pub captures: Vec<RecordedCapture>,
    /// Materialized observations delivered to the agent.
    #[serde(default)]
    pub observations: Vec<RecordedObservation>,
    /// Reads and their responses.
    #[serde(default)]
    pub reads: Vec<RecordedRead>,
}

/// The part of a trace safe to place in an agent context.
#[derive(Clone, PartialEq, Eq, Debug, Serialize)]
pub struct AgentView {
    /// Pinned versions.
    pub versions: Versions,
    /// Agent-facing events.
    pub agent: Vec<AgentEvent>,
}

impl Trace {
    /// A view that contains no oracle data and no raw capture payloads.
    #[must_use]
    pub fn agent_view(&self) -> AgentView {
        AgentView {
            versions: self.versions.clone(),
            agent: self.agent.clone(),
        }
    }

    /// Rebuilds every recorded state from its capture.
    ///
    /// The replay uses the recorded connection epoch and invalidation sequence.
    /// A reconnect starts a new builder, so state ids from different epochs do
    /// not collide. Recorded scope statuses and dirty scopes must match.
    pub fn replay_captures(&self) -> Result<Vec<StateId>, TraceReplayError> {
        if self.schema != "v0.1" {
            return Err(TraceReplayError::UnsupportedSchema {
                schema: self.schema.clone(),
            });
        }
        let mut active: Option<(ConnectionEpoch, StateBuilder)> = None;
        let mut ids = Vec::with_capacity(self.captures.len());
        for recorded in &self.captures {
            if active
                .as_ref()
                .is_none_or(|(epoch, _)| *epoch != recorded.connection_epoch)
            {
                active = Some((
                    recorded.connection_epoch,
                    StateBuilder::new(recorded.connection_epoch),
                ));
            }
            let (_, builder) = active.as_mut().expect("builder was just set");
            // Undelivered retries consumed ids during the run; reserve them so
            // the recorded state ids reproduce exactly.
            if recorded.attempts > 1 {
                builder.skip_state_ids(u64::from(recorded.attempts - 1));
            }
            for invalidation in &recorded.invalidations {
                builder.note_invalidation(
                    invalidation.scope.clone(),
                    invalidation.at,
                    invalidation.reason.clone(),
                );
            }
            let outcome = builder.accept(&CaptureEnvelope {
                generation: recorded.generation,
                capture: recorded.capture.clone(),
            })?;
            if outcome.state.id() != recorded.state_id {
                return Err(TraceReplayError::StateMismatch {
                    expected: recorded.state_id,
                    actual: outcome.state.id(),
                });
            }
            if !recorded.scopes.is_empty() && outcome.state.scopes() != &recorded.scopes {
                return Err(TraceReplayError::ScopeMismatch {
                    state_id: recorded.state_id,
                });
            }
            if outcome.dirty_scopes != recorded.dirty_scopes {
                return Err(TraceReplayError::DirtyMismatch {
                    state_id: recorded.state_id,
                    expected: recorded.dirty_scopes.clone(),
                    actual: outcome.dirty_scopes,
                });
            }
            ids.push(outcome.state.id());
        }
        Ok(ids)
    }
}

/// A replay could not reproduce the recorded run.
#[derive(Debug, Error)]
pub enum TraceReplayError {
    /// A capture was rejected.
    #[error(transparent)]
    Build(#[from] BuildError),
    /// The builder assigned a different state id.
    #[error("replayed state {actual} does not match recorded {expected}")]
    StateMismatch {
        /// Recorded id.
        expected: StateId,
        /// Replayed id.
        actual: StateId,
    },
    /// Replayed scope statuses differ from the recorded ones.
    #[error("replayed scope statuses differ for state {state_id}")]
    ScopeMismatch {
        /// State being replayed.
        state_id: StateId,
    },
    /// The trace schema is not understood by this build.
    #[error("unsupported trace schema {schema}")]
    UnsupportedSchema {
        /// Recorded schema.
        schema: String,
    },
    /// Replayed dirty scopes differ from the recorded ones.
    #[error("replayed dirty scopes differ for state {state_id}: {expected:?} vs {actual:?}")]
    DirtyMismatch {
        /// State being replayed.
        state_id: StateId,
        /// Recorded scopes.
        expected: Vec<ScopeId>,
        /// Replayed scopes.
        actual: Vec<ScopeId>,
    },
}

/// Builds a trace incrementally.
#[derive(Clone, Debug)]
pub struct TraceRecorder {
    trace: Trace,
}

impl TraceRecorder {
    /// Starts a trace with pinned versions.
    #[must_use]
    pub fn new(versions: Versions) -> Self {
        Self {
            trace: Trace {
                schema: default_schema(),
                versions,
                config: BTreeMap::new(),
                agent: Vec::new(),
                oracle: Vec::new(),
                captures: Vec::new(),
                observations: Vec::new(),
                reads: Vec::new(),
            },
        }
    }

    /// Pins a configuration value.
    pub fn config(&mut self, key: impl Into<String>, value: impl Into<String>) {
        self.trace.config.insert(key.into(), value.into());
    }

    /// Records an agent-facing event.
    pub fn agent_event(&mut self, event: AgentEvent) {
        self.trace.agent.push(event);
    }

    /// Records an operator-only oracle event.
    pub fn oracle_event(&mut self, event: OracleEvent) {
        self.trace.oracle.push(event);
    }

    /// Records a capture used during the run.
    pub fn capture(&mut self, generation: u64, capture: PageCapture, state_id: StateId) {
        self.capture_with(
            generation,
            capture,
            state_id,
            Vec::new(),
            Vec::new(),
            BTreeMap::new(),
        );
    }

    /// Records the capture delivered after a dirty-scope retry.
    ///
    /// `attempts` is the number of captures the session accepted for this
    /// observation, so replay can reserve the ids the undelivered attempts used.
    pub fn capture_retried(
        &mut self,
        generation: u64,
        capture: PageCapture,
        state_id: StateId,
        attempts: u32,
    ) {
        self.record(
            generation,
            capture,
            state_id,
            Vec::new(),
            Vec::new(),
            BTreeMap::new(),
            attempts,
        );
    }

    /// Records a capture with the invalidations and statuses that shaped it.
    pub fn capture_with(
        &mut self,
        generation: u64,
        capture: PageCapture,
        state_id: StateId,
        invalidations: Vec<Invalidation>,
        dirty_scopes: Vec<ScopeId>,
        scopes: BTreeMap<ScopeId, ScopeStatus>,
    ) {
        self.record(
            generation,
            capture,
            state_id,
            invalidations,
            dirty_scopes,
            scopes,
            1,
        );
    }

    #[allow(
        clippy::too_many_arguments,
        reason = "one record builder shared by the single-capture and retry entry points"
    )]
    fn record(
        &mut self,
        generation: u64,
        capture: PageCapture,
        state_id: StateId,
        invalidations: Vec<Invalidation>,
        dirty_scopes: Vec<ScopeId>,
        scopes: BTreeMap<ScopeId, ScopeStatus>,
        attempts: u32,
    ) {
        self.trace.captures.push(RecordedCapture {
            generation,
            connection_epoch: capture.connection_epoch,
            capture,
            state_id,
            attempts,
            invalidations,
            dirty_scopes,
            scopes,
        });
    }

    /// Records a materialized observation.
    pub fn observation(&mut self, observation: RecordedObservation) {
        self.trace.observations.push(observation);
    }

    /// Records a read and its response.
    pub fn read(&mut self, read: RecordedRead) {
        self.trace.reads.push(read);
    }

    /// Finishes the trace.
    #[must_use]
    pub fn finish(self) -> Trace {
        self.trace
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use state_core::capture::{CaptureIssue, DocumentCapture, NodeType, PageCapture};
    use state_core::coverage::{Consistency, Coverage, ScopeId, Timestamp};
    use state_core::ids::{ConnectionEpoch, DocumentEpoch, FrameId, TargetId};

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
                frame: FrameId::new(2),
                document_epoch: DocumentEpoch::new(3),
                url: "https://example.test/".to_owned(),
                title: "Trace fixture".to_owned(),
                nodes: vec![state_core::capture::DomNodeCapture {
                    backend_node_id: 1,
                    parent: None,
                    node_type: NodeType::Document,
                    node_name: "#document".to_owned(),
                    node_value: None,
                    current_value: None,
                    selected_option: None,
                    attributes: BTreeMap::new(),
                    ax_node_id: None,
                    layout: None,
                    computed_style: BTreeMap::new(),
                    click_listener: None,
                }],
            }],
            ax_nodes: Vec::new(),
            scopes: [(ScopeId::from("page"), Coverage::CompleteInScope)]
                .into_iter()
                .collect(),
            evidence: BTreeMap::default(),
            issues: Vec::<CaptureIssue>::new(),
        }
    }

    #[test]
    fn agent_view_excludes_oracle_and_captures() {
        let mut recorder = TraceRecorder::new(Versions::default());
        recorder.agent_event(AgentEvent::Read {
            at: Timestamp::from_millis(3),
            state_id: StateId::new(1),
            operation: "overview".to_owned(),
            scope: Some("page".to_owned()),
            bytes: Some(120),
        });
        recorder.oracle_event(OracleEvent {
            at: Timestamp::from_millis(4),
            task_id: "t1".to_owned(),
            success: Some(true),
            detail: "order status is shipped".to_owned(),
        });
        let trace = recorder.finish();
        let view = trace.agent_view();
        let json = serde_json::to_string(&view).expect("serialize agent view");
        assert!(!json.contains("oracle"));
        assert!(!json.contains("shipped"));
        assert!(json.contains("overview"));
    }

    #[test]
    fn replay_accounts_for_undelivered_retry_attempts() {
        let mut builder = StateBuilder::new(ConnectionEpoch::new(1));
        let first = builder
            .accept(&CaptureEnvelope {
                generation: 1,
                capture: capture(),
            })
            .expect("first");
        // A dirty retry: the builder accepts an intermediate capture that the
        // session never delivers, consuming a state id.
        let mut intermediate_capture = capture();
        intermediate_capture.captured_from = Timestamp::from_millis(3);
        intermediate_capture.captured_to = Timestamp::from_millis(4);
        let _retry = builder
            .accept(&CaptureEnvelope {
                generation: 2,
                capture: intermediate_capture,
            })
            .expect("retry accepted");
        let mut final_capture = capture();
        final_capture.captured_from = Timestamp::from_millis(5);
        final_capture.captured_to = Timestamp::from_millis(6);
        let second = builder
            .accept(&CaptureEnvelope {
                generation: 3,
                capture: final_capture.clone(),
            })
            .expect("final");

        let mut recorder = TraceRecorder::new(Versions::default());
        recorder.capture(1, capture(), first.state.id());
        recorder.capture_retried(3, final_capture, second.state.id(), 2);
        let trace = recorder.finish();
        assert_eq!(
            trace.replay_captures().expect("retry replay matches"),
            vec![first.state.id(), second.state.id()]
        );
    }

    #[test]
    fn replay_reproduces_recorded_state_ids() {
        let mut builder = StateBuilder::new(ConnectionEpoch::new(1));
        let first = builder
            .accept(&CaptureEnvelope {
                generation: 1,
                capture: capture(),
            })
            .expect("first");
        let mut later = capture();
        later.captured_from = Timestamp::from_millis(3);
        later.captured_to = Timestamp::from_millis(4);
        let second = builder
            .accept(&CaptureEnvelope {
                generation: 2,
                capture: later.clone(),
            })
            .expect("second");

        let mut recorder = TraceRecorder::new(Versions::default());
        recorder.capture(1, capture(), first.state.id());
        recorder.capture(2, later, second.state.id());
        let trace = recorder.finish();

        let replayed = trace.replay_captures().expect("deterministic replay");
        assert_eq!(replayed, vec![first.state.id(), second.state.id()]);
    }

    #[test]
    fn replay_reproduces_a_dirty_capture_and_its_scope_statuses() {
        let mut builder = StateBuilder::new(ConnectionEpoch::new(1));
        builder.note_invalidation(
            Some(ScopeId::from("page")),
            Timestamp::from_millis(2),
            "dom mutation during capture",
        );
        let outcome = builder
            .accept(&CaptureEnvelope {
                generation: 1,
                capture: capture(),
            })
            .expect("dirty capture builds");
        assert!(outcome.requires_retry());
        let mut recorder = TraceRecorder::new(Versions::default());
        recorder.capture_with(
            1,
            capture(),
            outcome.state.id(),
            vec![Invalidation {
                scope: Some(ScopeId::from("page")),
                at: Timestamp::from_millis(2),
                reason: "dom mutation during capture".to_owned(),
            }],
            outcome.dirty_scopes.clone(),
            outcome.state.scopes().clone(),
        );
        let trace = recorder.finish();
        let replayed = trace.replay_captures().expect("dirty replay matches");
        assert_eq!(replayed, vec![outcome.state.id()]);
    }

    #[test]
    fn replay_rejects_a_capture_from_another_epoch() {
        let mut builder = StateBuilder::new(ConnectionEpoch::new(1));
        let outcome = builder
            .accept(&CaptureEnvelope {
                generation: 1,
                capture: capture(),
            })
            .expect("capture");
        let mut recorder = TraceRecorder::new(Versions::default());
        recorder.capture(1, capture(), outcome.state.id());
        let mut trace = recorder.finish();
        trace.captures[0].capture.connection_epoch = ConnectionEpoch::new(9);
        assert!(matches!(
            trace.replay_captures(),
            Err(TraceReplayError::Build(
                BuildError::WrongConnectionEpoch { .. }
            ))
        ));
    }

    #[test]
    fn observations_and_reads_round_trip_outside_the_agent_view() {
        let mut recorder = TraceRecorder::new(Versions::default());
        recorder.observation(RecordedObservation {
            observation_id: ObservationId::new(2),
            state_id: StateId::new(1),
            sequence: 1,
            payload: "{\"entity:1\":{}}".to_owned(),
        });
        recorder.read(RecordedRead {
            at: Timestamp::from_millis(3),
            state_id: StateId::new(1),
            observation_id: ObservationId::new(2),
            operation: "overview".to_owned(),
            request: "{}".to_owned(),
            response: "{\"records\":[]}".to_owned(),
        });
        let trace = recorder.finish();
        assert_eq!(trace.observations.len(), 1);
        assert_eq!(trace.reads.len(), 1);
        let view = serde_json::to_string(&trace.agent_view()).expect("agent view");
        assert!(!view.contains("entity:1"));
        assert!(!view.contains("records"));
    }

    #[test]
    fn trace_serde_round_trip() {
        let recorder = TraceRecorder::new(Versions::default());
        let trace = recorder.finish();
        let json = serde_json::to_string(&trace).expect("serialize");
        let decoded: Trace = serde_json::from_str(&json).expect("deserialize");
        assert_eq!(decoded, trace);
    }
}
