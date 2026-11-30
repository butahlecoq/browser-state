//! Contract tests for the MCP bridge.
//!
//! The tests use `MockAdapter`, so they never launch Chromium. They cover the
//! protocol surface and the state/action boundary, including the negative cases
//! that make the opaque ids useful.

use std::collections::BTreeMap;
use std::io::Cursor;

use adapter_api::mock::MockAdapter;
use adapter_api::{
    AdapterEvent, AdapterEventKind, TargetInfo, TargetKind, TargetValidation, ValidatedMaterial,
    WaitOutcome,
};
use serde_json::{Value, json};
use state_core::capture::{
    AxNodeCapture, DocumentCapture, DomNodeCapture, NodeType, PageCapture, Rect,
};
use state_core::coverage::{Consistency, Coverage, ScopeId, Timestamp};
use state_core::ids::{ConnectionEpoch, DocumentEpoch, FrameId, NodeRef, TargetId};
use state_core::projection::FactSet;
use state_harness::ToolServer;
use state_harness::session::BrowserSession;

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
    }
}

fn capture(url: &str) -> PageCapture {
    PageCapture {
        connection_epoch: ConnectionEpoch::new(1),
        captured_from: Timestamp::from_millis(1),
        captured_to: Timestamp::from_millis(2),
        consistency: Consistency::BestEffort,
        documents: vec![DocumentCapture {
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
            "state_snapshot",
            "state_read",
            "state_act"
        ]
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
        &json!({ "url": "https://example.test/" }),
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
fn snapshot_reports_dirty_scopes_instead_of_hiding_them() {
    let mut adapter = adapter(capture("https://example.test/"));
    adapter.push_event_on_capture(AdapterEvent {
        at: Timestamp::from_millis(u64::MAX / 2),
        target: TargetId::new(1),
        frame: Some(FrameId::new(2)),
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
    assert_eq!(reduced_view["facts"]["label"], full_view["facts"]["label"]);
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
