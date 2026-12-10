//! Real-browser keyboard behavior through the same MCP interface as consumers.
//! Fixtures are local and have no network, payment, or personal-data effects.

use serde_json::{Value, json};
use state_harness::{ToolServer, session::BrowserSession};
use std::fmt::Write;

fn call(server: &mut ToolServer, name: &str, arguments: &Value) -> Value {
    let response = server
        .handle(&json!({
            "jsonrpc": "2.0", "id": 1, "method": "tools/call",
            "params": { "name": name, "arguments": arguments }
        }))
        .expect("response");
    assert_eq!(response["result"]["isError"], false, "{response}");
    serde_json::from_str(
        response["result"]["content"][0]["text"]
            .as_str()
            .expect("text"),
    )
    .expect("JSON result")
}

fn action(view: &Value, name: &str) -> u64 {
    view["actions"]
        .as_array()
        .expect("actions")
        .iter()
        .find(|action| action["name"] == name)
        .unwrap_or_else(|| panic!("missing action {name}: {view}"))["id"]
        .as_u64()
        .expect("action id")
}

fn act(server: &mut ToolServer, view: &Value, name: &str, mut input: Value) -> Value {
    input["state_id"] = view["state_id"].clone();
    input["action_id"] = json!(action(view, name));
    let result = call(server, "state_act", &input);
    assert_eq!(result["dispatch"], "acknowledged", "{result}");
    // The effect axis stays independent of dispatch. A stateful control whose
    // fact changed is reported as satisfied; other native effects remain
    // inconclusive rather than being guessed by this fixture.
    assert!(
        result["effect"] == "satisfied" || result["effect"] == "inconclusive",
        "{result}"
    );
    assert!(result["capture_error"].is_null(), "{result}");
    assert_ne!(result["next"]["state_id"], view["state_id"]);
    result["next"].clone()
}

fn navigate(server: &mut ToolServer, html: &str) -> Value {
    let mut encoded = String::new();
    for byte in html.bytes() {
        write!(&mut encoded, "%{byte:02X}").expect("write string");
    }
    call(
        server,
        "state_navigate",
        &json!({ "url": format!("data:text/html;charset=utf-8,{encoded}"), "compact": false }),
    )
}

#[test]
fn keyboard_operations_have_native_form_and_editor_effects() {
    if !std::path::Path::new("/usr/bin/chromium").exists() {
        eprintln!("skipping keyboard test: Chromium is not installed");
        return;
    }
    let mut server = ToolServer::new(BrowserSession::launch().expect("launch Chromium"));
    let form = navigate(
        &mut server,
        r#"<title>form</title>
<form onsubmit="event.preventDefault();document.title='submitted:'+this.elements[0].value">
<input aria-label="Query" value="old" oninput="document.title=this.value">
<input aria-label="Next" onfocus="document.title='next-focused'">
<button>Submit</button></form>
<input type="checkbox" aria-label="Enable" onchange="document.title=this.checked?'enabled':'disabled'">
<script>const q=document.querySelector('input');q.focus();q.setSelectionRange(1,2)</script>"#,
    );
    let typed = act(
        &mut server,
        &form,
        "Query",
        json!({ "operation": "type", "value": "X" }),
    );
    assert_eq!(
        typed["title"], "oXd",
        "type replaces only the selected range"
    );
    let filled = act(&mut server, &typed, "Query", json!({ "value": "ready" }));
    assert_eq!(filled["title"], "ready", "Fill replaces the whole value");
    let submitted = act(
        &mut server,
        &filled,
        "Query",
        json!({ "operation": "press", "key": "Enter" }),
    );
    assert_eq!(
        submitted["title"], "submitted:ready",
        "native form submission, not just keydown"
    );
    let next = act(
        &mut server,
        &submitted,
        "Query",
        json!({ "operation": "press", "key": "Tab" }),
    );
    assert_eq!(next["title"], "next-focused", "native focus traversal");
    let enabled = act(
        &mut server,
        &next,
        "Enable",
        json!({ "operation": "press", "key": "Space" }),
    );
    assert_eq!(
        enabled["title"], "enabled",
        "native keyboard activation of a Click target"
    );

    let editor = navigate(
        &mut server,
        r#"<title>editor</title>
<textarea aria-label="Notes" oninput="document.title=JSON.stringify(this.value)">abcd</textarea>
<script>const t=document.querySelector('textarea');t.focus();t.setSelectionRange(1,3)</script>"#,
    );
    let inserted = act(
        &mut server,
        &editor,
        "Notes",
        json!({ "operation": "type", "value": "λ" }),
    );
    assert_eq!(inserted["title"], "\"aλd\"");
    let deleted = act(
        &mut server,
        &inserted,
        "Notes",
        json!({ "operation": "press", "key": "Backspace" }),
    );
    assert_eq!(deleted["title"], "\"ad\"", "native deletion");
    let newline = act(
        &mut server,
        &deleted,
        "Notes",
        json!({ "operation": "press", "key": "Enter" }),
    );
    assert_eq!(newline["title"], "\"a\\nd\"", "native multiline input");
}

#[test]
fn keyboard_input_does_not_follow_redirected_focus() {
    if !std::path::Path::new("/usr/bin/chromium").exists() {
        eprintln!("skipping keyboard test: Chromium is not installed");
        return;
    }
    let mut server = ToolServer::new(BrowserSession::launch().expect("launch Chromium"));
    let mut redirected = navigate(
        &mut server,
        r#"<title>redirect</title>
<form onsubmit="event.preventDefault();document.title='WRONG KEY'">
<input aria-label="Redirecting" onfocus="this.form.elements[1].focus()">
<input aria-label="Other" onfocus="document.title='redirected'" oninput="document.title='WRONG TEXT'">
<button>Submit</button></form>"#,
    );
    for mut input in [
        json!({ "operation": "type", "value": "must not reach Other" }),
        json!({ "operation": "press", "key": "Enter" }),
        json!({ "value": "must not replace Other" }),
    ] {
        input["state_id"] = redirected["state_id"].clone();
        input["action_id"] = json!(action(&redirected, "Redirecting"));
        let outcome = call(&mut server, "state_act", &input);
        assert_eq!(outcome["dispatch"], "unknown", "{outcome}");
        assert_eq!(outcome["effect"], "inconclusive");
        assert!(
            outcome["detail"]
                .as_str()
                .expect("reason")
                .contains("did not retain focus")
        );
        assert_eq!(
            outcome["next"]["title"], "redirected",
            "no text/key sent to the wrong field"
        );
        redirected = outcome["next"].clone();
    }
}
