//! A configurable adapter for core tests and contract checks.

use std::collections::{BTreeMap, VecDeque};

use state_core::capture::{PageCapture, ScopeEvidence};
use state_core::coverage::{DataKind, Timestamp};
use state_core::ids::{NodeRef, TargetId};

use crate::{
    AdapterError, AdapterEvent, BrowserAdapter, Capabilities, Capability, CaptureRequest,
    DispatchReceipt, DispatchRequest, EvalOutcome, EvalWorld, FrameInfo, Support, TargetInfo,
    TargetValidation, WaitOutcome, WaitPredicate,
};

/// A scripted adapter. It never touches a browser.
#[derive(Clone, Debug)]
pub struct MockAdapter {
    capabilities: Capabilities,
    targets: Vec<TargetInfo>,
    frames: BTreeMap<TargetId, Vec<FrameInfo>>,
    capture: Option<PageCapture>,
    capture_after_dispatch: Option<PageCapture>,
    capture_calls: u64,
    capture_errors: VecDeque<Option<AdapterError>>,
    events: Vec<AdapterEvent>,
    capture_events: Vec<AdapterEvent>,
    capture_events_once: Vec<AdapterEvent>,
    validations: VecDeque<TargetValidation>,
    click_points: VecDeque<crate::LiveClickPoint>,
    click_point_calls: usize,
    dispatches: Vec<DispatchRequest>,
    scrolls: Vec<NodeRef>,
    dispatch_error: Option<AdapterError>,
    navigations: Vec<(TargetId, String)>,
    waits: VecDeque<WaitOutcome>,
    eval_results: VecDeque<EvalOutcome>,
}

impl MockAdapter {
    /// Creates an empty mock with a full Stage 1 capability report.
    #[must_use]
    pub fn new() -> Self {
        let mut capabilities = Capabilities::new();
        for capability in [
            Capability::Targets,
            Capability::Frames,
            Capability::DomSnapshot,
            Capability::Accessibility,
            Capability::Layout,
            Capability::DomEvents,
            Capability::AccessibilityEvents,
            Capability::NodeValidation,
            Capability::HitTest,
            Capability::PointerInput,
            Capability::KeyboardInput,
            Capability::Navigation,
            Capability::Waits,
            Capability::OopifRouting,
            Capability::JavaScript,
        ] {
            capabilities.support(capability);
        }
        Self {
            capabilities,
            targets: Vec::new(),
            frames: BTreeMap::new(),
            capture: None,
            capture_after_dispatch: None,
            capture_calls: 0,
            capture_errors: VecDeque::new(),
            events: Vec::new(),
            capture_events: Vec::new(),
            capture_events_once: Vec::new(),
            validations: VecDeque::new(),
            click_points: VecDeque::new(),
            click_point_calls: 0,
            dispatches: Vec::new(),
            scrolls: Vec::new(),
            dispatch_error: None,
            navigations: Vec::new(),
            waits: VecDeque::new(),
            eval_results: VecDeque::new(),
        }
    }

    /// Sets the capability report.
    #[must_use]
    pub fn with_capabilities(mut self, capabilities: Capabilities) -> Self {
        self.capabilities = capabilities;
        self
    }

    /// Adds a target.
    #[must_use]
    pub fn with_target(mut self, target: TargetInfo) -> Self {
        self.targets.push(target);
        self
    }

    /// Adds a supported frame.
    #[must_use]
    pub fn with_frame(mut self, frame: FrameInfo) -> Self {
        self.frames.entry(frame.target).or_default().push(frame);
        self
    }

    /// Sets the capture returned by [`BrowserAdapter::capture`].
    #[must_use]
    pub fn with_capture(mut self, capture: PageCapture) -> Self {
        self.capture = Some(capture);
        self
    }

    /// Replaces the capture after the next successful dispatch.
    ///
    /// This lets a test model a page whose field values change after input
    /// without making the mock stateful in production code.
    #[must_use]
    pub fn with_capture_after_dispatch(mut self, capture: PageCapture) -> Self {
        self.capture_after_dispatch = Some(capture);
        self
    }

    /// Queues an invalidation signal.
    pub fn push_event(&mut self, event: AdapterEvent) {
        self.events.push(event);
    }

    /// Queues an invalidation signal before every capture.
    ///
    /// This simulates a page that keeps mutating, so a caller can exercise the
    /// dirty-scope policy instead of only a single race.
    pub fn push_event_on_capture(&mut self, event: AdapterEvent) {
        self.capture_events.push(event);
    }

    /// Queues an invalidation signal before the next capture only.
    pub fn push_event_on_capture_once(&mut self, event: AdapterEvent) {
        self.capture_events_once.push(event);
    }

    /// Queues a validation result.
    pub fn push_validation(&mut self, validation: TargetValidation) {
        self.validations.push_back(validation);
    }

    /// Queues a live geometry observation; an empty queue is unsupported.
    pub fn push_click_point(&mut self, point: crate::LiveClickPoint) {
        self.click_points.push_back(point);
    }

    /// Number of live geometry samples requested.
    #[must_use]
    pub const fn click_point_calls(&self) -> usize {
        self.click_point_calls
    }

    /// Makes the next capture fail with this adapter error.
    pub fn push_capture_error(&mut self, error: AdapterError) {
        self.capture_errors.push_back(Some(error));
    }

    /// Leaves the next capture successful, so an error can be queued after it.
    pub fn push_capture_success(&mut self) {
        self.capture_errors.push_back(None);
    }

    /// Queues a wait outcome.
    pub fn push_wait(&mut self, outcome: WaitOutcome) {
        self.waits.push_back(outcome);
    }

    /// Dispatched requests, in order.
    #[must_use]
    pub fn dispatches(&self) -> &[DispatchRequest] {
        &self.dispatches
    }

    /// Nodes requested for scroll-into-view, in order.
    #[must_use]
    pub fn scrolls(&self) -> &[NodeRef] {
        &self.scrolls
    }

    /// Navigation calls, in order.
    #[must_use]
    pub fn navigations(&self) -> &[(TargetId, String)] {
        &self.navigations
    }

    /// Queues one explicit JavaScript evaluation result.
    pub fn push_eval(&mut self, outcome: EvalOutcome) {
        self.eval_results.push_back(outcome);
    }

    /// Makes the next dispatch fail with this adapter error.
    #[must_use]
    pub fn with_dispatch_error(mut self, error: AdapterError) -> Self {
        self.dispatch_error = Some(error);
        self
    }

    /// Marks a capability unsupported.
    #[must_use]
    pub fn set_unsupported(mut self, capability: Capability, reason: &str) -> Self {
        self.capabilities
            .insert(capability, Support::Unsupported(reason.to_owned()));
        self
    }
}

impl Default for MockAdapter {
    fn default() -> Self {
        Self::new()
    }
}

impl BrowserAdapter for MockAdapter {
    fn capabilities(&self) -> &Capabilities {
        &self.capabilities
    }

    fn targets(&mut self) -> Result<Vec<TargetInfo>, AdapterError> {
        self.capabilities.require(Capability::Targets)?;
        Ok(self.targets.clone())
    }

    fn frames(&mut self, target: TargetId) -> Result<Vec<FrameInfo>, AdapterError> {
        self.capabilities.require(Capability::Frames)?;
        self.frames
            .get(&target)
            .cloned()
            .ok_or(AdapterError::TargetNotFound { target })
    }

    fn capture(&mut self, request: &CaptureRequest) -> Result<PageCapture, AdapterError> {
        if let Some(Some(error)) = self.capture_errors.pop_front() {
            return Err(error);
        }
        self.capabilities.require(Capability::DomSnapshot)?;
        self.events
            .extend(std::mem::take(&mut self.capture_events_once));
        self.events.extend(self.capture_events.iter().cloned());
        let mut capture = self.capture.clone().ok_or(AdapterError::InvalidResponse {
            operation: "capture".to_owned(),
            reason: "mock has no capture configured".to_owned(),
        })?;
        let advance = self.capture_calls.saturating_mul(10);
        capture.captured_from =
            Timestamp::from_millis(capture.captured_from.as_millis().saturating_add(advance));
        capture.captured_to =
            Timestamp::from_millis(capture.captured_to.as_millis().saturating_add(advance));
        self.capture_calls = self.capture_calls.saturating_add(1);
        let mut requested = vec![DataKind::Dom];
        if request.include_accessibility {
            requested.push(DataKind::Accessibility);
        }
        if request.include_layout {
            requested.push(DataKind::Layout);
        }
        for (scope, coverage) in capture.scopes.clone() {
            let mut kinds = BTreeMap::new();
            for kind in &requested {
                kinds.insert(*kind, coverage);
            }
            capture
                .evidence
                .insert(scope, ScopeEvidence::new(requested.iter().copied(), kinds));
        }
        Ok(capture)
    }

    fn drain_events(&mut self) -> Vec<AdapterEvent> {
        std::mem::take(&mut self.events)
    }

    fn validate(
        &mut self,
        node_ref: NodeRef,
        _hit_point: Option<(f64, f64)>,
    ) -> Result<TargetValidation, AdapterError> {
        self.capabilities.require(Capability::NodeValidation)?;
        self.validations
            .pop_front()
            .ok_or(AdapterError::InvalidResponse {
                operation: format!("validate {}", node_ref.backend_node_id()),
                reason: "mock has no validation queued".to_owned(),
            })
    }

    fn live_click_point(
        &mut self,
        _node_ref: NodeRef,
    ) -> Result<crate::LiveClickPoint, AdapterError> {
        self.click_point_calls += 1;
        Ok(self
            .click_points
            .pop_front()
            .unwrap_or(crate::LiveClickPoint::Unsupported))
    }

    fn scroll_into_view(&mut self, node_ref: NodeRef) -> Result<(), AdapterError> {
        self.capabilities.require(Capability::PointerInput)?;
        self.scrolls.push(node_ref);
        Ok(())
    }

    fn dispatch(&mut self, request: &DispatchRequest) -> Result<DispatchReceipt, AdapterError> {
        let capability = match request.input {
            crate::Input::Text(_)
            | crate::Input::Fill(_)
            | crate::Input::Select { .. }
            | crate::Input::Key { .. } => Capability::KeyboardInput,
            crate::Input::Upload(_) => Capability::Upload,
            crate::Input::Drag { .. }
            | crate::Input::Click { .. }
            | crate::Input::Move { .. }
            | crate::Input::Scroll { .. } => Capability::PointerInput,
        };
        self.capabilities.require(capability)?;
        if let Some(error) = self.dispatch_error.take() {
            return Err(error);
        }
        self.dispatches.push(request.clone());
        if let Some(capture) = &self.capture_after_dispatch {
            self.capture = Some(capture.clone());
        }
        Ok(DispatchReceipt {
            acknowledged: true,
            sent_at: Timestamp::from_millis(0),
        })
    }

    fn navigate(&mut self, target: TargetId, url: &str) -> Result<(), AdapterError> {
        self.capabilities.require(Capability::Navigation)?;
        self.navigations.push((target, url.to_owned()));
        Ok(())
    }

    fn wait(&mut self, _predicate: &WaitPredicate) -> Result<WaitOutcome, AdapterError> {
        self.capabilities.require(Capability::Waits)?;
        self.waits.pop_front().ok_or(AdapterError::InvalidResponse {
            operation: "wait".to_owned(),
            reason: "mock has no wait outcome queued".to_owned(),
        })
    }

    fn evaluate(
        &mut self,
        _target: TargetId,
        _expression: &str,
        world: EvalWorld,
        _timeout_ms: u64,
    ) -> Result<EvalOutcome, AdapterError> {
        self.capabilities.require(Capability::JavaScript)?;
        Ok(self.eval_results.pop_front().unwrap_or(EvalOutcome {
            value: Some("null".to_owned()),
            exception: None,
            timed_out: false,
            world,
        }))
    }
}

#[allow(dead_code)]
#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Capability, ValidatedMaterial};
    use state_core::coverage::ScopeId;
    use state_core::ids::{ConnectionEpoch, DocumentEpoch, FrameId};

    fn empty_capture() -> PageCapture {
        PageCapture {
            connection_epoch: ConnectionEpoch::new(1),
            captured_from: Timestamp::from_millis(1),
            captured_to: Timestamp::from_millis(2),
            consistency: state_core::coverage::Consistency::BestEffort,
            documents: Vec::new(),
            ax_nodes: Vec::new(),
            scopes: [(
                ScopeId::from("page"),
                state_core::coverage::Coverage::Unobserved,
            )]
            .into_iter()
            .collect(),
            evidence: BTreeMap::default(),
            issues: Vec::new(),
        }
    }

    #[test]
    fn missing_capability_fails_explicitly() {
        let adapter = MockAdapter::new().set_unsupported(
            Capability::Accessibility,
            "accessibility was disabled in this profile",
        );
        let error = adapter
            .capabilities()
            .require(Capability::Accessibility)
            .expect_err("capability is unsupported");
        assert!(matches!(
            error,
            AdapterError::UnsupportedCapability {
                capability: Capability::Accessibility,
                ..
            }
        ));
    }

    #[test]
    fn capture_and_events_round_trip() {
        let mut adapter = MockAdapter::new().with_capture(empty_capture());
        let capture = adapter
            .capture(&CaptureRequest::initial())
            .expect("configured capture");
        assert_eq!(capture.scopes.len(), 1);

        adapter.push_event(AdapterEvent {
            at: Timestamp::from_millis(3),
            target: TargetId::new(1),
            frame: Some(FrameId::new(2)),
            document_epoch: None,
            kind: crate::AdapterEventKind::DocumentUpdated,
        });
        let events = adapter.drain_events();
        assert_eq!(events.len(), 1);
        assert_eq!(adapter.drain_events(), []);
    }

    #[test]
    fn dispatch_is_recorded_only_after_validation() {
        let mut adapter = MockAdapter::new();
        let node = NodeRef::new(TargetId::new(1), FrameId::new(2), DocumentEpoch::new(3), 4);
        adapter.push_validation(TargetValidation {
            material: ValidatedMaterial::default(),
            exists: true,
            route_matches: true,
            attached: true,
            hit: Some(node),
            checked_at: Timestamp::from_millis(5),
        });
        assert!(adapter.validate(node, None).expect("validation").exists);

        let receipt = adapter
            .dispatch(&DispatchRequest {
                node_ref: node,
                input: crate::Input::Click {
                    x: 10.0,
                    y: 20.0,
                    button: crate::MouseButton::Left,
                    count: 1,
                },
                request_id: "run1-step1".to_owned(),
            })
            .expect("dispatch");
        assert!(receipt.acknowledged);
        assert_eq!(adapter.dispatches().len(), 1);
    }
}
