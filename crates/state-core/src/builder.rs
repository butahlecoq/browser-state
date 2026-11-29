//! State construction: version assignment, epoch checks, and capture races.
//!
//! The builder never claims that a capture is globally atomic. It records the
//! capture interval and marks scopes dirty when an invalidation happened during
//! or after the capture.

use std::collections::{BTreeMap, BTreeSet};

use thiserror::Error;

use crate::capture::{AxNodeCapture, DocumentCapture, PageCapture};
use crate::coverage::{Coverage, Freshness, ScopeId, ScopeStatus, Source, Timestamp};
use crate::ids::{ConnectionEpoch, DocumentEpoch, FrameId, NodeRef, StateId, TargetId};
use crate::state::{AxForest, AxIssue, AxNode, CanonicalState, DocumentState, DomNode};
use crate::tree::{FlatTree, NodeIndex, TreeError};

/// One adapter capture with a monotonic generation.
#[derive(Clone, PartialEq, Debug)]
pub struct CaptureEnvelope {
    /// Adapter capture generation.
    pub generation: u64,
    /// Captured records.
    pub capture: PageCapture,
}

/// A known invalidation signal.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Invalidation {
    /// Affected scope, or `None` for every scope.
    pub scope: Option<ScopeId>,
    /// When the signal was observed.
    pub at: Timestamp,
    /// Why the scope is dirty.
    pub reason: String,
}

/// Result of accepting a capture.
#[derive(Clone, PartialEq, Debug)]
pub struct BuildOutcome {
    /// The immutable state built from the capture.
    pub state: CanonicalState,
    /// Scopes that must not be presented as fresh.
    pub dirty_scopes: Vec<ScopeId>,
}

impl BuildOutcome {
    /// Whether a bounded re-capture should be attempted.
    #[must_use]
    pub fn requires_retry(&self) -> bool {
        !self.dirty_scopes.is_empty()
    }
}

/// A capture that cannot become a state.
#[derive(Debug, Error)]
pub enum BuildError {
    /// The generation is not newer than the latest accepted one.
    #[error("stale capture generation {generation}; latest accepted is {latest}")]
    StaleCapture {
        /// Incoming generation.
        generation: u64,
        /// Latest accepted generation.
        latest: u64,
    },
    /// A document epoch went backwards for the same route.
    #[error(
        "document epoch regressed for target {target} frame {frame}: captured {captured}, latest {latest}"
    )]
    EpochRegressed {
        /// Target route.
        target: TargetId,
        /// Frame route.
        frame: FrameId,
        /// Incoming document epoch.
        captured: DocumentEpoch,
        /// Latest accepted document epoch.
        latest: DocumentEpoch,
    },
    /// The same route appeared twice in one capture.
    #[error("document route appeared twice: target {target} frame {frame}")]
    DuplicateDocument {
        /// Target route.
        target: TargetId,
        /// Frame route.
        frame: FrameId,
    },
    /// The preorder parent array is malformed.
    #[error("invalid topology for target {target} frame {frame}: {source}")]
    InvalidTopology {
        /// Target route.
        target: TargetId,
        /// Frame route.
        frame: FrameId,
        /// Underlying topology error.
        #[source]
        source: TreeError,
    },
    /// A backend node id appeared twice inside one document.
    #[error("duplicate backend node {backend_node_id} in target {target} frame {frame}")]
    DuplicateBackendNode {
        /// Target route.
        target: TargetId,
        /// Frame route.
        frame: FrameId,
        /// Duplicate backend id.
        backend_node_id: u64,
    },
    /// The AX forest contained the same AX id twice.
    #[error("duplicate accessibility node id {ax_id}")]
    DuplicateAxId {
        /// Duplicate AX id.
        ax_id: String,
    },
    /// The capture came from a different connection generation.
    #[error("capture connection epoch {captured} does not match builder epoch {expected}")]
    WrongConnectionEpoch {
        /// Epoch in the capture.
        captured: ConnectionEpoch,
        /// Builder epoch.
        expected: ConnectionEpoch,
    },
    /// The capture interval is inverted.
    #[error("capture interval is inverted: from {from:?} to {to:?}")]
    InvalidInterval {
        /// Start.
        from: Timestamp,
        /// End.
        to: Timestamp,
    },
    /// A capture started before a newer capture for the same route ended.
    #[error(
        "capture for target {target} frame {frame} started at {started:?} before the latest known end {latest_end:?}"
    )]
    OutOfOrderCapture {
        /// Target route.
        target: TargetId,
        /// Frame route.
        frame: FrameId,
        /// New capture start.
        started: Timestamp,
        /// Latest accepted end for the route.
        latest_end: Timestamp,
    },
    /// State id space was exhausted.
    #[error("state id space exhausted")]
    StateIdExhausted,
}

/// Builds immutable states from adapter captures.
#[derive(Debug)]
pub struct StateBuilder {
    connection_epoch: ConnectionEpoch,
    next_state_id: u64,
    latest_generation: Option<u64>,
    latest_document_epochs: BTreeMap<(TargetId, FrameId), DocumentEpoch>,
    latest_captured_to: BTreeMap<(TargetId, FrameId), Timestamp>,
    invalidations: Vec<Invalidation>,
}

impl StateBuilder {
    /// Starts a builder for one connection epoch.
    #[must_use]
    pub fn new(connection_epoch: ConnectionEpoch) -> Self {
        Self {
            connection_epoch,
            next_state_id: 1,
            latest_generation: None,
            latest_document_epochs: BTreeMap::new(),
            latest_captured_to: BTreeMap::new(),
            invalidations: Vec::new(),
        }
    }

    /// The connection generation of this builder.
    #[must_use]
    pub fn connection_epoch(&self) -> ConnectionEpoch {
        self.connection_epoch
    }

    /// The last accepted capture generation.
    #[must_use]
    pub fn latest_generation(&self) -> Option<u64> {
        self.latest_generation
    }

    /// Records an invalidation signal.
    ///
    /// A capture that started before this signal will be marked dirty.
    pub fn note_invalidation(
        &mut self,
        scope: Option<ScopeId>,
        at: Timestamp,
        reason: impl Into<String>,
    ) {
        self.invalidations.push(Invalidation {
            scope,
            at,
            reason: reason.into(),
        });
    }

    /// Pending invalidations, for diagnostics.
    #[must_use]
    pub fn invalidations(&self) -> &[Invalidation] {
        &self.invalidations
    }

    /// Accepts a capture and produces the next immutable state.
    ///
    /// Rejects an older generation and a document-epoch regression before any
    /// state is published.
    pub fn accept(&mut self, envelope: &CaptureEnvelope) -> Result<BuildOutcome, BuildError> {
        if let Some(latest) = self.latest_generation
            && envelope.generation <= latest
        {
            return Err(BuildError::StaleCapture {
                generation: envelope.generation,
                latest,
            });
        }

        let capture = &envelope.capture;
        self.validate_capture(capture)?;

        let documents = capture
            .documents
            .iter()
            .map(build_document)
            .collect::<Result<Vec<_>, _>>()?;
        let ax = build_ax(&capture.ax_nodes)?;

        let (scopes, dirty_scopes) = self.scope_statuses(capture);

        let sequence =
            u32::try_from(self.next_state_id).map_err(|_| BuildError::StateIdExhausted)?;
        let raw = (self.connection_epoch.get() << 32) | u64::from(sequence);
        let state_id = StateId::new(raw);
        self.next_state_id = self
            .next_state_id
            .checked_add(1)
            .ok_or(BuildError::StateIdExhausted)?;

        let state = CanonicalState::new(
            state_id,
            self.connection_epoch,
            documents,
            ax,
            scopes,
            capture.issues.clone(),
        );

        self.latest_generation = Some(envelope.generation);
        for document in &capture.documents {
            let route = (document.target, document.frame);
            self.latest_document_epochs
                .insert(route, document.document_epoch);
            self.latest_captured_to.insert(route, capture.captured_to);
        }

        // Signals up to the end of this capture have already been accounted
        // for. Later signals stay pending for the next capture.
        self.invalidations
            .retain(|invalidation| invalidation.at > capture.captured_to);

        Ok(BuildOutcome {
            state,
            dirty_scopes,
        })
    }

    fn validate_capture(&self, capture: &PageCapture) -> Result<(), BuildError> {
        if capture.connection_epoch != self.connection_epoch {
            return Err(BuildError::WrongConnectionEpoch {
                captured: capture.connection_epoch,
                expected: self.connection_epoch,
            });
        }
        if capture.captured_from > capture.captured_to {
            return Err(BuildError::InvalidInterval {
                from: capture.captured_from,
                to: capture.captured_to,
            });
        }

        let mut routes = BTreeSet::new();
        for document in &capture.documents {
            let route = (document.target, document.frame);
            if !routes.insert(route) {
                return Err(BuildError::DuplicateDocument {
                    target: document.target,
                    frame: document.frame,
                });
            }
            if let Some(latest) = self.latest_document_epochs.get(&route)
                && document.document_epoch < *latest
            {
                return Err(BuildError::EpochRegressed {
                    target: document.target,
                    frame: document.frame,
                    captured: document.document_epoch,
                    latest: *latest,
                });
            }
            if let Some(latest_end) = self.latest_captured_to.get(&route)
                && capture.captured_from < *latest_end
            {
                return Err(BuildError::OutOfOrderCapture {
                    target: document.target,
                    frame: document.frame,
                    started: capture.captured_from,
                    latest_end: *latest_end,
                });
            }
        }
        Ok(())
    }

    fn scope_statuses(
        &self,
        capture: &PageCapture,
    ) -> (BTreeMap<ScopeId, ScopeStatus>, Vec<ScopeId>) {
        let mut scopes = BTreeMap::new();
        let mut dirty_scopes = Vec::new();
        for (scope, coverage) in &capture.scopes {
            let coverage = *coverage;
            let dirty_at = self
                .invalidations
                .iter()
                .filter(|invalidation| {
                    invalidation.at >= capture.captured_from
                        && invalidation
                            .scope
                            .as_ref()
                            .is_none_or(|invalidated| invalidated == scope)
                })
                .map(|invalidation| invalidation.at)
                .max();

            let freshness = match coverage {
                Coverage::Unobserved | Coverage::Unsupported => Freshness::Unknown,
                Coverage::Partial | Coverage::CompleteInScope => match dirty_at {
                    Some(at) => {
                        dirty_scopes.push(scope.clone());
                        Freshness::Dirty { checked_at: at }
                    }
                    None => Freshness::Observed {
                        checked_at: capture.captured_to,
                    },
                },
            };
            scopes.insert(
                scope.clone(),
                ScopeStatus::new(
                    coverage,
                    freshness,
                    capture.consistency,
                    Source::DomSnapshot,
                    capture.captured_from,
                    capture.captured_to,
                ),
            );
        }
        (scopes, dirty_scopes)
    }
}

fn build_document(capture: &DocumentCapture) -> Result<DocumentState, BuildError> {
    let parents: Vec<Option<NodeIndex>> = capture.nodes.iter().map(|node| node.parent).collect();
    FlatTree::from_parents(&parents).map_err(|source| BuildError::InvalidTopology {
        target: capture.target,
        frame: capture.frame,
        source,
    })?;

    let mut backend_ids = BTreeSet::new();
    for node in &capture.nodes {
        if !backend_ids.insert(node.backend_node_id) {
            return Err(BuildError::DuplicateBackendNode {
                target: capture.target,
                frame: capture.frame,
                backend_node_id: node.backend_node_id,
            });
        }
    }

    let nodes = capture
        .nodes
        .iter()
        .map(|node| DomNode {
            node_ref: NodeRef::new(
                capture.target,
                capture.frame,
                capture.document_epoch,
                node.backend_node_id,
            ),
            node_type: node.node_type,
            node_name: node.node_name.clone(),
            node_value: node.node_value.clone(),
            attributes: node.attributes.clone(),
            ax_node_id: node.ax_node_id.clone(),
            layout: node.layout,
            computed_style: node.computed_style.clone(),
        })
        .collect();

    Ok(DocumentState::new(
        capture.target,
        capture.frame,
        capture.document_epoch,
        capture.url.clone(),
        capture.title.clone(),
        nodes,
        parents,
    ))
}

fn build_ax(captures: &[AxNodeCapture]) -> Result<AxForest, BuildError> {
    let mut keys = BTreeSet::new();
    let mut by_id = BTreeMap::new();
    for (index, capture) in captures.iter().enumerate() {
        let index = u32::try_from(index).expect("AX forest fits the u32 index space");
        let key = (capture.target, capture.frame, capture.ax_id.clone());
        if !keys.insert(key) {
            return Err(BuildError::DuplicateAxId {
                ax_id: capture.ax_id.clone(),
            });
        }
        by_id.entry(capture.ax_id.clone()).or_insert(index);
    }

    let mut nodes: Vec<AxNode> = captures
        .iter()
        .map(|capture| AxNode {
            target: capture.target,
            frame: capture.frame,
            ax_id: capture.ax_id.clone(),
            parent: None,
            children: Vec::new(),
            ignored: capture.ignored,
            role: capture.role.clone(),
            name: capture.name.clone(),
            description: capture.description.clone(),
            backend_node_id: capture.backend_node_id,
            properties: capture.properties.clone(),
        })
        .collect();

    let index_by_key: BTreeMap<(Option<TargetId>, Option<FrameId>, String), u32> = captures
        .iter()
        .enumerate()
        .map(|(index, capture)| {
            (
                (capture.target, capture.frame, capture.ax_id.clone()),
                u32::try_from(index).expect("AX forest fits the u32 index space"),
            )
        })
        .collect();

    let mut issues = Vec::new();
    for (index, capture) in captures.iter().enumerate() {
        let Some(parent_id) = &capture.parent_id else {
            continue;
        };
        let parent_key = (capture.target, capture.frame, parent_id.clone());
        let Some(parent) = index_by_key.get(&parent_key).copied() else {
            issues.push(AxIssue {
                ax_id: capture.ax_id.clone(),
                parent_id: parent_id.clone(),
            });
            continue;
        };
        if parent == u32::try_from(index).expect("AX forest fits the u32 index space") {
            issues.push(AxIssue {
                ax_id: capture.ax_id.clone(),
                parent_id: "self".to_owned(),
            });
            continue;
        }
        nodes[index].parent = Some(parent);
        nodes[parent as usize]
            .children
            .push(u32::try_from(index).expect("AX forest fits the u32 index space"));
    }

    // A cycle is never a valid forest. Break it at the repeated node and keep
    // the issue visible instead of hanging a projector that walks parents.
    for index in 0..nodes.len() {
        let mut seen = BTreeSet::new();
        let mut current = Some(u32::try_from(index).expect("AX forest fits u32"));
        while let Some(node_index) = current {
            if !seen.insert(node_index) {
                let ax_id = nodes[node_index as usize].ax_id.clone();
                nodes[node_index as usize].parent = None;
                nodes[node_index as usize].children.clear();
                issues.push(AxIssue {
                    ax_id,
                    parent_id: "cycle".to_owned(),
                });
                break;
            }
            current = nodes[node_index as usize].parent;
        }
    }

    Ok(AxForest::new(nodes, by_id, issues))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::capture::{
        AxNodeCapture, CaptureIssue, CaptureIssueKind, DomNodeCapture, NodeType, PageCapture, Rect,
    };
    use crate::coverage::{Consistency, Coverage};
    use crate::tree::Topology;

    fn node(
        backend_node_id: u64,
        parent: Option<NodeIndex>,
        node_type: NodeType,
        name: &str,
    ) -> DomNodeCapture {
        DomNodeCapture {
            backend_node_id,
            parent,
            node_type,
            node_name: name.to_owned(),
            node_value: None,
            attributes: BTreeMap::new(),
            ax_node_id: None,
            layout: Some(Rect {
                x: 0.0,
                y: 0.0,
                width: 100.0,
                height: 20.0,
            }),
            computed_style: BTreeMap::new(),
        }
    }

    fn capture(epoch: u64) -> PageCapture {
        let mut html = node(1, None, NodeType::Document, "#document");
        html.ax_node_id = Some("ax-1".to_owned());
        let mut div = node(2, Some(0), NodeType::Element, "DIV");
        div.attributes.insert("id".to_owned(), "root".to_owned());
        let mut button = node(3, Some(1), NodeType::Element, "BUTTON");
        button
            .attributes
            .insert("aria-label".to_owned(), "Save".to_owned());
        button.ax_node_id = Some("ax-2".to_owned());

        let mut scopes = BTreeMap::new();
        scopes.insert(ScopeId::from("page"), Coverage::CompleteInScope);

        PageCapture {
            connection_epoch: ConnectionEpoch::new(1),
            captured_from: Timestamp::from_millis(10),
            captured_to: Timestamp::from_millis(20),
            consistency: Consistency::BestEffort,
            documents: vec![DocumentCapture {
                target: TargetId::new(1),
                frame: FrameId::new(1),
                document_epoch: DocumentEpoch::new(epoch),
                url: "https://example.test/".to_owned(),
                title: "Fixture".to_owned(),
                nodes: vec![html, div, button],
            }],
            ax_nodes: vec![
                AxNodeCapture {
                    target: None,
                    frame: None,
                    ax_id: "ax-1".to_owned(),
                    parent_id: None,
                    ignored: false,
                    role: Some("RootWebArea".to_owned()),
                    name: Some("Fixture".to_owned()),
                    description: None,
                    backend_node_id: Some(1),
                    properties: BTreeMap::new(),
                },
                AxNodeCapture {
                    target: None,
                    frame: None,
                    ax_id: "ax-2".to_owned(),
                    parent_id: Some("ax-1".to_owned()),
                    ignored: false,
                    role: Some("button".to_owned()),
                    name: Some("Save".to_owned()),
                    description: None,
                    backend_node_id: Some(3),
                    properties: BTreeMap::new(),
                },
            ],
            scopes,
            issues: Vec::new(),
        }
    }

    fn envelope(generation: u64, epoch: u64) -> CaptureEnvelope {
        CaptureEnvelope {
            generation,
            capture: capture(epoch),
        }
    }

    #[test]
    fn builds_an_immutable_state_with_refs_and_ax() {
        let mut builder = StateBuilder::new(ConnectionEpoch::new(1));
        let outcome = builder.accept(&envelope(1, 1)).expect("valid capture");
        let state = outcome.state.clone();

        assert_eq!(state.id(), StateId::new((1 << 32) | 1));
        assert_eq!(state.connection_epoch(), ConnectionEpoch::new(1));
        assert_eq!(state.documents().len(), 1);

        let document = &state.documents()[0];
        assert_eq!(document.url(), "https://example.test/");
        assert_eq!(document.nodes().len(), 3);
        assert_eq!(document.topology().children(0), vec![1]);
        assert_eq!(document.topology().children(1), vec![2]);

        let button = &document.nodes()[2];
        assert_eq!(button.attributes["aria-label"], "Save");
        assert_eq!(
            button.node_ref,
            NodeRef::new(TargetId::new(1), FrameId::new(1), DocumentEpoch::new(1), 3)
        );
        assert_eq!(
            state
                .node(button.node_ref)
                .map(|node| node.node_name.as_str()),
            Some("BUTTON")
        );

        assert_eq!(state.ax().nodes().len(), 2);
        assert_eq!(state.ax().by_id("ax-2").expect("AX node").parent, Some(0));
        assert_eq!(state.ax().nodes()[0].children, vec![1]);
        assert!(!outcome.requires_retry());
        assert_eq!(builder.latest_generation(), Some(1));
    }

    #[test]
    fn rejects_stale_capture_generations() {
        let mut builder = StateBuilder::new(ConnectionEpoch::new(1));
        builder.accept(&envelope(2, 1)).expect("newer capture");
        let error = builder
            .accept(&envelope(1, 1))
            .expect_err("older generation");
        assert!(matches!(
            error,
            BuildError::StaleCapture {
                generation: 1,
                latest: 2
            }
        ));

        let error = builder
            .accept(&envelope(2, 1))
            .expect_err("duplicate generation");
        assert!(matches!(error, BuildError::StaleCapture { .. }));
    }

    #[test]
    fn rejects_document_epoch_regression() {
        let mut builder = StateBuilder::new(ConnectionEpoch::new(1));
        builder.accept(&envelope(1, 2)).expect("first epoch");
        let error = builder.accept(&envelope(2, 1)).expect_err("older document");
        assert!(matches!(error, BuildError::EpochRegressed { .. }));
    }

    #[test]
    fn invalidation_during_capture_marks_scope_dirty() {
        let mut builder = StateBuilder::new(ConnectionEpoch::new(1));
        builder.note_invalidation(
            Some(ScopeId::from("page")),
            Timestamp::from_millis(15),
            "dom childList mutation",
        );

        let outcome = builder.accept(&envelope(1, 1)).expect("capture");
        assert_eq!(outcome.dirty_scopes, vec![ScopeId::from("page")]);
        assert!(outcome.requires_retry());
        assert_eq!(
            outcome.state.scopes()[&ScopeId::from("page")].freshness,
            Freshness::Dirty {
                checked_at: Timestamp::from_millis(15)
            }
        );

        // A later capture starts after the signal, so it is clean and the
        // signal is pruned.
        let outcome = builder
            .accept(&CaptureEnvelope {
                generation: 2,
                capture: PageCapture {
                    connection_epoch: ConnectionEpoch::new(1),
                    captured_from: Timestamp::from_millis(30),
                    captured_to: Timestamp::from_millis(40),
                    ..capture(1)
                },
            })
            .expect("later capture");
        assert!(!outcome.requires_retry());
        assert!(
            outcome.state.scopes()[&ScopeId::from("page")]
                .freshness
                .is_observed()
        );
        assert_eq!(builder.invalidations(), []);
    }

    #[test]
    fn invalidation_after_capture_still_marks_state_dirty() {
        let mut builder = StateBuilder::new(ConnectionEpoch::new(1));
        builder.note_invalidation(None, Timestamp::from_millis(25), "late AX update");
        let outcome = builder.accept(&envelope(1, 1)).expect("capture");
        assert!(outcome.requires_retry());
        assert_eq!(outcome.dirty_scopes, vec![ScopeId::from("page")]);
    }

    #[test]
    fn rejects_a_capture_from_another_connection_epoch() {
        let mut builder = StateBuilder::new(ConnectionEpoch::new(2));
        let error = builder
            .accept(&envelope(1, 1))
            .expect_err("wrong connection epoch");
        assert!(matches!(error, BuildError::WrongConnectionEpoch { .. }));
    }

    #[test]
    fn rejects_an_older_capture_that_overlaps_the_newer_one() {
        let mut builder = StateBuilder::new(ConnectionEpoch::new(1));
        builder.accept(&envelope(5, 1)).expect("newer capture");
        let mut older = envelope(6, 1);
        older.capture.captured_from = Timestamp::from_millis(5);
        older.capture.captured_to = Timestamp::from_millis(15);
        let error = builder.accept(&older).expect_err("older capture");
        assert!(matches!(error, BuildError::OutOfOrderCapture { .. }));
    }

    #[test]
    fn unobserved_and_unsupported_scopes_are_not_fresh() {
        let mut builder = StateBuilder::new(ConnectionEpoch::new(1));
        let mut envelope = envelope(1, 1);
        envelope
            .capture
            .scopes
            .insert(ScopeId::from("unobserved"), Coverage::Unobserved);
        envelope
            .capture
            .scopes
            .insert(ScopeId::from("unsupported"), Coverage::Unsupported);
        let state = builder.accept(&envelope).expect("state").state;

        let unobserved = state
            .scopes()
            .get(&ScopeId::from("unobserved"))
            .expect("status");
        assert_eq!(unobserved.coverage, Coverage::Unobserved);
        assert_eq!(unobserved.freshness, Freshness::Unknown);
        let unsupported = state
            .scopes()
            .get(&ScopeId::from("unsupported"))
            .expect("status");
        assert_eq!(unsupported.coverage, Coverage::Unsupported);
        assert_eq!(unsupported.freshness, Freshness::Unknown);
    }

    #[test]
    fn rejects_bad_topology_and_duplicate_backend_ids() {
        let mut bad_topology = capture(1);
        bad_topology.documents[0].nodes[1].parent = Some(2);
        let mut builder = StateBuilder::new(ConnectionEpoch::new(1));
        let error = builder
            .accept(&CaptureEnvelope {
                generation: 1,
                capture: bad_topology,
            })
            .expect_err("bad topology");
        assert!(matches!(error, BuildError::InvalidTopology { .. }));

        let mut duplicate = capture(1);
        duplicate.documents[0].nodes[2].backend_node_id = 2;
        let mut builder = StateBuilder::new(ConnectionEpoch::new(1));
        let error = builder
            .accept(&CaptureEnvelope {
                generation: 1,
                capture: duplicate,
            })
            .expect_err("duplicate backend id");
        assert!(matches!(error, BuildError::DuplicateBackendNode { .. }));
    }

    #[test]
    fn keeps_unsupported_frames_visible() {
        let mut capture = capture(1);
        capture.issues.push(CaptureIssue {
            scope: Some(ScopeId::from("frame-2")),
            kind: CaptureIssueKind::UnsupportedFrame,
            reason: "OOPIF target has no attached session".to_owned(),
        });
        let state = StateBuilder::new(ConnectionEpoch::new(1))
            .accept(&CaptureEnvelope {
                generation: 1,
                capture,
            })
            .expect("capture")
            .state;
        assert_eq!(state.issues().len(), 1);
        assert_eq!(state.issues()[0].kind, CaptureIssueKind::UnsupportedFrame);
    }
}
