//! Library-level tests for the plan-driven QA runner.
//!
//! The plan runner is a harness feature, not an MCP tool. These tests drive
//! `BrowserSession::run_plan` directly against a mock adapter.

use std::collections::BTreeMap;

use adapter_api::mock::MockAdapter;
use adapter_api::{TargetInfo, TargetKind, TargetValidation, ValidatedMaterial, WaitOutcome};
use state_core::capture::{DocumentCapture, DomNodeCapture, NodeType, PageCapture, Rect};
use state_core::coverage::{Consistency, Coverage, ScopeId, Timestamp};
use state_core::ids::{ConnectionEpoch, DocumentEpoch, FrameId, TargetId};
use state_harness::session::{BrowserSession, PlanStep, PlanTarget};

fn node(
    backend: u64,
    parent: Option<u32>,
    node_type: NodeType,
    name: &str,
    attrs: &[(&str, &str)],
) -> DomNodeCapture {
    DomNodeCapture {
        backend_node_id: backend,
        parent,
        node_type,
        node_name: name.to_owned(),
        node_value: (node_type == NodeType::Text).then(|| name.to_owned()),
        attributes: attrs
            .iter()
            .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
            .collect(),
        ax_node_id: None,
        layout: Some(Rect {
            x: 0.0,
            y: 0.0,
            width: 120.0,
            height: 30.0,
        }),
        computed_style: BTreeMap::new(),
        click_listener: None,
    }
}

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
            title: "Fixture".to_owned(),
            nodes: vec![
                node(1, None, NodeType::Document, "#document", &[]),
                node(
                    2,
                    Some(0),
                    NodeType::Element,
                    "FORM",
                    &[("aria-label", "Search")],
                ),
                node(
                    3,
                    Some(1),
                    NodeType::Element,
                    "INPUT",
                    &[("aria-label", "Destination"), ("name", "dest")],
                ),
                node(
                    4,
                    Some(1),
                    NodeType::Element,
                    "BUTTON",
                    &[("aria-label", "Search")],
                ),
            ],
        }],
        ax_nodes: Vec::new(),
        scopes: [(ScopeId::from("page"), Coverage::CompleteInScope)]
            .into_iter()
            .collect(),
        evidence: BTreeMap::default(),
        issues: Vec::new(),
    }
}

fn adapter(capture: PageCapture) -> MockAdapter {
    let mut adapter = MockAdapter::new().with_target(TargetInfo {
        target: TargetId::new(1),
        kind: TargetKind::Page,
        url: "about:blank".to_owned(),
        title: "blank".to_owned(),
    });
    adapter = adapter.with_capture(capture);
    for _ in 0..2 {
        adapter.push_wait(WaitOutcome {
            satisfied: true,
            timed_out: false,
            last_value: Some("complete".to_owned()),
        });
    }
    adapter.push_validation(TargetValidation {
        material: ValidatedMaterial {
            role: Some("textbox".to_owned()),
            name: Some("Destination".to_owned()),
            ..ValidatedMaterial::default()
        },
        exists: true,
        route_matches: true,
        attached: true,
        hit: None,
        checked_at: Timestamp::from_millis(3),
    });
    adapter
}

fn target(role: &str, name: &str, action: &str) -> PlanTarget {
    PlanTarget {
        role: Some(role.to_owned()),
        name: Some(name.to_owned()),
        region: None,
        action: Some(action.to_owned()),
    }
}

#[test]
fn plan_runs_navigate_and_fill_by_semantic_target() {
    let mut session = BrowserSession::new(Box::new(adapter(capture())), ConnectionEpoch::new(1));
    let run = session.run_plan(&[
        PlanStep {
            navigate: Some("https://example.test/".to_owned()),
            target: None,
            value: None,
            key: None,
            code: None,
            expected: None,
            wait_ms: None,
            skip_if_expected: false,
        },
        PlanStep {
            navigate: None,
            target: Some(target("textbox", "Destination", "fill")),
            value: Some("Osaka".to_owned()),
            key: None,
            code: None,
            expected: Some("Search".to_owned()),
            wait_ms: None,
            skip_if_expected: false,
        },
    ]);
    assert_eq!(run.completed, 2, "{run:?}");
    assert_eq!(run.total, 2);
    assert_eq!(run.steps[1].dispatch.as_deref(), Some("acknowledged"));
    assert_eq!(run.steps[1].expected_observed, Some(true));
}

#[test]
fn plan_skips_a_step_whose_expected_text_is_present() {
    let mut session = BrowserSession::new(Box::new(adapter(capture())), ConnectionEpoch::new(1));
    session.observe_state().expect("state");
    let run = session.run_plan(&[PlanStep {
        navigate: None,
        target: Some(target("button", "Search", "click")),
        value: None,
        key: None,
        code: None,
        expected: Some("Search".to_owned()),
        wait_ms: None,
        skip_if_expected: true,
    }]);
    assert_eq!(run.completed, 1, "{run:?}");
    assert_eq!(run.steps[0].status, "skipped");
    assert_eq!(run.steps[0].expected_observed, Some(true));
}

#[test]
fn plan_stops_on_an_ambiguous_target() {
    let mut page = capture();
    page.documents[0].nodes.push(node(
        10,
        Some(0),
        NodeType::Element,
        "BUTTON",
        &[("aria-label", "Search")],
    ));
    let mut session = BrowserSession::new(Box::new(adapter(page)), ConnectionEpoch::new(1));
    session.observe_state().expect("state");
    let run = session.run_plan(&[PlanStep {
        navigate: None,
        target: Some(target("button", "Search", "click")),
        value: None,
        key: None,
        code: None,
        expected: None,
        wait_ms: None,
        skip_if_expected: false,
    }]);
    assert_eq!(run.completed, 0, "{run:?}");
    assert!(
        run.stopped_reason
            .as_deref()
            .is_some_and(|reason| reason.contains("matched 2")),
        "{run:?}"
    );
    assert_eq!(run.candidates.len(), 2, "{run:?}");
}
