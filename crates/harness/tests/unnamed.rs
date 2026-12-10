//! Unnamed controls through the consumer-facing MCP seam, without invented names.
use std::fmt::Write;

use serde_json::{Value, json};
use state_harness::{BrowserSession, ToolServer};

fn call(server: &mut ToolServer, tool: &str, arguments: &Value) -> Value {
    let response = server
        .handle(&json!({
            "jsonrpc": "2.0", "id": 1, "method": "tools/call",
            "params": {"name": tool, "arguments": arguments},
        }))
        .expect("response");
    assert_eq!(response["result"]["isError"], false, "{response}");
    serde_json::from_str(
        response["result"]["content"][0]["text"]
            .as_str()
            .expect("text"),
    )
    .expect("JSON")
}

#[test]
fn unnamed_disclosure_and_swatch_dispatch_without_semantic_guessing() {
    if !std::path::Path::new("/usr/bin/chromium").exists() {
        eprintln!("skipping unnamed controls: Chromium is not installed");
        return;
    }
    let mut server = ToolServer::new(BrowserSession::launch().expect("launch Chromium"));
    let fixture = r#"<title>unnamed</title>
<p>Panel controls</p>
<button style="width:60px;height:40px" onclick="document.title='panel-open'"><svg width="12" height="12"><path d="M0 0 L12 6 L0 12Z"/></svg></button>
<p>Palette</p>
<div id="swatch" style="width:60px;height:40px;background:blue"></div>
<button aria-label="" onclick="document.title='explicit-empty'">Visible fallback</button>
<script>document.getElementById('swatch').addEventListener('click',()=>document.title='color-chosen')</script>"#;
    let mut encoded = String::new();
    for byte in fixture.bytes() {
        write!(&mut encoded, "%{byte:02X}").expect("write fixture");
    }
    let mut view = call(
        &mut server,
        "state_navigate",
        &json!({
            "url": format!("data:text/html;charset=utf-8,{encoded}"),
            "compact": false
        }),
    );
    // Role + local fixture order locates the opaque refs for this test only.
    // The product never infers names from icon paths, ids, classes or filenames.
    for (role, ordinal, effect) in [
        ("button", 0, "panel-open"),
        ("generic", 0, "color-chosen"),
        ("button", 1, "explicit-empty"),
    ] {
        let action = view["actions"]
            .as_array()
            .expect("actions")
            .iter()
            .filter(|action| {
                action["kind"] == "click" && action["role"] == role && action["name"] == ""
            })
            .nth(ordinal)
            .unwrap_or_else(|| panic!("missing unnamed {role}: {view}"));
        let result = call(
            &mut server,
            "state_act",
            &json!({
                "state_id": view["state_id"], "action_id": action["id"],
            }),
        );
        assert_eq!(result["dispatch"], "acknowledged", "{result}");
        assert_eq!(result["effect"], "inconclusive");
        assert_eq!(result["next"]["title"], effect);
        view = result["next"].clone();
    }
}
