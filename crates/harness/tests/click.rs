//! Local click preparation through MCP, not site-specific selectors in product.

use std::fmt::Write;

use serde_json::{Value, json};
use state_harness::{BrowserSession, ToolServer};

fn call(server: &mut ToolServer, tool: &str, arguments: &Value) -> Value {
    server
        .handle(&json!({
            "jsonrpc": "2.0", "id": 1, "method": "tools/call",
            "params": { "name": tool, "arguments": arguments },
        }))
        .expect("response")["result"]
        .clone()
}

fn content(response: &Value) -> Value {
    assert_eq!(response["isError"], false, "{response}");
    serde_json::from_str(response["content"][0]["text"].as_str().expect("text")).expect("JSON")
}

fn navigate(server: &mut ToolServer, html: &str) -> Value {
    let mut encoded = String::new();
    for byte in html.bytes() {
        write!(&mut encoded, "%{byte:02X}").expect("write string");
    }
    content(&call(
        server,
        "state_navigate",
        &json!({
            "url": format!("data:text/html;charset=utf-8,{encoded}"),
            "compact": false
        }),
    ))
}

fn click(server: &mut ToolServer, view: &Value, name: &str) -> Value {
    let action = view["actions"]
        .as_array()
        .expect("actions")
        .iter()
        .find(|action| action["name"] == name && action["kind"] == "click")
        .unwrap_or_else(|| panic!("missing Click {name}: {view}"));
    call(
        server,
        "state_act",
        &json!({
            "state_id": view["state_id"], "action_id": action["id"]
        }),
    )
}

fn tab_browser() -> Option<ToolServer> {
    if !std::path::Path::new("/usr/bin/chromium").exists()
        && std::env::var_os("BROWSER_STATE_CHROMIUM").is_none()
    {
        return None;
    }
    Some(ToolServer::new(
        BrowserSession::launch().expect("launch Chromium"),
    ))
}

fn open_other_tab(server: &mut ToolServer) -> Value {
    let first = content(&call(server, "state_tabs", &json!({"action":"list"})))["current"].clone();
    content(&call(
        server,
        "state_tabs",
        &json!({"action":"open","url":"about:blank"}),
    ));
    first
}

#[test]
fn routing_a_background_read_does_not_authorize_a_hidden_click() {
    let Some(mut server) = tab_browser() else {
        return;
    };
    server.enable_browse_compat();
    navigate(
        &mut server,
        r#"<title>untouched</title>
        <button onclick="document.title='clicked'">Apply</button>"#,
    );
    let first = open_other_tab(&mut server);
    content(&call(&mut server, "browse_snapshot", &json!({"tab":first})));
    let current = content(&call(&mut server, "state_snapshot", &json!({})));
    let result = click(&mut server, &current, "Apply");
    assert_eq!(result["isError"], true, "{result}");
    assert!(
        result["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("background")
    );
    let after = content(&call(&mut server, "state_snapshot", &json!({})));
    assert_eq!(after["title"], "untouched");
}

#[test]
fn switched_tab_processes_scroll_before_a_click_can_be_sent() {
    let Some(mut server) = tab_browser() else {
        return;
    };
    let page = navigate(
        &mut server,
        r#"<title>untouched</title>
        <div style="height:3000px"></div>
        <button onclick="document.title='clicked'">Apply</button>
        <script>addEventListener('scroll',()=>{
          document.querySelector('button').hidden=true;
          document.title='scrolled';
        }, {once:true})</script>"#,
    );
    let first = open_other_tab(&mut server);
    content(&call(
        &mut server,
        "state_tabs",
        &json!({"action":"switch","tab":first}),
    ));
    let current = content(&call(&mut server, "state_snapshot", &json!({})));
    assert_ne!(page["state_id"], current["state_id"]);
    let result = click(&mut server, &current, "Apply");
    assert_eq!(result["isError"], true, "{result}");
    let after = content(&call(&mut server, "state_snapshot", &json!({})));
    assert_eq!(after["title"], "scrolled");
}

#[test]
fn live_click_reaches_a_scrolled_form_and_a_clipped_toolbar() {
    if !std::path::Path::new("/usr/bin/chromium").exists() {
        eprintln!("skipping click test: Chromium is not installed");
        return;
    }
    let mut server = ToolServer::new(BrowserSession::launch().expect("launch Chromium"));
    let form = navigate(
        &mut server,
        r#"<title>note</title>
<div style="height:3000px"></div>
<button aria-label="Save note" onclick="document.title='saved:'+ ++window.clicks">Save</button>
<div id="cover" style="position:fixed;inset:0;background:white;z-index:100">Loading</div>
<script>window.clicks=0;addEventListener('scroll',()=>document.getElementById('cover')?.remove(),{once:true})</script>"#,
    );
    let result = content(&click(&mut server, &form, "Save note"));
    assert_eq!(result["dispatch"], "acknowledged");
    assert_eq!(result["effect"], "inconclusive");
    assert_eq!(result["next"]["title"], "saved:1");

    // Its bounding-rect center is outside the viewport, and a fixed toolbar
    // cannot be scrolled into the viewport. The visible rect still has a point.
    let toolbar = navigate(
        &mut server,
        r#"<title>toolbar</title>
<button aria-label="Toggle preview" style="position:fixed;left:0;top:80px;width:5000px;height:60px"
 onclick="document.title='preview:'+ ++window.clicks">Preview</button>
<script>window.clicks=0</script>"#,
    );
    let result = content(&click(&mut server, &toolbar, "Toggle preview"));
    assert_eq!(result["dispatch"], "acknowledged");
    assert_eq!(result["next"]["title"], "preview:1");
    let partially_covered = navigate(
        &mut server,
        r#"<title>partial</title>
<button aria-label="Expand details" style="position:fixed;left:100px;top:100px;width:200px;height:100px"
 onclick="document.title='expanded'">Details</button>
<div style="position:fixed;left:175px;top:125px;width:50px;height:50px;background:white">Badge</div>"#,
    );
    let result = content(&click(&mut server, &partially_covered, "Expand details"));
    assert_eq!(result["dispatch"], "acknowledged");
    assert_eq!(
        result["next"]["title"], "expanded",
        "an exposed quadrant is usable without dismissing the cover"
    );
}

#[test]
fn live_click_does_not_bypass_a_permanent_cover_or_changed_geometry() {
    if !std::path::Path::new("/usr/bin/chromium").exists() {
        eprintln!("skipping click test: Chromium is not installed");
        return;
    }
    let mut server = ToolServer::new(BrowserSession::launch().expect("launch Chromium"));
    let covered = navigate(
        &mut server,
        r#"<title>untouched</title>
<button aria-label="Apply" onclick="document.title='WRONG'">Apply</button>
<div style="position:fixed;inset:0;z-index:100;background:white">Blocking dialog</div>"#,
    );
    let result = click(&mut server, &covered, "Apply");
    assert_eq!(result["isError"], true, "{result}");
    assert!(
        result["content"][0]["text"]
            .as_str()
            .expect("reason")
            .contains("covered by a different node")
    );
    let after = content(&call(&mut server, "state_snapshot", &json!({})));
    assert_eq!(after["title"], "untouched");

    // Capture a valid box, then lose it during scroll preparation. Captured
    // coordinates remain available but must not be used as live fallback.
    let shrinking = navigate(
        &mut server,
        r#"<title>untouched</title>
<div style="height:3000px"></div>
<button id="target" aria-label="Apply" onclick="document.title='WRONG'">Apply</button>
<script>addEventListener('scroll',()=>{document.getElementById('target').style.cssText='width:0;height:0;padding:0;border:0;overflow:hidden'}, {once:true})</script>"#,
    );
    let result = click(&mut server, &shrinking, "Apply");
    assert_eq!(result["isError"], true, "{result}");
    let after = content(&call(&mut server, "state_snapshot", &json!({})));
    assert_eq!(after["title"], "untouched");
}
