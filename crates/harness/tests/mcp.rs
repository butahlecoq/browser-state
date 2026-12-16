//! Contract tests for the MCP bridge.
//!
//! The tests use `MockAdapter`, so they never launch Chromium. They cover the
//! protocol surface and the state/action boundary, including the negative cases
//! that make the opaque ids useful.

#[path = "mcp/retry.rs"]
mod retry;

use std::collections::BTreeMap;
use std::io::Cursor;

use adapter_api::mock::MockAdapter;
use adapter_api::{
    AdapterError, AdapterEvent, AdapterEventKind, EvalOutcome, EvalWorld, TargetInfo, TargetKind,
    TargetValidation, ValidatedMaterial, WaitOutcome,
};
use serde_json::{Value, json};
use state_core::capture::{
    AxNodeCapture, DocumentCapture, DomNodeCapture, NodeType, PageCapture, Rect,
};
use state_core::coverage::{Consistency, Coverage, ScopeId, Timestamp};
use state_core::ids::{ConnectionEpoch, DocumentEpoch, FrameId, NodeRef, TargetId};
use state_core::projection::FactSet;
use state_harness::session::{BrowserSession, MAX_ENTITY_ACTIONS};
use state_harness::{ActRequest, ActionOperation, ToolServer};

const STATE_ONE: u64 = (1 << 32) | 1;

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
        current_value: None,
        selected_option: None,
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

fn capture(url: &str) -> PageCapture {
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
            url: url.to_owned(),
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
        ax_nodes: vec![AxNodeCapture {
            target: None,
            frame: None,
            ax_id: "ax-button".to_owned(),
            parent_id: None,
            ignored: false,
            role: Some("button".to_owned()),
            name: Some("Search".to_owned()),
            description: None,
            backend_node_id: Some(4),
            properties: BTreeMap::new(),
        }],
        scopes: [(ScopeId::from("page"), Coverage::CompleteInScope)]
            .into_iter()
            .collect(),
        evidence: BTreeMap::default(),
        issues: Vec::new(),
    }
}

fn table_capture(url: &str) -> PageCapture {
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
            url: url.to_owned(),
            title: "Table".to_owned(),
            nodes: vec![
                node(1, None, NodeType::Document, "#document", &[]),
                node(
                    2,
                    Some(0),
                    NodeType::Element,
                    "TABLE",
                    &[("aria-label", "Daily observations")],
                ),
                node(3, Some(1), NodeType::Element, "TR", &[]),
                node(4, Some(2), NodeType::Element, "TH", &[]),
                node(5, Some(3), NodeType::Text, "Date", &[]),
                node(6, Some(2), NodeType::Element, "TH", &[]),
                node(7, Some(5), NodeType::Text, "Rain", &[]),
                node(8, Some(1), NodeType::Element, "TR", &[]),
                node(9, Some(7), NodeType::Element, "TD", &[]),
                node(10, Some(8), NodeType::Text, "Sep 7", &[]),
                node(11, Some(7), NodeType::Element, "TD", &[]),
                node(12, Some(10), NodeType::Text, "12.0", &[]),
                node(13, Some(1), NodeType::Element, "TR", &[]),
                node(14, Some(12), NodeType::Element, "TD", &[]),
                node(15, Some(13), NodeType::Text, "Sep 8", &[]),
                node(16, Some(12), NodeType::Element, "TD", &[]),
                node(17, Some(15), NodeType::Text, "0.0", &[]),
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

fn multi_action_capture(url: &str) -> PageCapture {
    let mut capture = capture(url);
    for (index, name) in ["Open", "Open details", "Open menu"].iter().enumerate() {
        let backend = 5 + index as u64;
        capture.documents[0].nodes.push(node(
            backend,
            Some(1),
            NodeType::Element,
            "BUTTON",
            &[("aria-label", name)],
        ));
        capture.ax_nodes.push(AxNodeCapture {
            target: None,
            frame: None,
            ax_id: format!("ax-{backend}"),
            parent_id: None,
            ignored: false,
            role: Some("button".to_owned()),
            name: Some((*name).to_owned()),
            description: None,
            backend_node_id: Some(backend),
            properties: BTreeMap::new(),
        });
    }
    capture
}

fn two_field_capture(url: &str, destination: &str, guests: &str) -> PageCapture {
    let mut capture = capture(url);
    capture.documents[0].nodes.push(node(
        5,
        Some(1),
        NodeType::Element,
        "INPUT",
        &[("aria-label", "Guests"), ("name", "guests")],
    ));
    for (backend, value) in [(3, destination), (5, guests)] {
        let input = capture.documents[0]
            .nodes
            .iter_mut()
            .find(|node| node.backend_node_id == backend)
            .expect("field");
        input.current_value = (!value.is_empty()).then(|| value.to_owned());
    }
    capture
}

fn text_capture() -> PageCapture {
    let mut capture = capture("https://example.test/");
    capture.documents[0].nodes.push(node(
        5,
        Some(0),
        NodeType::Element,
        "DIV",
        &[("aria-label", "Notice")],
    ));
    capture.documents[0]
        .nodes
        .push(node(6, Some(4), NodeType::Text, "Hidden body text", &[]));
    capture
}

fn adapter(capture: PageCapture) -> MockAdapter {
    MockAdapter::new()
        .with_target(TargetInfo {
            target: TargetId::new(1),
            kind: TargetKind::Page,
            url: "about:blank".to_owned(),
            title: "blank".to_owned(),
        })
        .with_capture(capture)
}

fn queue_validation(adapter: &mut MockAdapter) {
    adapter.push_validation(TargetValidation {
        material: ValidatedMaterial::default(),
        exists: true,
        route_matches: true,
        attached: true,
        hit: None,
        checked_at: Timestamp::from_millis(3),
    });
}

fn server(mut adapter: MockAdapter) -> ToolServer {
    adapter.push_wait(WaitOutcome {
        satisfied: true,
        timed_out: false,
        last_value: Some("complete".to_owned()),
    });
    ToolServer::new(BrowserSession::new(
        Box::new(adapter),
        ConnectionEpoch::new(1),
    ))
}

fn server_with_fact_set(mut adapter: MockAdapter, fact_set: FactSet) -> ToolServer {
    adapter.push_wait(WaitOutcome {
        satisfied: true,
        timed_out: false,
        last_value: Some("complete".to_owned()),
    });
    let mut session = BrowserSession::new(Box::new(adapter), ConnectionEpoch::new(1));
    session.set_fact_set(fact_set);
    ToolServer::new(session)
}

fn call(server: &mut ToolServer, id: u64, name: &str, arguments: &Value) -> Value {
    server
        .handle(&json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": "tools/call",
            "params": { "name": name, "arguments": arguments }
        }))
        .expect("response")
}

fn content_text(response: &Value) -> String {
    response["result"]["content"][0]["text"]
        .as_str()
        .expect("text content")
        .to_owned()
}

fn content_json(response: &Value) -> Value {
    serde_json::from_str(&content_text(response)).expect("json content")
}

fn action_id(snapshot: &Value, name: &str) -> u64 {
    snapshot["actions"]
        .as_array()
        .expect("actions")
        .iter()
        .find(|action| action["name"] == name)
        .unwrap_or_else(|| panic!("action {name} not found in {snapshot}"))["id"]
        .as_u64()
        .expect("action id")
}

#[test]
fn initialize_ping_and_tools_list() {
    let mut server = server(adapter(capture("https://example.test/")));
    let initialize = server
        .handle(&json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "initialize",
            "params": { "protocolVersion": "2024-11-05" }
        }))
        .expect("initialize response");
    assert_eq!(initialize["result"]["protocolVersion"], "2024-11-05");
    assert_eq!(
        initialize["result"]["serverInfo"]["name"],
        "browser-state-harness"
    );

    let ping = server
        .handle(&json!({ "jsonrpc": "2.0", "id": 2, "method": "ping" }))
        .expect("ping response");
    assert_eq!(ping["result"], json!({}));

    let list = server
        .handle(&json!({ "jsonrpc": "2.0", "id": 3, "method": "tools/list" }))
        .expect("tools/list response");
    let names = list["result"]["tools"]
        .as_array()
        .expect("tools")
        .iter()
        .map(|tool| tool["name"].as_str().expect("name"))
        .collect::<Vec<_>>();
    assert_eq!(
        names,
        [
            "state_navigate",
            "state_tabs",
            "state_snapshot",
            "state_observe",
            "state_screenshot",
            "state_interact",
            "state_scroll",
            "state_expand",
            "state_find",
            "state_entities",
            "state_plan",
            "state_read",
            "state_act",
            "state_eval",
            "state_wait",
            "state_act_batch"
        ]
    );
}

#[test]
fn browse_compat_catalog_is_opt_in() {
    let mut server = server(adapter(capture("https://example.test/")));
    server.enable_browse_compat();
    let list = server
        .handle(&json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" }))
        .expect("tools/list response");
    let names = list["result"]["tools"]
        .as_array()
        .expect("tools")
        .iter()
        .map(|tool| tool["name"].as_str().expect("name"))
        .collect::<Vec<_>>();
    for name in [
        "browse_status",
        "browse_navigate",
        "browse_snapshot",
        "browse_click",
        "browse_fill",
        "browse_select",
        "browse_eval",
        "browse_tabs",
    ] {
        assert!(names.contains(&name), "missing {name}: {names:?}");
    }
    assert!(names.contains(&"state_navigate"), "{names:?}");
}

#[test]
fn browse_compat_tools_are_rejected_by_default() {
    let mut server = server(adapter(capture("https://example.test/")));
    let response = call(&mut server, 1, "browse_status", &json!({}));
    assert_eq!(response["result"]["isError"], true, "{response}");
    assert!(
        response["result"]["content"][0]["text"]
            .as_str()
            .is_some_and(|text| text.contains("--browse-compat")),
        "{response}"
    );
}

#[test]
fn every_advertised_tool_rejects_unknown_fields_before_dispatch() {
    let mut server = server(adapter(capture("https://example.test/")));
    server.enable_browse_compat();
    let mut names = std::collections::BTreeSet::new();
    for tool in state_harness::mcp::tool_definitions_for(true) {
        let name = tool["name"].as_str().expect("name");
        assert!(names.insert(name.to_owned()), "duplicate {name}");
        assert_eq!(tool["inputSchema"]["additionalProperties"], false);
        let response = call(&mut server, 1, name, &json!({"bogus": true}));
        assert_eq!(
            response["result"]["content"][0]["text"],
            format!("unknown {name} argument bogus")
        );
    }
}

#[test]
fn rejected_compat_options_never_dispatch_or_capture() {
    let mut server = server(adapter(capture("https://example.test/")));
    server.enable_browse_compat();
    for (name, args, field) in [
        ("browse_snapshot", json!({"within":"e60"}), "within"),
        (
            "browse_navigate",
            json!({"url":"https://example.test/", "waitUntil":"bogus"}),
            "waitUntil",
        ),
        ("browse_status", json!([]), "object"),
        ("state_snapshot", Value::Null, "object"),
    ] {
        let response = call(&mut server, 1, name, &args);
        assert_eq!(response["result"]["isError"], true, "{response}");
        assert!(
            response["result"]["content"][0]["text"]
                .as_str()
                .expect("error")
                .contains(field),
            "{response}"
        );
    }
    let first = content_json(&call(
        &mut server,
        2,
        "browse_snapshot",
        &json!({"within":"body"}),
    ));
    assert_eq!(first["observation_id"], 1);
}

#[test]
fn unknown_arguments_are_rejected_consistently() {
    let mut first = server(adapter(capture("https://example.test/")));
    let response = call(&mut first, 1, "state_observe", &json!({ "bogus": true }));
    assert_eq!(response["result"]["isError"], true, "{response}");
    assert!(
        response["result"]["content"][0]["text"]
            .as_str()
            .is_some_and(|text| text.contains("unknown state_observe argument bogus")),
        "{response}"
    );

    let mut compat = server(adapter(capture("https://example.test/")));
    compat.enable_browse_compat();
    let response = call(&mut compat, 1, "browse_status", &json!({ "bogus": true }));
    assert_eq!(response["result"]["isError"], true, "{response}");
    assert!(
        response["result"]["content"][0]["text"]
            .as_str()
            .is_some_and(|text| text.contains("unknown browse_status argument bogus")),
        "{response}"
    );
}

#[test]
fn notifications_do_not_produce_a_response() {
    let mut server = server(adapter(capture("https://example.test/")));
    assert!(
        server
            .handle(&json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }))
            .is_none()
    );
}

#[test]
fn failed_navigation_returns_the_reached_state_and_reason() {
    let mut adapter = adapter(capture("https://example.test/landing"));
    adapter.push_wait(WaitOutcome {
        satisfied: false,
        timed_out: true,
        last_value: Some("loading".to_owned()),
    });
    let mut server = ToolServer::new(BrowserSession::new(
        Box::new(adapter),
        ConnectionEpoch::new(1),
    ));
    let response = call(
        &mut server,
        1,
        "state_navigate",
        &json!({ "url": "https://example.test/", "compact": false }),
    );
    assert_eq!(response["result"]["isError"], false, "{response}");
    let view = content_json(&response);
    assert_eq!(view["url"], "https://example.test/landing");
    assert_eq!(view["navigation_error"], "navigation did not complete");
    assert!(
        view["entities"]
            .as_array()
            .is_some_and(|entities| !entities.is_empty()),
        "the reached page is still described"
    );
}

#[test]
fn state_act_exposes_keyboard_operations_and_rejects_bad_arguments() {
    for (operation, input) in [
        ("press", json!({ "key": "Enter" })),
        ("type", json!({ "value": "insert" })),
    ] {
        let mut adapter = adapter(capture("https://example.test/"));
        adapter.push_validation(TargetValidation {
            material: ValidatedMaterial::default(),
            exists: true,
            route_matches: true,
            attached: true,
            hit: None,
            checked_at: Timestamp::from_millis(3),
        });
        let mut server = server(adapter);
        let view = content_json(&call(&mut server, 1, "state_snapshot", &json!({})));
        let fill = view["actions"]
            .as_array()
            .expect("actions")
            .iter()
            .find(|action| action["kind"] == "fill")
            .expect("Fill");
        let click = view["actions"]
            .as_array()
            .expect("actions")
            .iter()
            .find(|action| action["kind"] == "click")
            .expect("Click");
        let base = json!({
            "state_id": view["state_id"],
            "action_id": fill["id"],
            "operation": operation
        });
        for (changes, expected) in [
            (json!({ "operation": "unknown" }), "operation must be"),
            (
                json!({ "key": "Enter", "value": "x" }),
                "cannot be combined",
            ),
            (
                json!({ "operation": "press", "key": "Ctrl+A" }),
                "unsupported command key",
            ),
            (json!({ "operation": "press" }), "needs key"),
            (json!({ "operation": "type" }), "needs value"),
            (
                json!({ "operation": "type", "action_id": click["id"], "value": "x" }),
                "editable Fill",
            ),
            (
                json!({ "operation": "press", "key": "Tab", "modifiers": 8 }),
                "unknown state_act argument",
            ),
            (json!({ "action_id": 99999 }), "not in the current state"),
        ] {
            let mut arguments = base.clone();
            arguments
                .as_object_mut()
                .expect("object")
                .extend(changes.as_object().expect("object").clone());
            let response = call(&mut server, 2, "state_act", &arguments);
            assert_eq!(response["result"]["isError"], true, "{response}");
            assert!(
                content_text(&response).contains(expected),
                "{expected}: {response}"
            );
        }
        let mut arguments = base.clone();
        arguments
            .as_object_mut()
            .expect("object")
            .extend(input.as_object().expect("object").clone());
        let result = content_json(&call(&mut server, 3, "state_act", &arguments));
        assert_eq!(result["dispatch"], "acknowledged", "{result}");
        assert_eq!(result["effect"], "inconclusive");
        assert_ne!(result["next"]["state_id"], view["state_id"]);
        let stale = call(&mut server, 4, "state_act", &arguments);
        assert_eq!(stale["result"]["isError"], true, "{stale}");
        assert!(
            content_text(&stale).contains("not the current state"),
            "{stale}"
        );
    }
}

#[test]
fn compact_navigation_reports_the_navigation_error() {
    let mut adapter = adapter(capture("https://example.test/landing"));
    adapter.push_wait(WaitOutcome {
        satisfied: false,
        timed_out: true,
        last_value: Some("loading".to_owned()),
    });
    let mut server = ToolServer::new(BrowserSession::new(
        Box::new(adapter),
        ConnectionEpoch::new(1),
    ));
    let response = call(
        &mut server,
        1,
        "state_navigate",
        &json!({ "url": "https://example.test/", "compact": true }),
    );
    assert_eq!(response["result"]["isError"], false, "{response}");
    let view = content_json(&response);
    assert_eq!(view["url"], "https://example.test/landing");
    assert_eq!(view["navigation_error"], "navigation did not complete");
    assert!(view["surface"].is_string());
}

#[test]
fn scroll_recaptures_without_changing_the_state_contract() {
    let mut server = server(adapter(capture("https://example.test/")));
    let navigation = call(
        &mut server,
        1,
        "state_navigate",
        &json!({ "url": "https://example.test/" }),
    );
    let state_id = content_json(&navigation)["state_id"]
        .as_u64()
        .expect("state id");
    let response = call(
        &mut server,
        2,
        "state_scroll",
        &json!({ "state_id": state_id, "delta_y": 400 }),
    );
    assert_eq!(response["result"]["isError"], false, "{response}");
    let view = content_json(&response);
    assert_eq!(view["url"], "https://example.test/");
    assert!(
        view["observation_id"].as_u64().is_some_and(|id| id > 0),
        "scroll returns a fresh observation"
    );

    let stale = call(
        &mut server,
        3,
        "state_scroll",
        &json!({ "state_id": state_id, "delta_y": 400 }),
    );
    assert_eq!(stale["result"]["isError"], true);
    assert!(
        content_text(&stale).contains("not the current state"),
        "{stale}"
    );
}

#[test]
fn interactions_reject_stale_pins_and_invalid_bindings_before_recapture() {
    let mut server = server(adapter(capture("https://example.test/")));
    let view = content_json(&call(
        &mut server,
        1,
        "state_navigate",
        &json!({"url":"https://example.test/"}),
    ));
    let pin = view["state_id"].as_u64().unwrap();
    let id = &view["actions"][0]["id"];
    for (tool, args, reason) in [
        (
            "state_screenshot",
            json!({"state_id":pin+1}),
            "not the current state",
        ),
        (
            "state_interact",
            json!({"state_id":pin+1,"action_id":id,"operation":"hover"}),
            "not the current state",
        ),
        (
            "state_interact",
            json!({"state_id":pin,"action_id":id,"operation":"drag","destination_id":id}),
            "distinct endpoints",
        ),
        (
            "state_interact",
            json!({"state_id":pin,"action_id":id,"operation":"hover","destination_id":id}),
            "invalid arguments",
        ),
        (
            "state_act",
            json!({"state_id":pin,"action_id":id,"value":"x","value_from":id}),
            "choose value",
        ),
        (
            "state_act",
            json!({"state_id":pin,"action_id":id,"value_from":9999}),
            "source",
        ),
    ] {
        let response = call(&mut server, 2, tool, &args);
        assert_eq!(response["result"]["isError"], true, "{response}");
        assert!(content_text(&response).contains(reason), "{response}");
    }
    let stored = content_json(&call(
        &mut server,
        3,
        "state_observe",
        &json!({"refresh":false}),
    ));
    assert_eq!(stored["state_id"], pin);
}

#[test]
fn state_scroll_can_target_one_action() {
    let mut server = server(adapter(capture("https://example.test/")));
    let navigation = call(
        &mut server,
        1,
        "state_navigate",
        &json!({ "url": "https://example.test/", "compact": false }),
    );
    let view = content_json(&navigation);
    let state_id = view["state_id"].as_u64().expect("state id");
    let action_id = view["actions"][0]["id"].as_u64().expect("action id");

    let response = call(
        &mut server,
        2,
        "state_scroll",
        &json!({ "state_id": state_id, "action_id": action_id }),
    );
    assert_eq!(response["result"]["isError"], false, "{response}");
    let view = content_json(&response);
    assert_eq!(view["url"], "https://example.test/");

    let ambiguous = call(
        &mut server,
        3,
        "state_scroll",
        &json!({
            "state_id": view["state_id"],
            "action_id": action_id,
            "entity_id": 0
        }),
    );
    assert_eq!(ambiguous["result"]["isError"], true);

    let missing = call(
        &mut server,
        4,
        "state_scroll",
        &json!({ "state_id": view["state_id"], "action_id": 9999 }),
    );
    assert_eq!(missing["result"]["isError"], true);
    assert!(content_text(&missing).contains("not in the current state"));
}

#[test]
fn snapshot_returns_opaque_actions() {
    let mut server = server(adapter(capture("https://example.test/")));
    let response = call(&mut server, 1, "state_snapshot", &json!({}));
    assert_eq!(response["result"]["isError"], false);
    let snapshot = content_json(&response);
    assert_eq!(snapshot["state_id"], STATE_ONE);
    assert_eq!(snapshot["url"], "https://example.test/");
    let actions = snapshot["actions"].as_array().expect("actions");
    assert!(actions.iter().any(|action| action["name"] == "Search"));
    assert!(actions.iter().any(|action| action["name"] == "Destination"));
    assert!(actions.iter().all(|action| action["id"].is_number()));
    assert_eq!(snapshot["dirty_scopes"], json!([]));
}

#[test]
fn observe_returns_a_bounded_structural_view() {
    let mut server = server(adapter(capture("https://example.test/")));
    let response = call(&mut server, 1, "state_observe", &json!({}));
    assert_eq!(response["result"]["isError"], false, "{response}");
    let view = content_json(&response);
    assert_eq!(view["state_id"], STATE_ONE);
    assert_eq!(view["url"], "https://example.test/");
    assert!(view["total_actions"].as_u64().expect("total") >= 1);
    assert!(view["shown"].as_u64().expect("shown") >= 1);
    assert!(
        view["regions"]
            .as_array()
            .is_some_and(|regions| !regions.is_empty()),
        "the outline lists regions"
    );
    let surface = view["surface"].as_str().expect("surface");
    assert!(surface.contains("Search"), "{surface}");
    assert!(surface.contains("Destination"), "{surface}");
    assert!(
        !view["entities"].is_array(),
        "the compact view does not dump entities"
    );
    assert!(view["hint"].is_string());
}

#[test]
fn observe_respects_the_cap() {
    let mut server = server(adapter(capture("https://example.test/")));
    let response = call(&mut server, 1, "state_observe", &json!({ "cap": 1 }));
    assert_eq!(response["result"]["isError"], false, "{response}");
    let view = content_json(&response);
    assert_eq!(view["shown"], 1);
    let total = view["total_actions"].as_u64().expect("total");
    assert!(total > 1, "the fixture has more than one action");
}

#[test]
fn observe_carries_a_distinct_observation_id_and_envelope() {
    let mut server = server(adapter(capture("https://example.test/")));
    let response = call(&mut server, 1, "state_observe", &json!({}));
    assert_eq!(response["result"]["isError"], false, "{response}");
    let view = content_json(&response);
    assert_eq!(view["state_id"], STATE_ONE);
    let observation_id = view["observation_id"].as_u64().expect("observation id");
    assert_ne!(observation_id, STATE_ONE);
    assert_eq!(view["envelope"]["state_id"], STATE_ONE);
    assert_eq!(view["envelope"]["observation_id"], observation_id);
    assert_eq!(view["envelope"]["coverage"], "CompleteInScope");
    assert!(view["envelope"]["truncated"].is_boolean());
    assert!(view["omissions"].is_array());
}

#[test]
fn observe_cap_reports_a_hidden_action_reason_and_count() {
    let mut server = server(adapter(capture("https://example.test/")));
    let response = call(&mut server, 1, "state_observe", &json!({ "cap": 1 }));
    assert_eq!(response["result"]["isError"], false, "{response}");
    let view = content_json(&response);
    assert_eq!(view["shown"], 1);
    assert_eq!(view["envelope"]["truncated"], true);
    assert!(
        view["envelope"]["omitted_reason"]
            .as_str()
            .is_some_and(|reason| reason.contains("action cap 1")),
        "{view}"
    );
    assert!(view["envelope"]["next_cursor"].is_string());
    assert!(
        view["omissions"]
            .as_array()
            .is_some_and(|omissions| omissions.iter().any(
                |omission| omission["kind"] == "action" && omission["count"].as_u64() > Some(0)
            )),
        "{view}"
    );
}

#[test]
fn relative_delivery_reconstructs_full_views_and_expires_old_bases() {
    let make = || server(adapter(capture("https://example.test/")));
    let mut relative = make();
    let mut full = make();
    let mut prior = content_json(&call(&mut relative, 1, "state_observe", &json!({})));
    assert_eq!(
        prior,
        content_json(&call(&mut full, 1, "state_observe", &json!({})))
    );
    let expired = prior["observation_id"].clone();
    for id in 2..=3 {
        let mut next = content_json(&call(
            &mut relative,
            id,
            "state_observe",
            &json!({"applied_observation_id":prior["observation_id"]}),
        ));
        let expected = content_json(&call(&mut full, id, "state_observe", &json!({})));
        assert!(
            next.to_string().len() < expected.to_string().len(),
            "{next}"
        );
        let reuse = next.as_object_mut().unwrap().remove("reuse").unwrap();
        assert_eq!(reuse["observation_id"], prior["observation_id"]);
        for field in reuse["fields"].as_array().unwrap() {
            let key = field.as_str().unwrap();
            assert!(next.get(key).is_none());
            next[key] = prior[key].clone();
        }
        assert_eq!(next, expected);
        prior = next;
    }
    let checkpoint = content_json(&call(
        &mut relative,
        4,
        "state_observe",
        &json!({"applied_observation_id":expired}),
    ));
    assert!(checkpoint["checkpoint"].is_string());
    assert!(checkpoint["surface"].is_string());
    assert!(checkpoint["reuse"].is_null());
}

#[test]
fn relative_delivery_needs_complete_unambiguous_context() {
    for partial in [true, false] {
        let mut initial = capture("https://example.test/");
        if partial {
            initial
                .scopes
                .insert(ScopeId::from("page"), Coverage::Partial);
        }
        let mut server = server(adapter(initial));
        let page = content_json(&call(&mut server, 1, "state_snapshot", &json!({})));
        if !partial {
            let other = content_json(&call(
                &mut server,
                2,
                "state_observe",
                &json!({"refresh":false,"cap":1}),
            ));
            assert_eq!(page["observation_id"], other["observation_id"]);
        }
        let next = content_json(&call(
            &mut server,
            3,
            "state_observe",
            &json!({"applied_observation_id":page["observation_id"]}),
        ));
        assert_eq!(
            next["checkpoint"],
            if partial {
                "unsafe_base"
            } else {
                "missing_or_ambiguous_delivery"
            }
        );
        assert!(next["reuse"].is_null());
        assert!(next["surface"].is_string());
    }
}

#[test]
fn stored_observe_reuses_the_last_snapshot() {
    let mut server = server(adapter(capture("https://example.test/")));
    let snapshot = content_json(&call(&mut server, 1, "state_snapshot", &json!({})));
    let observed = content_json(&call(
        &mut server,
        2,
        "state_observe",
        &json!({ "refresh": false }),
    ));
    assert_eq!(observed["state_id"], snapshot["state_id"]);
    assert_eq!(observed["observation_id"], snapshot["observation_id"]);
    assert_eq!(observed["url"], snapshot["url"]);
    assert_eq!(observed["dirty_scopes"], snapshot["dirty_scopes"]);
    assert_eq!(observed["issues"], snapshot["issues"]);
    assert_eq!(observed["envelope"]["state_id"], snapshot["state_id"]);
}

#[test]
fn stored_observe_without_a_state_is_an_error() {
    let mut server = server(adapter(capture("https://example.test/")));
    let response = call(
        &mut server,
        1,
        "state_observe",
        &json!({ "refresh": false }),
    );
    assert_eq!(response["result"]["isError"], true, "{response}");
}

#[test]
fn expand_cursor_continues_the_previous_page() {
    let mut server = server(adapter(capture("https://example.test/")));
    let first = content_json(&call(&mut server, 1, "state_observe", &json!({ "cap": 1 })));
    let cursor = first["envelope"]["next_cursor"]
        .as_str()
        .expect("continuation cursor")
        .to_owned();
    let next = content_json(&call(
        &mut server,
        2,
        "state_expand",
        &json!({ "cursor": cursor, "cap": 1 }),
    ));
    assert_eq!(next["state_id"], first["state_id"]);
    assert_eq!(next["cursor"], cursor);
    assert_eq!(next["shown"], 1);
    assert_ne!(next["surface"], first["surface"]);
}

#[test]
fn a_region_expansion_does_not_mint_a_global_cursor() {
    let mut server = server(adapter(capture("https://example.test/")));
    let observed = content_json(&call(&mut server, 1, "state_observe", &json!({})));
    let region = observed["regions"]
        .as_array()
        .expect("regions")
        .iter()
        .find(|region| region["actions"].as_u64().unwrap_or(0) > 1)
        .expect("region with more than one action")["id"]
        .clone();
    let view = content_json(&call(
        &mut server,
        2,
        "state_expand",
        &json!({ "region": region, "cap": 1 }),
    ));
    assert!(view["matched"].as_u64().unwrap_or(0) > 1, "{view}");
    assert_eq!(view["shown"], 1);
    assert!(view["envelope"]["next_cursor"].is_null(), "{view}");
}

#[test]
fn expand_cursor_does_not_cross_a_new_observation() {
    let mut server = server(adapter(capture("https://example.test/")));
    let first = content_json(&call(&mut server, 1, "state_observe", &json!({ "cap": 1 })));
    let cursor = first["envelope"]["next_cursor"]
        .as_str()
        .expect("continuation cursor")
        .to_owned();
    let second = content_json(&call(&mut server, 2, "state_snapshot", &json!({})));
    assert_ne!(second["state_id"], first["state_id"]);
    let stale = call(&mut server, 3, "state_expand", &json!({ "cursor": cursor }));
    assert_eq!(stale["result"]["isError"], true, "{stale}");
    assert!(
        stale["result"]["content"][0]["text"]
            .as_str()
            .is_some_and(|message| message.contains("CURSOR_MISMATCH")),
        "{stale}"
    );
}

#[test]
fn observe_reports_a_capture_gap() {
    let mut capture = capture("https://example.test/");
    capture.documents.clear();
    capture.ax_nodes.clear();
    let mut server = server(adapter(capture));
    let view = content_json(&call(&mut server, 1, "state_observe", &json!({})));
    assert!(
        view["issues"]
            .as_array()
            .is_some_and(|issues| !issues.is_empty()),
        "{view}"
    );
    assert_ne!(view["envelope"]["coverage"], "CompleteInScope", "{view}");
}

#[test]
fn observe_uses_the_captured_scope_not_a_hardcoded_page_scope() {
    let mut capture = capture("https://example.test/");
    capture.scopes = [(ScopeId::from("orders"), Coverage::CompleteInScope)]
        .into_iter()
        .collect();
    let mut server = server(adapter(capture));
    let view = content_json(&call(&mut server, 1, "state_observe", &json!({})));
    assert_eq!(view["envelope"]["scope"], "orders");
    assert_eq!(view["envelope"]["coverage"], "CompleteInScope");
}

#[test]
fn observe_reports_partial_coverage_in_the_envelope() {
    let mut capture = capture("https://example.test/");
    capture
        .scopes
        .insert(ScopeId::from("page"), Coverage::Partial);
    let mut server = server(adapter(capture));
    let view = content_json(&call(&mut server, 1, "state_observe", &json!({})));
    assert_eq!(view["envelope"]["coverage"], "Partial");
}

#[test]
fn expand_by_region_returns_only_that_region() {
    let mut server = server(adapter(capture("https://example.test/")));
    let observed = content_json(&call(&mut server, 1, "state_observe", &json!({})));
    let region = observed["regions"]
        .as_array()
        .expect("regions")
        .iter()
        .find(|region| region["actions"].as_u64().unwrap_or(0) > 0)
        .expect("region with actions")["id"]
        .clone();
    let response = call(&mut server, 2, "state_expand", &json!({ "region": region }));
    assert_eq!(response["result"]["isError"], false, "{response}");
    let view = content_json(&response);
    assert_eq!(view["region"], region);
    assert!(view["matched"].as_u64().expect("matched") >= 1);
    assert!(view["query"].is_null());
    assert_ne!(view["surface"].as_str().expect("surface"), "");
}

#[test]
fn expand_by_query_matches_facts_and_labels() {
    let mut server = server(adapter(capture("https://example.test/")));
    call(&mut server, 1, "state_observe", &json!({}));
    let response = call(&mut server, 2, "state_expand", &json!({ "query": "dest" }));
    assert_eq!(response["result"]["isError"], false, "{response}");
    let view = content_json(&response);
    assert_eq!(view["query"], "dest");
    assert!(view["matched"].as_u64().expect("matched") >= 1);
    assert!(view["region"].is_null());
    let surface = view["surface"].as_str().expect("surface");
    assert_ne!(surface, "");
}

#[test]
fn expand_query_surfaces_matching_text_entities() {
    let mut server = server(adapter(capture("https://example.test/")));
    content_json(&call(&mut server, 1, "state_snapshot", &json!({})));
    let view = content_json(&call(
        &mut server,
        2,
        "state_expand",
        &json!({ "query": "Search", "cap": 10 }),
    ));
    assert!(
        view["entities"]
            .as_array()
            .is_some_and(|entities| entities.iter().any(|entity| entity["label"] == "Search")),
        "{view}"
    );
    assert!(
        view["hint"]
            .as_str()
            .is_some_and(|hint| hint.contains("text entities also match")),
        "{view}"
    );
}

#[test]
fn expand_query_reports_cap_omissions_in_the_ledger() {
    let mut server = server(adapter(multi_action_capture("https://example.test/")));
    call(&mut server, 1, "state_observe", &json!({}));
    let view = content_json(&call(
        &mut server,
        2,
        "state_expand",
        &json!({ "query": "open", "cap": 1 }),
    ));
    assert_eq!(view["matched"], 3, "{view}");
    assert_eq!(view["shown"], 1, "{view}");
    assert_eq!(view["ledger"]["captured"], 3, "{view}");
    assert_eq!(view["ledger"]["delivered"], 1, "{view}");
    assert_eq!(view["ledger"]["omitted"], 2, "{view}");
    assert_eq!(view["ledger"]["remaining"], 2, "{view}");
    assert_eq!(view["ledger"]["status"], "not_delivered", "{view}");
    let matched_omitted = view["ledger"]["matched_omitted"]
        .as_array()
        .expect("matched omissions");
    assert_eq!(
        matched_omitted
            .iter()
            .filter(|entry| entry["kind"] == "action")
            .count(),
        2,
        "{view}"
    );
    assert!(
        matched_omitted
            .iter()
            .all(|entry| entry["fetch"].as_str().is_some()),
        "{view}"
    );
}

#[test]
fn expand_query_with_no_match_is_not_an_empty_success() {
    let mut server = server(adapter(multi_action_capture("https://example.test/")));
    call(&mut server, 1, "state_observe", &json!({}));
    let view = content_json(&call(
        &mut server,
        2,
        "state_expand",
        &json!({ "query": "no such control" }),
    ));
    assert_eq!(view["matched"], 0, "{view}");
    assert_eq!(view["shown"], 0, "{view}");
    assert_eq!(view["ledger"]["captured"], 0, "{view}");
    assert_eq!(view["ledger"]["omitted"], 0, "{view}");
    assert_eq!(view["ledger"]["status"], "no_match", "{view}");
}

#[test]
fn unknown_scope_is_not_an_empty_query_success() {
    let mut capture = capture("https://example.test/");
    capture
        .scopes
        .insert(ScopeId::from("page"), Coverage::Partial);
    let mut server = server(adapter(capture));
    call(&mut server, 1, "state_observe", &json!({}));
    let view = content_json(&call(
        &mut server,
        2,
        "state_expand",
        &json!({ "query": "no such control" }),
    ));
    assert_eq!(view["matched"], 0, "{view}");
    assert_eq!(view["ledger"]["captured"], 0, "{view}");
    assert_eq!(view["ledger"]["status"], "scope_unknown", "{view}");
}

#[test]
fn expand_cursor_page_ledger_counts_only_that_page() {
    let mut server = server(adapter(multi_action_capture("https://example.test/")));
    let first = content_json(&call(&mut server, 1, "state_observe", &json!({ "cap": 1 })));
    assert_eq!(first["ledger"]["captured"], 5, "{first}");
    assert_eq!(first["ledger"]["delivered"], 1, "{first}");
    assert_eq!(first["ledger"]["omitted"], 4, "{first}");
    assert_eq!(first["ledger"]["remaining"], 4, "{first}");
    let cursor = first["envelope"]["next_cursor"]
        .as_str()
        .expect("continuation cursor")
        .to_owned();
    let second = content_json(&call(
        &mut server,
        2,
        "state_expand",
        &json!({ "cursor": cursor, "cap": 1 }),
    ));
    assert_eq!(second["ledger"]["scope"], "page", "{second}");
    assert_eq!(second["ledger"]["captured"], 4, "{second}");
    assert_eq!(second["ledger"]["delivered"], 1, "{second}");
    assert_eq!(second["ledger"]["omitted"], 3, "{second}");
    assert_eq!(second["ledger"]["remaining"], 3, "{second}");
}

#[test]
fn previews_do_not_print_facts_hidden_by_policy() {
    let mut server = server_with_fact_set(adapter(text_capture()), FactSet::Decision);
    let view = content_json(&call(&mut server, 1, "state_observe", &json!({ "cap": 8 })));
    assert!(
        !view["data"]
            .as_array()
            .expect("data previews")
            .iter()
            .any(|preview| preview["text"]
                .as_str()
                .is_some_and(|text| text.contains("Hidden body text"))),
        "{view}"
    );
    let listed = content_json(&call(
        &mut server,
        2,
        "state_entities",
        &json!({ "query": "Notice" }),
    ));
    let id = listed["entities"][0]["id"].as_u64().expect("entity id");
    let read = content_json(&call(
        &mut server,
        3,
        "state_read",
        &json!({ "entity_id": id }),
    ));
    assert!(
        read["omitted_facts"]
            .as_array()
            .expect("omissions")
            .iter()
            .any(|omission| omission["name"] == "text"),
        "{read}"
    );
}

#[test]
fn entity_pages_fit_wire_budget_and_resume_only_on_the_original_pin() {
    let mut server = server(adapter(table_capture("https://example.test/")));
    let page = content_json(&call(&mut server, 1, "state_snapshot", &json!({})));
    let state = &page["state_id"];
    let ids = (0..90).map(|i| 2 - i % 3).collect::<Vec<_>>();
    let mut seen = Vec::new();
    loop {
        let response = call(
            &mut server,
            2,
            "state_entities",
            &json!({
                "state_id":state,"entity_ids":ids,"offset":seen.len(),"include_fields":true
            }),
        );
        let view = content_json(&response);
        assert!(
            response["result"]["content"][0]["text"]
                .as_str()
                .unwrap()
                .len()
                <= 16 * 1024
        );
        assert_eq!(view["matched"], ids.len());
        assert_eq!(view["ledger"]["captured"], ids.len() - seen.len());
        assert_eq!(view["state_id"], *state);
        for entity in view["entities"].as_array().unwrap() {
            seen.push(entity["id"].as_i64().unwrap());
        }
        assert_eq!(view["ledger"]["remaining"], ids.len() - seen.len());
        if view["next_offset"].is_null() {
            break;
        }
        assert_eq!(view["next_offset"], seen.len());
        assert!(view["shown"].as_u64().unwrap() > 0);
    }
    assert_eq!(seen, ids);
    for bad in [
        json!({"query":"Sep","offset":1}),
        json!({"query":"Sep","offset":2,"state_id":state}),
        json!({"query":"Sep","offset":1,"state_id":0}),
    ] {
        assert_eq!(
            call(&mut server, 3, "state_entities", &bad)["result"]["isError"],
            true
        );
    }
}

#[test]
fn entity_query_reports_cap_omissions_in_the_ledger() {
    let mut server = server_with_fact_set(
        adapter(table_capture("https://example.test/")),
        FactSet::Decision,
    );
    call(&mut server, 1, "state_snapshot", &json!({}));
    let view = content_json(&call(
        &mut server,
        2,
        "state_entities",
        &json!({ "query": "sep", "cap": 1 }),
    ));
    assert_eq!(view["matched"], 2, "{view}");
    assert_eq!(view["shown"], 1, "{view}");
    assert_eq!(view["ledger"]["captured"], 2, "{view}");
    assert_eq!(view["ledger"]["delivered"], 1, "{view}");
    assert_eq!(view["ledger"]["omitted"], 1, "{view}");
    assert_eq!(view["ledger"]["status"], "scope_unknown", "{view}");
    let omitted = view["ledger"]["matched_omitted"]
        .as_array()
        .expect("matched omissions");
    let entity = omitted
        .iter()
        .find(|entry| entry["kind"] == "entity")
        .expect("omitted entity");
    assert_eq!(entity["key"], "entity:2", "{view}");
    assert!(
        entity["fetch"]
            .as_str()
            .is_some_and(|fetch| fetch.contains("state_entities query=sep")),
        "{view}"
    );
}

#[test]
fn entity_query_keeps_truncation_in_the_ledger() {
    let mut capture = table_capture("https://example.test/");
    let cell = capture.documents[0]
        .nodes
        .iter_mut()
        .find(|node| node.backend_node_id == 10)
        .expect("first table cell");
    cell.node_value = Some(format!("Sep 7 {}", "x".repeat(700)));
    let mut server = server_with_fact_set(adapter(capture), FactSet::Decision);
    call(&mut server, 1, "state_snapshot", &json!({}));
    let view = content_json(&call(
        &mut server,
        2,
        "state_entities",
        &json!({ "query": "sep", "cap": 10 }),
    ));
    assert!(
        view["entities"][0]["truncated_facts"]
            .as_array()
            .is_some_and(|reasons| !reasons.is_empty()),
        "{view}"
    );
    let truncated = view["ledger"]["truncated"]
        .as_array()
        .expect("ledger truncations");
    assert!(
        truncated.iter().any(|entry| {
            entry["kind"] == "truncation"
                && entry["fetch"]
                    .as_str()
                    .is_some_and(|fetch| fetch.contains("state_read entity_id"))
        }),
        "{view}"
    );
}

#[test]
fn expand_rejects_invalid_requests() {
    let mut server = server(adapter(capture("https://example.test/")));
    call(&mut server, 1, "state_observe", &json!({}));

    let both = call(
        &mut server,
        2,
        "state_expand",
        &json!({ "region": 0, "query": "search" }),
    );
    assert_eq!(both["result"]["isError"], true);
    assert!(content_text(&both).contains("exactly one"));

    let neither = call(&mut server, 3, "state_expand", &json!({}));
    assert_eq!(neither["result"]["isError"], true);
    assert!(content_text(&neither).contains("exactly one"));

    let empty = call(&mut server, 4, "state_expand", &json!({ "query": "  " }));
    assert_eq!(empty["result"]["isError"], true);
    assert!(content_text(&empty).contains("must not be empty"));

    let unknown = call(&mut server, 5, "state_expand", &json!({ "region": 9999 }));
    assert_eq!(unknown["result"]["isError"], true);
    assert!(content_text(&unknown).contains("is not in the current state"));
}

#[test]
fn expand_before_any_capture_is_rejected() {
    let mut server = server(adapter(capture("https://example.test/")));
    let response = call(
        &mut server,
        1,
        "state_expand",
        &json!({ "query": "search" }),
    );
    assert_eq!(response["result"]["isError"], true);
    assert!(content_text(&response).contains("no state is available"));
}

#[test]
fn snapshot_reports_dirty_scopes_instead_of_hiding_them() {
    let mut adapter = adapter(capture("https://example.test/"));
    adapter.push_event_on_capture(AdapterEvent {
        at: Timestamp::from_millis(u64::MAX / 2),
        target: TargetId::new(1),
        frame: Some(FrameId::new(2)),
        document_epoch: None,
        kind: AdapterEventKind::NodesUpdated,
    });
    let mut server = ToolServer::new(BrowserSession::new(
        Box::new(adapter),
        ConnectionEpoch::new(1),
    ));
    let response = call(&mut server, 1, "state_snapshot", &json!({}));
    assert_eq!(response["result"]["isError"], false, "{response}");
    let snapshot = content_json(&response);
    assert_ne!(
        snapshot["dirty_scopes"]
            .as_array()
            .expect("dirty scopes")
            .len(),
        0
    );
    let scoped = call(
        &mut server,
        10,
        "state_find",
        &json!({"state_id":snapshot["state_id"],"controlled_by":0}),
    );
    assert_eq!(scoped["result"]["isError"], true);
    assert!(
        scoped["result"]["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("fresh complete DOM"),
        "{scoped}"
    );
    let update = content_json(&call(
        &mut server,
        2,
        "state_observe",
        &json!({"base_observation_id":snapshot["observation_id"]}),
    ));
    assert!(update["delta"]["changes"].is_null());
    assert_eq!(update["delta"]["checkpoint_required"], true);
    let dirty = content_json(&call(
        &mut server,
        3,
        "state_observe",
        &json!({"applied_observation_id":update["observation_id"]}),
    ));
    assert_eq!(dirty["checkpoint"], "unsafe_base");
    assert!(dirty["reuse"].is_null());
    let rejected = content_json(&call(
        &mut server,
        4,
        "state_act",
        &json!({"state_id":0,"action_id":0}),
    ));
    assert_eq!(rejected["recovery"]["mode"], "refresh");
    assert!(rejected["recovery"].get("actions").is_none());
}

#[test]
fn plan_is_reinjected_and_updates_until_complete() {
    let mut server = server(adapter(capture("https://example.test/")));
    let set = content_json(&call(
        &mut server,
        1,
        "state_plan",
        &json!({
            "action": "set",
            "items": [
                { "text": "2020", "status": "pending" },
                { "text": "2021", "status": "done" }
            ]
        }),
    ));
    assert_eq!(set["remaining"], 1);
    assert_eq!(set["complete"], false);
    let first = set["items"][0]["id"].as_u64().expect("first id");
    let observed = content_json(&call(&mut server, 2, "state_observe", &json!({})));
    assert_eq!(observed["plan"]["remaining"], 1);
    let updated = content_json(&call(
        &mut server,
        3,
        "state_plan",
        &json!({ "action": "update", "id": first, "status": "done" }),
    ));
    assert_eq!(updated["remaining"], 0);
    assert_eq!(updated["complete"], true);
    let cleared = content_json(&call(
        &mut server,
        4,
        "state_plan",
        &json!({ "action": "clear" }),
    ));
    assert_eq!(cleared["items"].as_array().expect("items").len(), 0);
}

#[test]
fn read_uses_the_stored_projection_and_keeps_unknown_explicit() {
    let mut server = server(adapter(capture("https://example.test/")));
    let snapshot = content_json(&call(&mut server, 1, "state_snapshot", &json!({})));
    let entity = snapshot["entities"]
        .as_array()
        .expect("entities")
        .iter()
        .find(|entity| entity["label"] == "Destination")
        .expect("destination entity")
        .clone();
    let response = call(
        &mut server,
        2,
        "state_read",
        &json!({ "entity_id": entity["id"] }),
    );
    let view = content_json(&response);
    assert_eq!(view["state_id"], STATE_ONE);
    assert_eq!(view["label"], "Destination");
    assert_eq!(view["facts"]["viewport"]["kind"], "unknown");
    assert!(
        view["actions"]
            .as_array()
            .is_some_and(|actions| !actions.is_empty())
    );
}

#[test]
fn entity_action_lists_are_bounded_and_omissions_are_explicit() {
    let mut capture = capture("https://example.test/");
    let nodes = &mut capture.documents[0].nodes;
    let mut container = node(10, Some(0), NodeType::Element, "DIV", &[]);
    container.click_listener = Some(true);
    nodes.push(container);
    for index in 0..40 {
        let mut span = node(100 + index, Some(4), NodeType::Element, "SPAN", &[]);
        span.click_listener = Some(true);
        nodes.push(span);
    }
    let mut server = server(adapter(capture));
    let snapshot_response = call(&mut server, 1, "state_snapshot", &json!({}));
    let snapshot = content_json(&snapshot_response);
    assert_eq!(
        snapshot["actions"].as_array().expect("actions").len(),
        MAX_ENTITY_ACTIONS
    );
    let omitted = snapshot["actions_omitted"]
        .as_u64()
        .expect("actions omitted");
    assert!(omitted > 0);
    assert_eq!(snapshot["entities_omitted"].as_u64().unwrap_or(0), 0);
    assert!(
        snapshot["hint"]
            .as_str()
            .is_some_and(|hint| hint.contains("state_expand")),
        "{snapshot}"
    );
    let container = snapshot["entities"]
        .as_array()
        .expect("entities")
        .iter()
        .find(|entity| {
            entity["actions_omitted"]
                .as_u64()
                .is_some_and(|omitted| omitted > 0)
        })
        .expect("action-heavy container")
        .clone();
    let id = container["id"].clone();
    let entity_omitted = container["actions_omitted"]
        .as_u64()
        .expect("entity actions omitted");

    let response = call(&mut server, 2, "state_read", &json!({ "entity_id": id }));
    let view = content_json(&response);
    assert_eq!(
        view["actions"].as_array().expect("actions").len(),
        MAX_ENTITY_ACTIONS
    );
    assert_eq!(view["actions_omitted"], entity_omitted);
    assert!(
        view["actions_hint"]
            .as_str()
            .is_some_and(|hint| hint.contains("state_expand")),
        "{view}"
    );
    assert!(
        content_text(&response).len() < 20_000,
        "entity response is not bounded: {}",
        content_text(&response).len()
    );

    let listed = content_json(&call(
        &mut server,
        3,
        "state_entities",
        &json!({ "entity_ids": [id] }),
    ));
    let entity = &listed["entities"][0];
    assert_eq!(entity["actions_omitted"], entity_omitted);
    assert!(
        listed["ledger"]["entries"]
            .as_array()
            .is_some_and(|entries| entries.iter().any(|entry| {
                entry["kind"] == "action"
                    && entry["count"] == entity_omitted
                    && entry["fetch"]
                        .as_str()
                        .is_some_and(|fetch| fetch.contains("state_expand"))
            })),
        "{listed}"
    );
}

#[test]
fn read_accepts_several_entities_in_one_call() {
    let mut server = server(adapter(capture("https://example.test/")));
    let snapshot = content_json(&call(&mut server, 1, "state_snapshot", &json!({})));
    let ids = snapshot["entities"]
        .as_array()
        .expect("entities")
        .iter()
        .take(2)
        .map(|entity| entity["id"].as_u64().expect("entity id"))
        .collect::<Vec<_>>();
    assert_eq!(ids.len(), 2);
    let view = content_json(&call(
        &mut server,
        2,
        "state_read",
        &json!({ "entity_ids": ids }),
    ));
    let entities = view["entities"].as_array().expect("entities");
    assert_eq!(entities.len(), 2);
    assert_eq!(entities[0]["id"], ids[0]);
    assert_eq!(entities[1]["id"], ids[1]);

    let both = call(
        &mut server,
        3,
        "state_read",
        &json!({ "entity_id": ids[0], "entity_ids": ids }),
    );
    assert_eq!(both["result"]["isError"], true, "{both}");
}

#[test]
fn find_delivers_the_matching_control_past_the_cap_and_preserves_row_search() {
    let mut page = table_capture("https://example.test/");
    for i in 0..27 {
        let label = if i == 26 {
            "Дальше".to_owned()
        } else {
            format!("Item {i}")
        };
        page.documents[0].nodes.push(node(
            18 + i,
            Some(15),
            NodeType::Element,
            "BUTTON",
            &[("aria-label", &label)],
        ));
    }
    let mut server = server(adapter(page));
    content_json(&call(&mut server, 1, "state_snapshot", &json!({})));
    let find = |server: &mut ToolServer, name| {
        content_json(&call(
            server,
            2,
            "state_find",
            &json!({"action":"click","name":name}),
        ))
    };
    let found = find(&mut server, " ДАЛЬШЕ ");
    assert_eq!(found["matched"], 1, "{found}");
    let target = &found["candidates"][0];
    assert_eq!(target["actions"][0]["name"], "Дальше");
    assert_eq!(target["actions"].as_array().unwrap().len(), 1);
    assert_eq!(target["actions_omitted"], 26);
    let context = find(&mut server, "Sep 8");
    let row = &context["candidates"][0];
    assert_eq!(row["entity"], target["entity"]);
    assert_eq!(row["actions"][0]["name"], "Item 0");
    assert_eq!(row["actions"][23]["name"], "Item 23");
    assert_eq!(row["actions_omitted"], 3);
    assert_eq!(find(&mut server, "Sep 7")["matched"], 0);
}

#[test]
fn find_matches_readonly_property_without_confusing_equal_values_or_markup() {
    let mut page = capture("https://example.test/");
    for (i, ty) in ["text", "text", "password"].iter().enumerate() {
        let mut input = node(
            18 + i as u64,
            Some(1),
            NodeType::Element,
            "INPUT",
            &[
                ("type", ty),
                ("readonly", ""),
                ("placeholder", "Choose"),
                ("value", "Default"),
            ],
        );
        input.current_value = Some("Ten per page".to_owned());
        page.documents[0].nodes.push(input);
    }
    let mut server = server(adapter(page));
    content_json(&call(&mut server, 1, "state_snapshot", &json!({})));
    let mut lookup = |name| {
        content_json(&call(
            &mut server,
            2,
            "state_find",
            &json!({"action":"click","name":name}),
        ))
    };
    let found = lookup(" TEN per page ");
    let controls: Vec<_> = found["candidates"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|c| c["actions"].as_array().unwrap())
        .filter(|a| a["readonly_value_match"] == true)
        .collect();
    assert_eq!(controls.len(), 2, "{found}");
    assert_ne!(controls[0]["id"], controls[1]["id"]);
    assert!(controls.iter().all(|a| a.get("same_target_as").is_none()));
    assert!(
        !lookup("Default")
            .to_string()
            .contains("readonly_value_match")
    );
    assert!(!lookup("Ten").to_string().contains("readonly_value_match"));
}

#[test]
fn find_does_not_combine_a_link_name_with_a_sibling_button_role() {
    let mut page = table_capture("https://example.test/");
    for (id, tag, label) in [(18, "BUTTON", "Details"), (19, "A", "Ledger")] {
        page.documents[0].nodes.push(node(
            id,
            Some(15),
            NodeType::Element,
            tag,
            &[("aria-label", label), ("href", "/")],
        ));
    }
    let mut server = server(adapter(page));
    content_json(&call(&mut server, 1, "state_snapshot", &json!({})));
    let mut lookup = |role, name| {
        content_json(&call(
            &mut server,
            2,
            "state_find",
            &json!({"action":"click","role":role,"name":name}),
        ))
    };
    assert_eq!(lookup("link", "Ledger")["matched"], 1);
    assert_eq!(lookup("button", "Ledger")["matched"], 0);
    assert_eq!(lookup("button", "Sep 8")["matched"], 0);
}

#[test]
fn find_ranks_a_control_by_role_and_name() {
    let mut server = server(adapter(capture("https://example.test/")));
    content_json(&call(&mut server, 1, "state_snapshot", &json!({})));
    let found = content_json(&call(
        &mut server,
        2,
        "state_find",
        &json!({ "role": "button", "name": "Search" }),
    ));
    assert_eq!(found["matched"], 1, "{found}");
    assert_eq!(found["candidates"][0]["role"], "button", "{found}");
    assert_eq!(found["candidates"][0]["label"], "Search", "{found}");
    assert!(
        found["candidates"][0]["actions"]
            .as_array()
            .is_some_and(|actions| !actions.is_empty()),
        "{found}"
    );

    let missing = content_json(&call(
        &mut server,
        3,
        "state_find",
        &json!({ "name": "no such control" }),
    ));
    assert_eq!(missing["matched"], 0, "{missing}");
    assert!(
        missing["hint"]
            .as_str()
            .is_some_and(|hint| hint.contains("No entity matched")),
        "{missing}"
    );

    let invalid = call(&mut server, 4, "state_find", &json!({}));
    assert_eq!(invalid["result"]["isError"], true, "{invalid}");
}

#[test]
fn entities_list_text_only_rows_and_search_them_without_actions() {
    let mut server = server_with_fact_set(
        adapter(table_capture("https://example.test/")),
        FactSet::Decision,
    );
    let snapshot = content_json(&call(&mut server, 1, "state_snapshot", &json!({})));
    let table = snapshot["regions"]
        .as_array()
        .expect("regions")
        .iter()
        .find(|region| region["kind"] == "table")
        .expect("table region")
        .clone();
    assert_eq!(table["entities"].as_array().expect("entities").len(), 3);

    let listed = content_json(&call(
        &mut server,
        2,
        "state_entities",
        &json!({ "region": table["id"], "cap": 10 }),
    ));
    assert_eq!(listed["matched"], 3);
    assert_eq!(listed["shown"], 3);
    assert!(
        listed["entities"]
            .as_array()
            .is_some_and(|entities| entities.iter().any(|entity| {
                entity["facts"]["cells"]["value"]
                    .as_str()
                    .is_some_and(|cells| cells.contains("Sep 7 | 12.0"))
            })),
        "{listed}"
    );
    assert!(
        listed["entities"]
            .as_array()
            .is_some_and(|entities| entities
                .iter()
                .all(|entity| entity["facts"].get("fields").is_none())),
        "fields must be opt-in: {listed}"
    );

    let with_fields = content_json(&call(
        &mut server,
        7,
        "state_entities",
        &json!({ "region": table["id"], "include_fields": true, "cap": 10 }),
    ));
    assert!(
        with_fields["entities"]
            .as_array()
            .is_some_and(|entities| entities.iter().any(|entity| {
                entity["facts"]["fields"]["value"]
                    .as_str()
                    .is_some_and(|fields| {
                        fields.contains("Date=Sep 7") && fields.contains("Rain=12.0")
                    })
            })),
        "{with_fields}"
    );

    let expanded = content_json(&call(
        &mut server,
        6,
        "state_expand",
        &json!({ "region": table["id"], "cap": 10 }),
    ));
    assert_eq!(expanded["shown"], 0);
    assert!(
        expanded["hint"]
            .as_str()
            .is_some_and(|hint| hint.contains("state_entities")),
        "{expanded}"
    );

    let searched = content_json(&call(
        &mut server,
        3,
        "state_entities",
        &json!({ "query": "sep 7", "cap": 10 }),
    ));
    assert_eq!(searched["matched"], 1);
    assert_eq!(searched["entities"][0]["region"], table["id"]);

    let by_ids = content_json(&call(
        &mut server,
        4,
        "state_entities",
        &json!({ "entity_ids": [listed["entities"][1]["id"], listed["entities"][0]["id"]] }),
    ));
    assert_eq!(by_ids["shown"], 2);
    assert_eq!(by_ids["entities"][0]["id"], listed["entities"][1]["id"]);

    let invalid = call(&mut server, 5, "state_entities", &json!({}));
    assert_eq!(invalid["result"]["isError"], true, "{invalid}");
}

#[test]
fn read_clips_long_values_and_separates_absent_from_hidden() {
    let mut capture = capture("https://example.test/");
    let long_value = "x".repeat(260);
    capture.documents[0]
        .nodes
        .iter_mut()
        .find(|node| node.backend_node_id == 3)
        .expect("destination input")
        .current_value = Some(long_value);
    let mut server = server(adapter(capture));
    let snapshot = content_json(&call(&mut server, 1, "state_snapshot", &json!({})));
    let entity = snapshot["entities"]
        .as_array()
        .expect("entities")
        .iter()
        .find(|entity| entity["label"] == "Destination")
        .expect("destination entity")
        .clone();
    let view = content_json(&call(
        &mut server,
        2,
        "state_read",
        &json!({ "entity_id": entity["id"] }),
    ));

    assert_eq!(view["facts"]["value"]["kind"], "text");
    assert_eq!(
        view["facts"]["value"]["value"]
            .as_str()
            .expect("clipped value")
            .chars()
            .count(),
        200
    );
    assert!(
        view["truncated_facts"]
            .as_array()
            .is_some_and(|reasons| reasons.iter().any(|reason| {
                reason["name"] == "value"
                    && reason["reason"]
                        .as_str()
                        .is_some_and(|reason| reason.contains("clipped to 200"))
            })),
        "{view}"
    );

    assert!(view["facts"].get("serial").is_none());
    assert!(
        view["omitted_facts"]
            .as_array()
            .is_some_and(|omissions| omissions
                .iter()
                .all(|omission| omission["name"] != "serial")),
        "an absent fact must not look delivery-hidden: {view}"
    );
    assert!(view["facts"].get("detached").is_none());
    assert!(
        view["omitted_facts"]
            .as_array()
            .is_some_and(|omissions| omissions.iter().any(|omission| {
                omission["name"] == "detached"
                    && omission["reason"]
                        .as_str()
                        .is_some_and(|reason| reason.contains("false value"))
            })),
        "{view}"
    );
}

#[test]
fn compact_observation_reports_a_truncation_reason() {
    let mut capture = capture("https://example.test/");
    capture.documents[0]
        .nodes
        .iter_mut()
        .find(|node| node.backend_node_id == 3)
        .expect("destination input")
        .current_value = Some("y".repeat(260));
    let mut server = server(adapter(capture));
    let observed = content_json(&call(&mut server, 1, "state_observe", &json!({})));
    let surface = observed["surface"].as_str().expect("surface");
    assert!(surface.contains("value="), "{surface}");
    assert!(
        observed["omissions"]
            .as_array()
            .is_some_and(|omissions| omissions.iter().any(|omission| {
                omission["kind"] == "truncation"
                    && omission["reason"]
                        .as_str()
                        .is_some_and(|reason| reason.contains("value clipped to 200"))
            })),
        "{observed}"
    );
}

#[test]
fn decision_fact_set_changes_facts_but_not_addressing() {
    let full_server = server(adapter(capture("https://example.test/")));
    let mut full_server = full_server;
    let full = content_json(&call(&mut full_server, 1, "state_snapshot", &json!({})));
    let full_entity = full["entities"]
        .as_array()
        .expect("entities")
        .iter()
        .find(|entity| entity["label"] == "Destination")
        .expect("destination entity")
        .clone();
    let full_view = content_json(&call(
        &mut full_server,
        2,
        "state_read",
        &json!({ "entity_id": full_entity["id"] }),
    ));
    assert!(full_view["facts"]["ax"].is_object());
    assert!(full_view["facts"]["viewport"].is_object());

    let mut reduced_server =
        server_with_fact_set(adapter(capture("https://example.test/")), FactSet::Decision);
    let reduced = content_json(&call(&mut reduced_server, 1, "state_snapshot", &json!({})));
    let reduced_entity = reduced["entities"]
        .as_array()
        .expect("entities")
        .iter()
        .find(|entity| entity["label"] == "Destination")
        .expect("destination entity")
        .clone();
    assert_eq!(reduced["state_id"], full["state_id"]);
    assert_eq!(reduced_entity["id"], full_entity["id"]);
    assert_eq!(reduced_entity["actions"], full_entity["actions"]);
    assert_eq!(reduced["actions"], full["actions"]);

    let reduced_view = content_json(&call(
        &mut reduced_server,
        2,
        "state_read",
        &json!({ "entity_id": reduced_entity["id"] }),
    ));
    assert!(reduced_view["facts"]["ax"].is_null());
    assert!(reduced_view["facts"]["viewport"].is_null());
    assert!(
        reduced_view["omitted_facts"]
            .as_array()
            .is_some_and(|omissions| omissions.iter().any(|omission| {
                omission["name"] == "ax"
                    && omission["reason"]
                        .as_str()
                        .is_some_and(|reason| reason.contains("selected fact set"))
            })),
        "{reduced_view}"
    );
    assert_eq!(reduced_view["facts"]["label"], full_view["facts"]["label"]);

    let observed = content_json(&call(&mut reduced_server, 3, "state_observe", &json!({})));
    assert!(
        observed["omissions"]
            .as_array()
            .is_some_and(|omissions| omissions.iter().any(|omission| {
                omission["kind"] == "fact"
                    && omission["reason"]
                        .as_str()
                        .is_some_and(|reason| reason.contains("selected fact set"))
            })),
        "{observed}"
    );
}

#[test]
fn rejected_pins_offer_only_bounded_stored_context_without_advancing() {
    let mut page = two_field_capture("https://example.test/", "private-value", "2");
    page.scopes.insert(ScopeId::from("page"), Coverage::Partial);
    for backend in 6..20 {
        page.documents[0].nodes.push(node(
            backend,
            Some(0),
            NodeType::Element,
            "BUTTON",
            &[("aria-label", "More")],
        ));
    }
    let mut server = server(adapter(page));
    let args = json!({"state_id":0,"action_id":0,"value":"never-send"});
    let missing = call(&mut server, 1, "state_act", &args);
    assert_eq!(missing["result"]["isError"], true);
    assert_eq!(content_json(&missing)["recovery"]["mode"], "refresh");
    let current = content_json(&call(&mut server, 2, "state_snapshot", &json!({})));
    for (name, input) in [
        ("state_act", args),
        (
            "state_act_batch",
            json!({"state_id":0,"items":[{"action_id":0,"value":"never-send"}]}),
        ),
        (
            "state_eval",
            json!({"state_id":0,"expression":"document.title='never-send'"}),
        ),
        ("state_scroll", json!({"state_id":0})),
        ("state_read", json!({"state_id":0,"entity_id":0})),
        ("state_wait", json!({"state_id":0,"text":"More"})),
    ] {
        let response = call(&mut server, 3, name, &input);
        assert_eq!(response["result"]["isError"], true);
        let text = content_text(&response);
        assert!(!text.contains("private-value") && !text.contains("never-send"));
        assert!(text.len() < 1200);
        let error = content_json(&response);
        assert_eq!(error["request_executed"], false);
        let view = &error["recovery"];
        assert_eq!(view["mode"], "stored");
        assert_eq!(view["coverage"], "Partial");
        assert_eq!(view["state_id"], current["state_id"]);
        assert_eq!(view["observation_id"], current["observation_id"]);
        if name.starts_with("state_act") {
            assert_eq!(view["actions"].as_array().unwrap().len(), 3);
            assert!(view["omitted_actions"].as_u64().unwrap() > 0);
        } else {
            assert!(view.get("actions").is_none());
        }
    }
    let stored = content_json(&call(
        &mut server,
        4,
        "state_observe",
        &json!({"refresh":false}),
    ));
    assert_eq!(stored["observation_id"], current["observation_id"]);
}

#[test]
fn act_rejects_an_action_from_another_state() {
    let mut server = server(adapter(capture("https://example.test/")));
    let snapshot = content_json(&call(&mut server, 1, "state_snapshot", &json!({})));
    let action = snapshot["actions"]
        .as_array()
        .expect("actions")
        .iter()
        .find(|action| action["name"] == "Search")
        .expect("search action")
        .clone();
    let response = call(
        &mut server,
        2,
        "state_act",
        &json!({ "state_id": 0, "action_id": action["id"] }),
    );
    assert_eq!(response["result"]["isError"], true);
    assert!(content_text(&response).contains("is not the current state"));
}

#[test]
fn navigation_does_not_verify_a_missing_fill_value() {
    let initial = two_field_capture("https://example.test/", "", "");
    let after = two_field_capture("https://example.test/other", "", "changed");
    let mut adapter = adapter(initial).with_capture_after_dispatch(after);
    queue_validation(&mut adapter);
    let mut server = server(adapter);
    let view = content_json(&call(&mut server, 1, "state_snapshot", &json!({})));
    let result = content_json(&call(
        &mut server,
        2,
        "state_act",
        &json!({
            "state_id":view["state_id"], "action_id":action_id(&view,"Destination"), "value":"Tokyo"
        }),
    ));
    assert_eq!(result["effect"], "inconclusive");
    assert_eq!(result["evidence"]["url_changed"], true);
    assert_eq!(result["evidence"]["gap"], "value_unavailable");
    assert!(result["observed_value"].is_null());
}

#[test]
fn matching_text_in_an_unobserved_scope_is_not_evidence() {
    let mut after = two_field_capture("https://example.test/", "Tokyo", "");
    after
        .scopes
        .insert(ScopeId::from("page"), Coverage::Unobserved);
    let mut adapter = adapter(capture("https://example.test/")).with_capture_after_dispatch(after);
    queue_validation(&mut adapter);
    let mut server = server(adapter);
    let view = content_json(&call(&mut server, 1, "state_snapshot", &json!({})));
    let result = content_json(&call(
        &mut server,
        2,
        "state_act",
        &json!({
            "state_id":view["state_id"],"action_id":action_id(&view,"Destination"),"value":"Tokyo"
        }),
    ));
    assert_eq!(result["effect"], "inconclusive");
    assert_eq!(result["evidence"]["gap"], "unobserved_scope");
    assert!(result["observed_value"].is_null());
}

#[test]
fn evidence_compares_full_values_before_clipping() {
    let prefix = "λ".repeat(200);
    let initial = two_field_capture("https://example.test/", "", "");
    let after = two_field_capture(
        "https://example.test/",
        &format!("{prefix}A"),
        &format!("{prefix}B"),
    );
    let mut adapter = adapter(initial).with_capture_after_dispatch(after);
    queue_validation(&mut adapter);
    queue_validation(&mut adapter);
    let mut server = server(adapter);
    let view = content_json(&call(&mut server, 1, "state_snapshot", &json!({})));
    let result = content_json(&call(
        &mut server,
        2,
        "state_act_batch",
        &json!({
            "state_id":view["state_id"], "items":(["Destination","Guests"].map(|field| json!({
                "action_id":action_id(&view,field),"value":format!("{prefix}A")
            })))
        }),
    ));
    let items = &result["items"];
    assert_eq!(items[0]["effect"], "satisfied");
    assert_eq!(items[1]["effect"], "unsatisfied");
    for item in items.as_array().unwrap() {
        assert_eq!(item["evidence"]["value_truncated"], true);
        assert!(item["observed_value"].as_str().unwrap().chars().count() <= 128);
        assert_eq!(
            item["evidence"]["from_observation_id"],
            view["observation_id"]
        );
        assert_eq!(
            item["evidence"]["to_observation_id"],
            result["next"]["observation_id"]
        );
    }
}

#[test]
fn retrying_an_unknown_single_as_a_batch_does_not_send_again() {
    let mut adapter =
        adapter(capture("https://example.test/")).with_dispatch_error(AdapterError::Timeout {
            operation: "input".to_owned(),
        });
    adapter.push_capture_success();
    adapter.push_capture_error(AdapterError::Timeout {
        operation: "capture".to_owned(),
    });
    queue_validation(&mut adapter);
    queue_validation(&mut adapter);
    let mut server = server(adapter);
    let snapshot = content_json(&call(&mut server, 1, "state_snapshot", &json!({})));
    let id = action_id(&snapshot, "Destination");
    let first = content_json(&call(
        &mut server,
        2,
        "state_act",
        &json!({
            "state_id":snapshot["state_id"], "action_id":id, "value":"Tokyo"
        }),
    ));
    assert_eq!(first["dispatch"], "unknown", "{first}");
    assert_eq!(first["evidence"]["gap"], "capture_failed");
    assert!(first["capture_error"].is_string());
    let stale = call(
        &mut server,
        4,
        "state_act",
        &json!({"state_id":0,"action_id":id,"value":"Tokyo"}),
    );
    assert_eq!(stale["result"]["isError"], true);
    let error = content_json(&stale);
    assert_eq!(error["request_executed"], false);
    assert_eq!(error["recovery"]["mode"], "refresh");
    assert_eq!(error["recovery"]["reason"], "capture failed");
    assert!(error["recovery"].get("state_id").is_none());
    let retry = content_json(&call(
        &mut server,
        3,
        "state_act_batch",
        &json!({
            "state_id":snapshot["state_id"], "items":[{"action_id":id,"value":"Tokyo"}]
        }),
    ));
    assert_eq!(retry["items"][0]["dispatch"], "unknown", "{retry}");
    assert_eq!(retry["items"][0]["effect"], "inconclusive");
    assert_eq!(retry["items"][0]["evidence"]["gap"], "dispatch_unknown");
}

#[test]
fn changed_batch_input_revalidates_after_a_failed_capture() {
    let mut adapter = adapter(capture("https://example.test/"));
    adapter.push_capture_success();
    adapter.push_capture_error(AdapterError::Timeout {
        operation: "capture".to_owned(),
    });
    queue_validation(&mut adapter);
    adapter.push_validation(TargetValidation {
        material: ValidatedMaterial::default(),
        exists: false,
        route_matches: false,
        attached: false,
        hit: None,
        checked_at: Timestamp::from_millis(4),
    });
    let mut server = server(adapter);
    let snapshot = content_json(&call(&mut server, 1, "state_snapshot", &json!({})));
    let batch = |value: &str| {
        json!({
            "state_id":snapshot["state_id"],
            "items":[{"action_id":action_id(&snapshot, "Destination"),"value":value}]
        })
    };
    let first = content_json(&call(&mut server, 2, "state_act_batch", &batch("Tokyo")));
    assert_eq!(first["items"][0]["dispatch"], "acknowledged");
    assert!(first["capture_error"].is_string());
    let changed = content_json(&call(&mut server, 3, "state_act_batch", &batch("Osaka")));
    assert_eq!(changed["items"][0]["dispatch"], "not_sent", "{changed}");
}

#[test]
fn batch_does_not_verify_a_lookalike_with_the_expected_value() {
    let initial = two_field_capture("https://example.test/", "", "");
    let mut replacement = two_field_capture("https://example.test/", "Tokyo", "");
    replacement.documents[0]
        .nodes
        .iter_mut()
        .find(|node| node.backend_node_id == 3)
        .expect("field")
        .backend_node_id = 99;
    let mut adapter = adapter(initial).with_capture_after_dispatch(replacement);
    queue_validation(&mut adapter);
    let mut server = server(adapter);
    let snapshot = content_json(&call(&mut server, 1, "state_snapshot", &json!({})));
    let result = content_json(&call(
        &mut server,
        2,
        "state_act_batch",
        &json!({
            "state_id":snapshot["state_id"],
            "items":[{"action_id":action_id(&snapshot, "Destination"),"value":"Tokyo"}]
        }),
    ));
    assert_eq!(result["items"][0]["dispatch"], "acknowledged");
    assert_eq!(result["items"][0]["verified"], false, "{result}");
    assert_eq!(result["items"][0]["evidence"]["gap"], "target_unavailable");
    assert!(result["items"][0]["observed_value"].is_null());
}

#[test]
fn batch_fills_two_fields_and_verifies_the_result() {
    let initial = two_field_capture("https://example.test/", "", "");
    let final_capture = two_field_capture("https://example.test/", "Tokyo", "2");
    let mut adapter = adapter(initial).with_capture_after_dispatch(final_capture);
    queue_validation(&mut adapter);
    queue_validation(&mut adapter);
    let mut server = server(adapter);
    let snapshot = content_json(&call(&mut server, 1, "state_snapshot", &json!({})));
    let state_id = snapshot["state_id"].as_u64().expect("state id");
    let destination = action_id(&snapshot, "Destination");
    let guests = action_id(&snapshot, "Guests");
    let result = content_json(&call(
        &mut server,
        2,
        "state_act_batch",
        &json!({
            "state_id": state_id,
            "items": [
                { "action_id": destination, "value": "Tokyo" },
                { "action_id": guests, "value": "2" }
            ]
        }),
    ));
    assert_eq!(result["status"], "complete", "{result}");
    assert_eq!(result["items"].as_array().expect("items").len(), 2);
    assert_eq!(result["items"][0]["verified"], true, "{result}");
    assert_eq!(result["items"][0]["observed_value"], "Tokyo", "{result}");
    assert_eq!(result["items"][1]["verified"], true, "{result}");
    assert_eq!(result["items"][1]["observed_value"], "2", "{result}");
    assert!(result["next"].is_object(), "{result}");
}

#[test]
fn batch_reports_partial_when_one_field_does_not_take() {
    let initial = two_field_capture("https://example.test/", "", "");
    let final_capture = two_field_capture("https://example.test/", "Tokyo", "");
    let mut adapter = adapter(initial).with_capture_after_dispatch(final_capture);
    queue_validation(&mut adapter);
    queue_validation(&mut adapter);
    let mut server = server(adapter);
    let snapshot = content_json(&call(&mut server, 1, "state_snapshot", &json!({})));
    let state_id = snapshot["state_id"].as_u64().expect("state id");
    let destination = action_id(&snapshot, "Destination");
    let guests = action_id(&snapshot, "Guests");
    let result = content_json(&call(
        &mut server,
        2,
        "state_act_batch",
        &json!({
            "state_id": state_id,
            "items": [
                { "action_id": destination, "value": "Tokyo" },
                { "action_id": guests, "value": "2" }
            ]
        }),
    ));
    assert_eq!(result["status"], "partial", "{result}");
    assert_eq!(result["items"][0]["verified"], true, "{result}");
    assert_eq!(result["items"][1]["verified"], false, "{result}");
}

#[test]
fn batch_does_not_verify_when_the_final_capture_fails() {
    let mut adapter = adapter(two_field_capture("https://example.test/", "", ""));
    adapter.push_capture_success();
    adapter.push_capture_error(AdapterError::Timeout {
        operation: "capture".to_owned(),
    });
    queue_validation(&mut adapter);
    queue_validation(&mut adapter);
    let mut server = server(adapter);
    let snapshot = content_json(&call(&mut server, 1, "state_snapshot", &json!({})));
    let state_id = snapshot["state_id"].as_u64().expect("state id");
    let destination = action_id(&snapshot, "Destination");
    let guests = action_id(&snapshot, "Guests");
    let result = content_json(&call(
        &mut server,
        2,
        "state_act_batch",
        &json!({
            "state_id": state_id,
            "items": [
                { "action_id": destination, "value": "Tokyo" },
                { "action_id": guests, "value": "2" }
            ]
        }),
    ));
    assert!(result["capture_error"].is_string(), "{result}");
    assert_eq!(result["items"][0]["evidence"]["gap"], "capture_failed");
    assert_eq!(result["items"][0]["verified"], false, "{result}");
    assert_eq!(result["items"][1]["verified"], false, "{result}");
    assert_eq!(result["status"], "failed", "{result}");
}

#[test]
fn batch_stops_after_an_unknown_dispatch() {
    let initial = two_field_capture("https://example.test/", "", "");
    let mut adapter = adapter(initial).with_dispatch_error(AdapterError::Timeout {
        operation: "input".to_owned(),
    });
    queue_validation(&mut adapter);
    queue_validation(&mut adapter);
    let mut server = server(adapter);
    let snapshot = content_json(&call(&mut server, 1, "state_snapshot", &json!({})));
    let state_id = snapshot["state_id"].as_u64().expect("state id");
    let destination = action_id(&snapshot, "Destination");
    let guests = action_id(&snapshot, "Guests");
    let result = content_json(&call(
        &mut server,
        2,
        "state_act_batch",
        &json!({
            "state_id": state_id,
            "items": [
                { "action_id": destination, "value": "Tokyo" },
                { "action_id": guests, "value": "2" }
            ]
        }),
    ));
    assert_eq!(result["status"], "unknown", "{result}");
    assert_eq!(result["items"][0]["dispatch"], "unknown", "{result}");
    assert_eq!(result["items"][0]["evidence"]["gap"], "dispatch_unknown");
    assert!(result["items"][1].get("evidence").is_none());
    assert_eq!(result["items"][1]["attempted"], false, "{result}");
    assert!(
        result["items"][1]["error"]
            .as_str()
            .is_some_and(|error| error.contains("not attempted")),
        "{result}"
    );
}

#[test]
fn batch_rejects_a_stale_field_before_dispatch() {
    let mut adapter = adapter(two_field_capture("https://example.test/", "", ""));
    queue_validation(&mut adapter);
    adapter.push_validation(TargetValidation {
        material: ValidatedMaterial {
            name: Some("Changed".to_owned()),
            ..ValidatedMaterial::default()
        },
        exists: true,
        route_matches: true,
        attached: true,
        hit: None,
        checked_at: Timestamp::from_millis(3),
    });
    let mut server = server(adapter);
    let snapshot = content_json(&call(&mut server, 1, "state_snapshot", &json!({})));
    let state_id = snapshot["state_id"].as_u64().expect("state id");
    let first = action_id(&snapshot, "Destination");
    let second = action_id(&snapshot, "Guests");
    let result = content_json(&call(
        &mut server,
        2,
        "state_act_batch",
        &json!({
            "state_id": state_id,
            "items": [
                { "action_id": first, "value": "Tokyo" },
                { "action_id": second, "value": "2" }
            ]
        }),
    ));
    assert_eq!(result["items"][0]["dispatch"], "acknowledged", "{result}");
    assert_eq!(result["items"][1]["dispatch"], "not_sent", "{result}");
    assert!(
        result["items"][1]["error"]
            .as_str()
            .is_some_and(|error| error.contains("binding changed")),
        "{result}"
    );
}

#[test]
fn batch_rejects_a_repeated_action_id_before_dispatch() {
    let mut server = server(adapter(two_field_capture("https://example.test/", "", "")));
    let snapshot = content_json(&call(&mut server, 1, "state_snapshot", &json!({})));
    let state_id = snapshot["state_id"].as_u64().expect("state id");
    let destination = action_id(&snapshot, "Destination");
    let response = call(
        &mut server,
        2,
        "state_act_batch",
        &json!({
            "state_id": state_id,
            "items": [
                { "action_id": destination, "value": "Tokyo" },
                { "action_id": destination, "value": "Osaka" }
            ]
        }),
    );
    assert_eq!(response["result"]["isError"], true, "{response}");
    assert!(
        content_text(&response).contains("repeats an action id"),
        "{response}"
    );
}

#[test]
fn incomplete_dom_does_not_offer_select_arguments() {
    for coverage in [Coverage::CompleteInScope, Coverage::Partial] {
        let mut page = capture("https://example.test/");
        page.scopes.insert(ScopeId::from("page"), coverage);
        page.documents[0].nodes.extend([
            node(
                5,
                Some(0),
                NodeType::Element,
                "SELECT",
                &[("aria-label", "Unit")],
            ),
            node(
                6,
                Some(4),
                NodeType::Element,
                "OPTION",
                &[("value", "01"), ("label", "One")],
            ),
        ]);
        let mut server = server(adapter(page));
        let full = content_json(&call(&mut server, 1, "state_snapshot", &json!({})));
        let find = content_json(&call(
            &mut server,
            2,
            "state_find",
            &json!({"action":"select"}),
        ));
        for view in [&full, &find] {
            assert_eq!(
                view.get("select_arguments").is_some(),
                coverage.is_complete(),
                "{view}"
            );
        }
    }
}

#[test]
fn incomplete_dom_cannot_certify_a_unique_fragment() {
    for coverage in [Coverage::CompleteInScope, Coverage::Partial] {
        let mut page = capture("https://example.test/");
        page.scopes.insert(ScopeId::from("page"), coverage);
        page.documents[0].nodes.extend([
            node(
                5,
                Some(0),
                NodeType::Element,
                "A",
                &[("href", "#topic"), ("aria-label", "Topic")],
            ),
            node(6, Some(0), NodeType::Element, "SECTION", &[("id", "topic")]),
            node(7, Some(5), NodeType::Element, "P", &[]),
            node(8, Some(6), NodeType::Text, "Description", &[]),
        ]);
        let mut server = server(adapter(page));
        let _ = content_json(&call(&mut server, 1, "state_snapshot", &json!({})));
        let found = content_json(&call(&mut server, 2, "state_find", &json!({"role":"link"})));
        assert_eq!(found["matched"], 1, "{found}");
        assert_eq!(
            found.get("link_evidence").is_some(),
            coverage.is_complete(),
            "{found}"
        );
    }
}

#[test]
fn rendered_search_does_not_cross_a_capture_gap() {
    for gap in [false, true] {
        let mut adapter = adapter(text_capture());
        if gap {
            adapter.push_event_on_capture(AdapterEvent {
                at: Timestamp::from_millis(0),
                target: TargetId::new(1),
                frame: None,
                document_epoch: None,
                kind: AdapterEventKind::QueueOverflow,
            });
        }
        let mut server = server(adapter);
        let page = content_json(&call(&mut server, 1, "state_snapshot", &json!({})));
        let response = content_json(&call(
            &mut server,
            2,
            "state_expand",
            &json!({"query":"body text"}),
        ));
        assert_eq!(response["state_id"], page["state_id"]);
        assert_eq!(response["matched"], 0);
        assert_eq!(response.get("rendered_text").is_none(), gap, "{response}");
    }
}

#[test]
fn event_gap_requires_checkpoint_even_when_full_refresh_matches() {
    let mut adapter = adapter(capture("https://example.test/"));
    adapter.push_event_on_capture(AdapterEvent {
        at: Timestamp::from_millis(0),
        target: TargetId::new(1),
        frame: None,
        document_epoch: None,
        kind: AdapterEventKind::QueueOverflow,
    });
    let mut server = server(adapter);
    let view = content_json(&call(&mut server, 1, "state_snapshot", &json!({})));
    let result = content_json(&call(
        &mut server,
        2,
        "state_observe",
        &json!({
            "base_observation_id": view["observation_id"]
        }),
    ));
    assert_eq!(result["delta"]["checkpoint_required"], true);
    assert!(result["delta"]["patch"].is_null());
    assert!(result["delta"]["changes"].is_null());
}

#[test]
fn delta_distinguishes_replacements_reparenting_and_partial_absence() {
    for (partial, extra) in [(false, 0), (true, 0), (false, 16)] {
        let mut initial = two_field_capture("https://example.test/", "A", "B");
        let mut changed = two_field_capture("https://example.test/", "C", "B");
        changed.documents[0].nodes[3].backend_node_id = 9;
        changed.documents[0].nodes[4].parent = Some(0);
        for id in 10..10 + extra {
            initial.documents[0].nodes.push(node(
                id,
                Some(0),
                NodeType::Element,
                "BUTTON",
                &[("aria-label", "More")],
            ));
        }
        if partial {
            changed
                .scopes
                .insert(ScopeId::from("page"), Coverage::Partial);
        }
        let mut adapter = adapter(initial).with_capture_after_dispatch(changed);
        queue_validation(&mut adapter);
        let mut server = server(adapter);
        let view = content_json(&call(&mut server, 1, "state_snapshot", &json!({})));
        let result = content_json(&call(
            &mut server,
            2,
            "state_act",
            &json!({
                "state_id":view["state_id"],"base_observation_id":view["observation_id"],
                "action_id":action_id(&view,"Destination"),"value":"C"
            }),
        ));
        let summary = &result["delta"]["changes"];
        let items = summary["items"].as_array().expect("change witnesses");
        assert!(
            items
                .iter()
                .any(|i| i["kind"] == "updated" && i["field"] == "value"),
            "{summary}"
        );
        assert!(items.iter().any(|i| i["kind"] == "moved"), "{summary}");
        for kind in ["added", "removed"] {
            assert_eq!(
                items.iter().any(|i| i["kind"] == kind),
                !partial,
                "{summary}"
            );
        }
        assert_eq!(summary["unresolved_owners"], if partial { 2 } else { 0 });
        if extra > 0 {
            assert_eq!(items.len(), 8);
            assert!(summary["omitted"].as_u64().unwrap() >= 12);
        }
    }
}

#[test]
fn act_delta_from_the_current_observation_is_a_patch() {
    let mut adapter = adapter(capture("https://example.test/"));
    queue_validation(&mut adapter);
    let mut server = server(adapter);
    let snapshot = content_json(&call(&mut server, 1, "state_snapshot", &json!({})));
    let state_id = snapshot["state_id"].as_u64().expect("state id");
    let base = snapshot["observation_id"]
        .as_u64()
        .expect("base observation");
    let destination = action_id(&snapshot, "Destination");
    let result = content_json(&call(
        &mut server,
        2,
        "state_act",
        &json!({
            "state_id": state_id,
            "action_id": destination,
            "value": "Tokyo",
            "base_observation_id": base
        }),
    ));
    let delta = &result["delta"];
    assert_eq!(delta["checkpoint_required"], false, "{result}");
    assert_eq!(
        delta["patch"]["ops"]
            .as_array()
            .expect("patch operations")
            .len(),
        0,
        "an unchanged capture is an empty delta: {result}"
    );
}

#[test]
fn act_delta_rejects_a_stale_base() {
    let mut adapter = adapter(capture("https://example.test/"));
    queue_validation(&mut adapter);
    let mut server = server(adapter);
    let snapshot = content_json(&call(&mut server, 1, "state_snapshot", &json!({})));
    let state_id = snapshot["state_id"].as_u64().expect("state id");
    let base = snapshot["observation_id"].as_u64().expect("base") + 1;
    let destination = action_id(&snapshot, "Destination");
    let result = content_json(&call(
        &mut server,
        2,
        "state_act",
        &json!({
            "state_id": state_id,
            "action_id": destination,
            "value": "Tokyo",
            "base_observation_id": base
        }),
    ));
    assert_eq!(result["delta"]["checkpoint_required"], true, "{result}");
    assert!(result["delta"]["patch"].is_null(), "{result}");
    assert!(result["delta"]["changes"].is_null());
    assert!(
        result["delta"]["reason"]
            .as_str()
            .is_some_and(|reason| reason.contains("stale base")),
        "{result}"
    );
}

#[test]
fn act_delta_rejects_a_document_epoch_change() {
    let initial = capture("https://example.test/");
    let mut changed = capture("https://example.test/");
    changed.documents[0].document_epoch = DocumentEpoch::new(9);
    let mut adapter = adapter(initial).with_capture_after_dispatch(changed);
    queue_validation(&mut adapter);
    let mut server = server(adapter);
    let snapshot = content_json(&call(&mut server, 1, "state_snapshot", &json!({})));
    let state_id = snapshot["state_id"].as_u64().expect("state id");
    let base = snapshot["observation_id"].as_u64().expect("base");
    let destination = action_id(&snapshot, "Destination");
    let result = content_json(&call(
        &mut server,
        2,
        "state_act",
        &json!({
            "state_id": state_id,
            "action_id": destination,
            "value": "Tokyo",
            "base_observation_id": base
        }),
    ));
    assert_eq!(result["delta"]["checkpoint_required"], true, "{result}");
    assert!(result["delta"]["changes"].is_null());
    assert!(
        result["delta"]["reason"]
            .as_str()
            .is_some_and(|reason| reason.contains("epoch changed")),
        "{result}"
    );
}

#[test]
fn act_delta_refuses_an_unknown_scope() {
    let mut capture = capture("https://example.test/");
    capture
        .scopes
        .insert(ScopeId::from("page"), Coverage::Partial);
    let mut adapter = adapter(capture);
    queue_validation(&mut adapter);
    let mut server = server(adapter);
    let snapshot = content_json(&call(&mut server, 1, "state_snapshot", &json!({})));
    let state_id = snapshot["state_id"].as_u64().expect("state id");
    let base = snapshot["observation_id"].as_u64().expect("base");
    let destination = action_id(&snapshot, "Destination");
    let result = content_json(&call(
        &mut server,
        2,
        "state_act",
        &json!({
            "state_id": state_id,
            "action_id": destination,
            "value": "Tokyo",
            "base_observation_id": base
        }),
    ));
    assert_eq!(result["delta"]["checkpoint_required"], true, "{result}");
    assert!(
        result["delta"]["reason"]
            .as_str()
            .is_some_and(|reason| reason.contains("scope is unknown")),
        "{result}"
    );
}

#[test]
fn focus_is_positive_and_unambiguous_among_observed_actions() {
    for (first, second, expected) in [
        (None, None, false),
        (Some("false"), Some("true"), true),
        (Some("true"), Some("true"), false),
    ] {
        let initial = capture("https://example.test/");
        let mut changed = initial.clone();
        let mut field = changed.ax_nodes[0].clone();
        field.ax_id = "ax-field".into();
        field.backend_node_id = Some(3);
        field.role = Some("textbox".into());
        field.name = Some("Destination".into());
        changed.ax_nodes.push(field);
        for (ax, focus) in changed.ax_nodes.iter_mut().zip([second, first]) {
            ax.target = Some(TargetId::new(1));
            ax.frame = Some(FrameId::new(2));
            if let Some(value) = focus {
                ax.properties.insert("focused".into(), value.into());
            }
        }
        changed.documents[0].nodes[2].ax_node_id = Some("ax-field".into());
        changed.documents[0].nodes[3].ax_node_id = Some("ax-button".into());
        let mut adapter = adapter(initial).with_capture_after_dispatch(changed);
        queue_validation(&mut adapter);
        let mut server = server(adapter);
        let page = content_json(&call(&mut server, 1, "state_snapshot", &json!({})));
        let result = content_json(&call(
            &mut server,
            2,
            "state_act",
            &json!({
                "state_id":page["state_id"],"action_id":action_id(&page,"Destination"),"operation":"press","key":"Tab"
            }),
        ));
        let focus = &result["control_changes"]["focused_action"];
        assert_eq!(focus.is_object(), expected, "{result}");
        if expected {
            assert_eq!(focus["name"], "Search");
        }
    }
}

#[test]
fn same_value_preserves_a_pinned_conflict_when_refresh_fails() {
    let mut adapter = adapter(two_field_capture("https://example.test/", "A", "B"));
    adapter.push_capture_success();
    adapter.push_capture_error(AdapterError::Timeout {
        operation: "capture".into(),
    });
    let mut server = server(adapter);
    let page = content_json(&call(&mut server, 1, "state_snapshot", &json!({})));
    let fields = &page["actions"];
    let pair = json!({"op":"same_value","entity":fields[0]["entity"],"other":fields[2]["entity"]});
    let args = json!({"state_id":page["state_id"],"expect":{"op":"not","arg":pair}});
    let result = content_json(&call(&mut server, 2, "state_wait", &args));
    assert_eq!(result["status"], "inconclusive", "{result}");
    assert_eq!(result["expectation"]["reason"], "capture_failed");
    assert_eq!(
        result["expectation"]["history"],
        json!({"leaves":[0],"conflicts":[0],"gaps":[0]})
    );
}

#[test]
fn same_value_needs_two_observed_unrestricted_strings() {
    for (kind, value, expected) in [
        ("text", Some(""), "True"),
        ("text", None, "Unknown"),
        ("text", Some(" "), "False"),
        ("password", Some(""), "Unknown"),
    ] {
        let mut sample = two_field_capture("https://example.test/", "", "");
        let nodes = &mut sample.documents[0].nodes;
        nodes[2].current_value = Some(String::new());
        nodes[4].current_value = value.map(str::to_owned);
        nodes[4].attributes.insert("type".into(), kind.into());
        nodes[4].attributes.insert("value".into(), String::new());
        let mut server = server(adapter(sample));
        let page = content_json(&call(&mut server, 1, "state_snapshot", &json!({})));
        let fields = &page["actions"];
        let args = json!({"state_id":page["state_id"],"expect":{
            "op":"same_value","entity":fields[0]["entity"],"other":fields[2]["entity"]}});
        let result = content_json(&call(&mut server, 2, "state_read", &args));
        assert_eq!(result["result"], expected, "{result}");
    }
}

#[test]
fn malformed_expectation_precedes_dispatch_and_false_does_not_replace_effect() {
    let before = two_field_capture("https://example.test/", "A", "B");
    let after = two_field_capture("https://example.test/", "C", "B");
    let mut adapter = adapter(before).with_capture_after_dispatch(after);
    queue_validation(&mut adapter);
    let mut server = server(adapter);
    let view = content_json(&call(&mut server, 1, "state_snapshot", &json!({})));
    let id = action_id(&view, "Destination");
    let read = json!({"state_id":view["state_id"],"entity_ids":[view["actions"][0]["entity"]]});
    let facts = content_json(&call(&mut server, 10, "state_read", &read));
    assert_eq!(facts["entities"].as_array().unwrap().len(), 1);
    let mut args = json!({"state_id":view["state_id"],"action_id":id,"value":"C","expect":{"op":"and","args":[]}});
    assert_eq!(
        call(&mut server, 2, "state_act", &args)["result"]["isError"],
        true
    );
    args["expect"] = json!({"op":"same_value","entity":1,"other":1});
    assert_eq!(
        call(&mut server, 13, "state_act", &args)["result"]["isError"],
        true
    );
    for key in ["text", "value"] {
        args["expect"] = json!({"op":"contains",(key):"pending"});
        let bad = call(&mut server, 12, "state_act", &args);
        assert_eq!(bad["result"]["isError"], true);
        let message = bad["result"]["content"][0]["text"].as_str().unwrap();
        assert!(message.contains("\"op\":\"exists\""));
        assert!(message.contains("entity, field and value"));
    }
    args["expect"] = json!({"op":"exists","role":"nonexistent"});
    let result = content_json(&call(&mut server, 3, "state_act", &args));
    assert_eq!(result["expectation"]["result"], "False", "{result}");
    assert_eq!(result["effect"], "satisfied");
    assert_eq!(
        call(&mut server, 11, "state_read", &read)["result"]["isError"],
        true
    );
    let stale = call(
        &mut server,
        4,
        "state_read",
        &json!({"state_id":view["state_id"],"expect":args["expect"]}),
    );
    assert_eq!(stale["result"]["isError"], true);
}

#[test]
fn peer_evidence_needs_two_known_flags_and_no_capture_gap() {
    for (known, gap) in [(true, false), (false, false), (true, true)] {
        let mut initial = capture("https://example.test/");
        initial
            .scopes
            .insert(ScopeId::from("page"), Coverage::Partial);
        initial.documents[0].nodes[3].ax_node_id = Some("ax-button".into());
        initial.ax_nodes[0].target = Some(TargetId::new(1));
        initial.ax_nodes[0].frame = Some(FrameId::new(2));
        if known {
            initial.ax_nodes[0]
                .properties
                .insert("expanded".into(), "false".into());
        }
        let mut changed = initial.clone();
        changed.documents[0]
            .nodes
            .push(node(5, Some(1), NodeType::Text, "Result", &[]));
        changed.ax_nodes[0]
            .properties
            .insert("expanded".into(), "true".into());
        let mut adapter = adapter(initial).with_capture_after_dispatch(changed);
        if gap {
            adapter.push_event_on_capture(AdapterEvent {
                at: Timestamp::from_millis(0),
                target: TargetId::new(1),
                frame: None,
                document_epoch: None,
                kind: AdapterEventKind::QueueOverflow,
            });
        }
        queue_validation(&mut adapter);
        let mut server = server(adapter);
        let page = content_json(&call(&mut server, 1, "state_snapshot", &json!({})));
        let result = content_json(&call(
            &mut server,
            2,
            "state_act",
            &json!({
                "state_id":page["state_id"],"action_id":action_id(&page,"Destination"),"value":"x",
                "expect":{"op":"exists","role":"button"},"wait_ms":1000
            }),
        ));
        assert_eq!(
            result.get("control_changes").is_some(),
            known && !gap,
            "{known} {gap} {result}"
        );
        assert_eq!(result.get("content_changes").is_some(), !gap, "{result}");
        assert_eq!(result["expectation"]["wait"]["captures"], 1);
        assert_eq!(
            result["expectation"]["result"],
            if gap { "Unknown" } else { "True" },
            "{result}"
        );
    }
}

#[test]
fn act_delta_names_a_removed_record() {
    let mut initial = capture("https://example.test/");
    initial.documents[0].nodes.push(node(
        5,
        Some(1),
        NodeType::Element,
        "BUTTON",
        &[("aria-label", "Extra")],
    ));
    let changed = capture("https://example.test/");
    let mut adapter = adapter(initial).with_capture_after_dispatch(changed);
    queue_validation(&mut adapter);
    let mut server = server(adapter);
    let snapshot = content_json(&call(&mut server, 1, "state_snapshot", &json!({})));
    let state_id = snapshot["state_id"].as_u64().expect("state id");
    let base = snapshot["observation_id"].as_u64().expect("base");
    let destination = action_id(&snapshot, "Destination");
    let result = content_json(&call(
        &mut server,
        2,
        "state_act",
        &json!({
            "state_id": state_id,
            "action_id": destination,
            "value": "Tokyo",
            "base_observation_id": base
        }),
    ));
    assert_eq!(result["delta"]["checkpoint_required"], false, "{result}");
    assert!(
        result["delta"]["patch"]["ops"]
            .as_array()
            .expect("patch operations")
            .iter()
            .any(|op| op["op"] == "remove"),
        "a removed control must be an explicit remove: {result}"
    );
}

#[test]
fn observe_delta_rejects_a_stale_base() {
    let mut server = server(adapter(capture("https://example.test/")));
    let first = content_json(&call(&mut server, 1, "state_observe", &json!({})));
    let base = first["observation_id"].as_u64().expect("base");
    let current = content_json(&call(
        &mut server,
        2,
        "state_observe",
        &json!({ "base_observation_id": base }),
    ));
    assert_eq!(current["delta"]["checkpoint_required"], false, "{current}");
    let stale = content_json(&call(
        &mut server,
        3,
        "state_observe",
        &json!({ "base_observation_id": base }),
    ));
    assert_eq!(stale["delta"]["checkpoint_required"], true, "{stale}");
}

#[test]
fn state_eval_reports_world_value_and_timeout() {
    let mut adapter = adapter(capture("https://example.test/"));
    adapter.push_eval(EvalOutcome {
        value: Some("\"ok\"".to_owned()),
        exception: None,
        timed_out: false,
        world: EvalWorld::Isolated,
    });
    adapter.push_eval(EvalOutcome {
        value: None,
        exception: None,
        timed_out: true,
        world: EvalWorld::Isolated,
    });
    adapter.push_eval(EvalOutcome {
        value: Some("x".repeat(9_000)),
        exception: None,
        timed_out: false,
        world: EvalWorld::Isolated,
    });
    let mut server = server(adapter);
    let snapshot = content_json(&call(&mut server, 1, "state_snapshot", &json!({})));
    let state_id = snapshot["state_id"].as_u64().expect("state id");
    let value = content_json(&call(
        &mut server,
        2,
        "state_eval",
        &json!({ "state_id": state_id, "expression": "1+1", "observe": true }),
    ));
    assert_eq!(value["world"], "isolated", "{value}");
    assert_eq!(value["value"], "\"ok\"", "{value}");
    assert_eq!(value["dispatch"], "acknowledged", "{value}");
    assert!(value["next"].is_object(), "{value}");
    let next_state = value["next"]["state_id"].as_u64().expect("next state");
    let timeout = content_json(&call(
        &mut server,
        3,
        "state_eval",
        &json!({ "state_id": next_state, "expression": "await new Promise(()=>{})", "timeout_ms": 10, "observe": true }),
    ));
    assert_eq!(timeout["timed_out"], true, "{timeout}");
    assert_eq!(timeout["dispatch"], "unknown", "{timeout}");
    let next_state = timeout["next"]["state_id"].as_u64().expect("next state");
    let clipped = content_json(&call(
        &mut server,
        4,
        "state_eval",
        &json!({ "state_id": next_state, "expression": "big", "observe": true }),
    ));
    assert_eq!(clipped["truncated"], true, "{clipped}");
    assert!(
        clipped["value"]
            .as_str()
            .is_some_and(|value| value.chars().count() <= 8_001),
        "{clipped}"
    );
}

#[test]
fn predicate_wait_preserves_unknown_and_stops_at_navigation() {
    let initial = capture("https://example.test/");
    let mut changed = initial.clone();
    changed.documents[0].document_epoch = DocumentEpoch::new(999);
    let mut adapter = adapter(initial).with_capture_after_dispatch(changed);
    queue_validation(&mut adapter);
    let mut server = server(adapter);
    let page = content_json(&call(&mut server, 1, "state_snapshot", &json!({})));
    let mut wait = json!({"state_id":page["state_id"],"timeout_ms":1000,"expect":{"op":"enabled","entity":9999}});
    let unknown = content_json(&call(&mut server, 2, "state_wait", &wait));
    assert_eq!(unknown["status"], "inconclusive");
    assert_eq!(unknown["expectation"]["wait"]["captures"], 1);
    assert_eq!(
        unknown["expectation"]["basis"],
        json!({"unresolved":{"baseline":[0]}})
    );
    assert_eq!(
        unknown["expectation"]["wait"]["reason"],
        "baseline_unavailable"
    );
    assert_eq!(
        unknown["expectation"]["leaves"][0]["reason"],
        "unknown_entity"
    );
    wait["state_id"] = unknown["state_id"].clone();
    wait["expect"] = json!({"op":"exists","role":"button"});
    wait["timeout_ms"] = json!(1000);
    let found = content_json(&call(&mut server, 3, "state_wait", &wait));
    assert_eq!(found["status"], "satisfied");
    let mut args = json!({"state_id":found["state_id"],"action_id":action_id(&found["next"],"Destination"),"value":"x","expect":wait["expect"],"wait_ms":0});
    assert_eq!(
        call(&mut server, 4, "state_act", &args)["result"]["isError"],
        true
    );
    args["wait_ms"] = json!(1000);
    let after = content_json(&call(&mut server, 5, "state_act", &args));
    assert_eq!(after["expectation"]["reason"], "observation_gap", "{after}");
    assert_eq!(after["expectation"]["basis"], "unavailable");
    assert_eq!(after["expectation"]["wait"]["captures"], 1);
    assert_eq!(
        call(&mut server, 6, "state_wait", &wait)["result"]["isError"],
        true
    );
}

#[test]
fn state_wait_reports_satisfied_and_timeout() {
    let mut first_adapter = adapter(capture("https://example.test/"));
    first_adapter.push_wait(WaitOutcome {
        satisfied: true,
        timed_out: false,
        last_value: Some("true".to_owned()),
    });
    let mut first_server = server(first_adapter);
    let page = content_json(&call(&mut first_server, 10, "state_snapshot", &json!({})));
    let invalid = call(
        &mut first_server,
        11,
        "state_wait",
        &json!({"state_id":0,"text":"Dest"}),
    );
    assert_eq!(invalid["result"]["isError"], true);
    let satisfied = content_json(&call(
        &mut first_server,
        1,
        "state_wait",
        &json!({ "state_id":page["state_id"],"text": "Dest", "timeout_ms": 100 }),
    ));
    assert_eq!(satisfied["status"], "satisfied", "{satisfied}");
    assert!(
        satisfied["condition"]
            .as_str()
            .is_some_and(|condition| condition.contains("Dest")),
        "{satisfied}"
    );
    assert!(satisfied["next"].is_object(), "{satisfied}");

    let mut timeout_adapter = adapter(capture("https://example.test/"));
    timeout_adapter.push_wait(WaitOutcome {
        satisfied: false,
        timed_out: true,
        last_value: Some("false".to_owned()),
    });
    let mut timeout_server = server(timeout_adapter);
    let timeout = content_json(&call(
        &mut timeout_server,
        1,
        "state_wait",
        &json!({ "text": "never", "timeout_ms": 100 }),
    ));
    assert_eq!(timeout["status"], "timeout", "{timeout}");
    assert!(timeout["next"].is_object(), "{timeout}");
}

#[test]
fn state_wait_settles_once_per_document() {
    let mut server = server(adapter(capture("https://example.test/")));
    let first = content_json(&call(
        &mut server,
        1,
        "state_wait",
        &json!({ "settle": true }),
    ));
    assert_eq!(first["status"], "scope_stable", "{first}");
    assert!(
        first["evidence"]
            .as_str()
            .is_some_and(|evidence| evidence.contains("DOM stable")),
        "{first}"
    );
    let second = content_json(&call(
        &mut server,
        2,
        "state_wait",
        &json!({ "settle": true }),
    ));
    assert_eq!(second["status"], "already_settled", "{second}");
}

#[test]
fn state_wait_requires_a_condition_or_settle() {
    let mut server = server(adapter(capture("https://example.test/")));
    let response = call(&mut server, 1, "state_wait", &json!({}));
    assert_eq!(response["result"]["isError"], true, "{response}");
    assert!(
        content_text(&response).contains("needs text, url, or settle"),
        "{response}"
    );
}

#[test]
fn act_rejects_unknown_action_ids() {
    let mut server = server(adapter(capture("https://example.test/")));
    call(&mut server, 1, "state_snapshot", &json!({}));
    let response = call(
        &mut server,
        2,
        "state_act",
        &json!({ "state_id": STATE_ONE, "action_id": 9999 }),
    );
    assert_eq!(response["result"]["isError"], true);
    assert!(content_text(&response).contains("is not in the current state"));
}

#[test]
fn click_executes_and_returns_the_next_state() {
    let mut adapter = adapter(capture("https://example.test/"));
    adapter.push_wait(WaitOutcome {
        satisfied: true,
        timed_out: false,
        last_value: Some("complete".to_owned()),
    });
    adapter.push_validation(TargetValidation {
        exists: true,
        route_matches: true,
        attached: true,
        hit: Some(NodeRef::new(
            TargetId::new(1),
            FrameId::new(2),
            DocumentEpoch::new(3),
            4,
        )),
        material: ValidatedMaterial {
            role: Some("button".to_owned()),
            name: Some("Search".to_owned()),
            field: None,
            value: None,
            disabled: Some(false),
            ..ValidatedMaterial::default()
        },
        checked_at: Timestamp::from_millis(3),
    });
    let mut server = ToolServer::new(BrowserSession::new(
        Box::new(adapter),
        ConnectionEpoch::new(1),
    ));

    let snapshot = content_json(&call(&mut server, 1, "state_snapshot", &json!({})));
    let action = snapshot["actions"]
        .as_array()
        .expect("actions")
        .iter()
        .find(|action| action["name"] == "Search")
        .expect("search action")
        .clone();
    let response = call(
        &mut server,
        2,
        "state_act",
        &json!({ "state_id": STATE_ONE, "action_id": action["id"] }),
    );
    assert_eq!(response["result"]["isError"], false, "{response}");
    let result = content_json(&response);
    assert_eq!(result["dispatch"], "acknowledged");
    assert_eq!(result["state_id"], STATE_ONE);
    assert_eq!(result["next"]["state_id"], STATE_ONE + 1);

    let stale = call(
        &mut server,
        3,
        "state_act",
        &json!({ "state_id": STATE_ONE, "action_id": action["id"] }),
    );
    assert_eq!(stale["result"]["isError"], true);
    assert!(content_text(&stale).contains("is not the current state"));
}

#[test]
fn fill_requires_a_value() {
    let mut server = server(adapter(capture("https://example.test/")));
    let snapshot = content_json(&call(&mut server, 1, "state_snapshot", &json!({})));
    let action = snapshot["actions"]
        .as_array()
        .expect("actions")
        .iter()
        .find(|action| action["name"] == "Destination")
        .expect("destination action")
        .clone();
    assert_eq!(action["requires"], "value");
    let compact = content_json(&call(
        &mut server,
        2,
        "state_observe",
        &json!({"refresh":false}),
    ));
    assert!(
        compact["surface"]
            .as_str()
            .unwrap()
            .contains("requires=value")
    );
    let response = call(
        &mut server,
        2,
        "state_act",
        &json!({ "state_id": STATE_ONE, "action_id": action["id"] }),
    );
    assert_eq!(response["result"]["isError"], true);
    assert!(content_text(&response).contains("needs value"));
}

#[test]
fn navigate_records_the_url_and_captures() {
    let mut server = server(adapter(capture("https://example.test/next")));
    let response = call(
        &mut server,
        1,
        "state_navigate",
        &json!({ "url": "https://example.test/next" }),
    );
    assert_eq!(response["result"]["isError"], false, "{response}");
    let snapshot = content_json(&response);
    assert_eq!(snapshot["url"], "https://example.test/next");
    assert_eq!(snapshot["state_id"], STATE_ONE);
}

#[test]
fn compact_act_returns_a_compact_next_state() {
    let mut adapter = adapter(capture("https://example.test/"));
    adapter.push_wait(WaitOutcome {
        satisfied: true,
        timed_out: false,
        last_value: Some("complete".to_owned()),
    });
    adapter.push_validation(TargetValidation {
        exists: true,
        route_matches: true,
        attached: true,
        hit: Some(NodeRef::new(
            TargetId::new(1),
            FrameId::new(2),
            DocumentEpoch::new(3),
            4,
        )),
        material: ValidatedMaterial {
            role: Some("button".to_owned()),
            name: Some("Search".to_owned()),
            field: None,
            value: None,
            disabled: Some(false),
            ..ValidatedMaterial::default()
        },
        checked_at: Timestamp::from_millis(3),
    });
    let mut server = ToolServer::new(BrowserSession::new(
        Box::new(adapter),
        ConnectionEpoch::new(1),
    ));
    let observed = content_json(&call(&mut server, 1, "state_observe", &json!({})));
    let action = observed["surface"]
        .as_str()
        .expect("surface")
        .lines()
        .find(|line| line.contains("Search"))
        .and_then(|line| line.strip_prefix('#'))
        .and_then(|rest| rest.split_whitespace().next())
        .and_then(|id| id.parse::<u32>().ok())
        .expect("search action id in the surface");

    let response = call(
        &mut server,
        2,
        "state_act",
        &json!({ "state_id": STATE_ONE, "action_id": action, "compact": true }),
    );
    assert_eq!(response["result"]["isError"], false, "{response}");
    let result = content_json(&response);
    assert_eq!(result["dispatch"], "acknowledged");
    assert_eq!(result["next"]["state_id"], STATE_ONE + 1);
    assert!(result["next"]["surface"].is_string());
    assert!(
        result["next"]["entities"].is_null(),
        "compact act does not dump entities"
    );
}

#[test]
fn capture_failure_after_dispatch_is_reported_for_both_forms() {
    for compact in [false, true] {
        let mut adapter = adapter(capture("https://example.test/"));
        adapter.push_wait(WaitOutcome {
            satisfied: true,
            timed_out: false,
            last_value: Some("complete".to_owned()),
        });
        adapter.push_validation(TargetValidation {
            exists: true,
            route_matches: true,
            attached: true,
            hit: Some(NodeRef::new(
                TargetId::new(1),
                FrameId::new(2),
                DocumentEpoch::new(3),
                4,
            )),
            material: ValidatedMaterial {
                role: Some("button".to_owned()),
                name: Some("Search".to_owned()),
                field: None,
                value: None,
                disabled: Some(false),
                ..ValidatedMaterial::default()
            },
            checked_at: Timestamp::from_millis(3),
        });
        adapter.push_capture_success();
        adapter.push_capture_error(AdapterError::Timeout {
            operation: "capture".to_owned(),
        });
        let mut server = ToolServer::new(BrowserSession::new(
            Box::new(adapter),
            ConnectionEpoch::new(1),
        ));
        let snapshot = content_json(&call(&mut server, 1, "state_snapshot", &json!({})));
        let action = snapshot["actions"]
            .as_array()
            .expect("actions")
            .iter()
            .find(|action| action["name"] == "Search")
            .expect("search action")
            .clone();
        let response = call(
            &mut server,
            2,
            "state_act",
            &json!({
                "state_id": STATE_ONE,
                "action_id": action["id"],
                "compact": compact,
                "base_observation_id": snapshot["observation_id"],
            }),
        );
        let result = content_json(&response);
        assert_eq!(result["dispatch"], "acknowledged", "{result}");
        assert_eq!(result["effect"], "inconclusive", "{result}");
        assert_eq!(result["delta"]["checkpoint_required"], true, "{result}");
        assert_eq!(result["delta"]["from_state_id"], STATE_ONE);
        assert_eq!(result["evidence"]["gap"], "capture_failed");
        assert!(result["evidence"]["to_observation_id"].is_null());
        assert!(result["delta"]["patch"].is_null(), "{result}");
        assert!(
            result["capture_error"]
                .as_str()
                .is_some_and(|error| error.contains("capture")),
            "{result}"
        );
        assert!(result["next"].is_null(), "{result}");
    }
}

#[test]
fn one_action_outcome_renders_both_forms() {
    let mut adapter = adapter(capture("https://example.test/"));
    adapter.push_wait(WaitOutcome {
        satisfied: true,
        timed_out: false,
        last_value: Some("complete".to_owned()),
    });
    adapter.push_validation(TargetValidation {
        exists: true,
        route_matches: true,
        attached: true,
        hit: Some(NodeRef::new(
            TargetId::new(1),
            FrameId::new(2),
            DocumentEpoch::new(3),
            4,
        )),
        material: ValidatedMaterial {
            role: Some("button".to_owned()),
            name: Some("Search".to_owned()),
            field: None,
            value: None,
            disabled: Some(false),
            ..ValidatedMaterial::default()
        },
        checked_at: Timestamp::from_millis(3),
    });
    let mut session = BrowserSession::new(Box::new(adapter), ConnectionEpoch::new(1));
    let snapshot = session.snapshot().expect("snapshot");
    let action = snapshot
        .actions
        .iter()
        .find(|action| action.name == "Search")
        .expect("search action");
    let result = session
        .act(&ActRequest {
            operation: ActionOperation::Default,
            state_id: snapshot.state_id,
            action_id: action.id,
            value: None,
            key: None,
            code: None,
        })
        .expect("act");
    assert!(result.capture_error.is_none(), "{result:?}");
    let observed = result.next.expect("next handle");
    let full = session
        .full_view(&observed, state_harness::surface::DEFAULT_CAP)
        .expect("full view");
    let compact = session.compact_view(&observed, 64).expect("compact view");
    assert_eq!(full.state_id, compact.state_id);
    assert_eq!(full.observation_id, compact.observation_id);
    assert_ne!(full.entities.len(), 0);
    assert!(compact.surface.contains("Search"), "{}", compact.surface);
    assert!(compact.total_actions >= compact.shown);

    let stale = observed.clone();
    session.observe_state().expect("second capture");
    let full_error = session
        .full_view(&stale, state_harness::surface::DEFAULT_CAP)
        .expect_err("stale full");
    let compact_error = session.compact_view(&stale, 64).expect_err("stale compact");
    assert!(
        full_error.to_string().contains("not the current state"),
        "{full_error}"
    );
    assert!(
        compact_error.to_string().contains("not the current state"),
        "{compact_error}"
    );
}

#[test]
fn compact_navigate_returns_a_compact_view() {
    let mut server = server(adapter(capture("https://example.test/next")));
    let response = call(
        &mut server,
        1,
        "state_navigate",
        &json!({ "url": "https://example.test/next", "compact": true }),
    );
    assert_eq!(response["result"]["isError"], false, "{response}");
    let view = content_json(&response);
    assert_eq!(view["url"], "https://example.test/next");
    assert!(view["surface"].is_string());
    assert!(view["regions"].is_array());
    assert!(view["entities"].is_null());
}

#[test]
fn unknown_method_is_a_protocol_error() {
    let mut server = server(adapter(capture("https://example.test/")));
    let response = server
        .handle(&json!({ "jsonrpc": "2.0", "id": 1, "method": "nope" }))
        .expect("error response");
    assert_eq!(response["error"]["code"], -32601);
}

#[test]
fn serve_writes_one_response_per_request() {
    let mut server = server(adapter(capture("https://example.test/")));
    let input = Cursor::new(
        "{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"ping\"}\n\
         {\"jsonrpc\":\"2.0\",\"method\":\"notifications/initialized\"}\n\
         {\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"tools/list\"}\n",
    );
    let mut output = Vec::new();
    server.serve(input, &mut output).expect("serve");
    let lines = String::from_utf8(output).expect("utf8");
    let responses = lines.lines().collect::<Vec<_>>();
    assert_eq!(responses.len(), 2);
    assert!(responses[0].contains("\"id\":1"));
    assert!(responses[1].contains("\"id\":2"));
}
