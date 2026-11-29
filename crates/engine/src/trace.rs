//! Trace recording and deterministic core replay.
//!
//! The trace has an agent-facing view and a separate operator/oracle section.
//! Oracle results are never part of the agent view.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use state_core::builder::{BuildError, CaptureEnvelope, StateBuilder};
use state_core::capture::PageCapture;
use state_core::coverage::Timestamp;
use state_core::ids::{ActionRef, ConnectionEpoch, StateId};
use thiserror::Error;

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
    /// Captured records.
    pub capture: PageCapture,
    /// State id the builder assigned during the run.
    pub state_id: StateId,
}

/// The complete recorded run.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct Trace {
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
    /// This is the deterministic-core check: the same captures and generations
    /// must produce the same state ids.
    pub fn replay_captures(
        &self,
        connection_epoch: ConnectionEpoch,
    ) -> Result<Vec<StateId>, TraceReplayError> {
        let mut builder = StateBuilder::new(connection_epoch);
        let mut ids = Vec::with_capacity(self.captures.len());
        for recorded in &self.captures {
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
                versions,
                config: BTreeMap::new(),
                agent: Vec::new(),
                oracle: Vec::new(),
                captures: Vec::new(),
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
        self.trace.captures.push(RecordedCapture {
            generation,
            capture,
            state_id,
        });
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
                    attributes: BTreeMap::new(),
                    ax_node_id: None,
                    layout: None,
                    computed_style: BTreeMap::new(),
                }],
            }],
            ax_nodes: Vec::new(),
            scopes: [(ScopeId::from("page"), Coverage::CompleteInScope)]
                .into_iter()
                .collect(),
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

        let replayed = trace
            .replay_captures(ConnectionEpoch::new(1))
            .expect("deterministic replay");
        assert_eq!(replayed, vec![first.state.id(), second.state.id()]);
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
