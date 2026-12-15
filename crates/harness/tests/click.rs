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

const TWINS: &str = r#"<title>none</title>
<input id=a role=combobox aria-label=A aria-expanded=true aria-controls=p>
<input id=b role=combobox aria-label=B aria-expanded=true aria-controls=q>
<div role=listbox id=p><div tabindex=0 role=option>North</div></div>
<div role=listbox id=q><div tabindex=0 role=option>North</div></div>
<script>document.addEventListener('click', e=>{
 if (!e.isTrusted) return;
 const field=document.querySelector('[aria-controls="'+e.target.parentElement.id+'"]');
 if (field) field.value=e.target.textContent;
 document.title=[a.value,b.value].join(':');
})</script>"#;

fn scoped(server: &mut ToolServer, view: &Value, label: &str) -> Value {
    let field = view["actions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["name"] == label)
        .unwrap();
    let mut args = json!({"state_id":view["state_id"],"controlled_by":field["id"]});
    let found = content(&call(server, "state_find", &args));
    assert_eq!(found["matched"], 1);
    let option = &found["candidates"][0]["actions"][0];
    assert_eq!(option["name"], "North");
    args["action_id"] = option["id"].clone();
    args
}

#[test]
fn scoped_click_distinguishes_detached_twins_and_requires_a_current_pin() {
    let Some(mut server) = tab_browser() else {
        return;
    };
    for (name, expected) in [("A", "North:"), ("B", ":North")] {
        let view = navigate(&mut server, TWINS);
        let args = scoped(&mut server, &view, name);
        let other = scoped(&mut server, &view, if name == "A" { "B" } else { "A" });
        assert_ne!(args["action_id"], other["action_id"]);
        let mut wrong = args.clone();
        wrong["controlled_by"] = other["controlled_by"].clone();
        let field = &args["controlled_by"];
        let pin = &view["state_id"];
        for (tool, bad) in [
            ("state_find", json!({"controlled_by":field})),
            ("state_find", json!({"controlled_by":field,"state_id":0})),
            ("state_act", wrong),
            (
                "state_act",
                json!({"state_id":pin,"controlled_by":field,"action_id":field,"value":"bad"}),
            ),
            (
                "state_act_batch",
                json!({"state_id":pin,"items":[{"action_id":args["action_id"],"controlled_by":field}]}),
            ),
        ] {
            let result = call(&mut server, tool, &bad);
            assert_eq!(result["isError"], true, "{tool}: {result}");
        }
        let sent = content(&call(&mut server, "state_act", &args));
        assert_eq!(sent["dispatch"], "acknowledged");
        assert_eq!(sent["next"]["title"], expected);
    }
}

#[test]
fn stored_scope_is_passive_but_live_scope_rejects_drift() {
    let Some(mut server) = tab_browser() else {
        return;
    };
    for change in [
        "a.ariaExpanded='false'",
        "a.disabled=true",
        "a.ariaLabel='Changed'",
        "a.removeAttribute('aria-controls')",
        "b.setAttribute('aria-controls','q p')",
        "a.setAttribute('aria-controls','q');b.setAttribute('aria-controls','p')",
        "document.body.appendChild(document.createElement('span')).id='p'",
        "a.replaceWith(a.cloneNode(true))",
        "o.replaceWith(o.cloneNode(true))",
        "const copy=p.cloneNode(false);p.replaceWith(copy);copy.append(o)",
        "q.append(o)",
        "p.ariaDisabled='true'",
    ] {
        let view = navigate(&mut server, TWINS);
        let args = scoped(&mut server, &view, "A");
        let expression = format!("(()=>{{const o=p.firstElementChild;{change};return true}})()");
        let eval = content(&call(
            &mut server,
            "state_eval",
            &json!({"state_id":view["state_id"],"expression":expression}),
        ));
        assert_eq!(eval["value"], "true", "{change}: {eval}");
        assert_eq!(scoped(&mut server, &view, "A"), args);
        let denied = call(&mut server, "state_act", &args);
        assert_eq!(denied["isError"], true, "{change}: {denied}");
        let fresh = content(&call(
            &mut server,
            "state_observe",
            &json!({"refresh":true}),
        ));
        assert_eq!(fresh["title"], "none", "{change}");
        if change.contains("span") || change.contains("q p") {
            let lookup = call(
                &mut server,
                "state_find",
                &json!({"state_id":fresh["state_id"],"controlled_by":args["controlled_by"]}),
            );
            assert_eq!(lookup["isError"], true, "{change}: {lookup}");
        }
    }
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
        r#"<title>untouched</title><div style="height:3000px"></div>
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
    let position = content(&call(
        &mut server,
        "state_eval",
        &json!({"state_id":after["state_id"],"expression":"[document.hidden,scrollY]"}),
    ));
    assert_eq!(position["value"], "[true,0]");
    assert!(
        !result["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("exhausted")
    );
    content(&call(
        &mut server,
        "state_tabs",
        &json!({"action":"switch","tab":first}),
    ));
    let active = content(&call(&mut server, "state_snapshot", &json!({})));
    content(&click(&mut server, &active, "Apply"));
    let clicked = content(&call(&mut server, "state_snapshot", &json!({})));
    assert_eq!(clicked["title"], "clicked");
}

#[test]
fn screenshot_follows_the_lease_without_activating_a_background_tab() {
    use sha2::{Digest, Sha256};
    let Some(mut server) = tab_browser() else {
        return;
    };
    server.enable_browse_compat();
    let capture = |server: &mut ToolServer, view: &Value| {
        let response = call(
            server,
            "state_screenshot",
            &json!({"state_id":view["state_id"]}),
        );
        let image = &response["content"][0];
        assert_eq!(image["mimeType"], "image/png");
        Sha256::digest(image["data"].as_str().unwrap())
    };
    let red = navigate(&mut server, "<body bgcolor=red>");
    let original = capture(&mut server, &red);
    let first = open_other_tab(&mut server);
    let blue = navigate(&mut server, "<body bgcolor=blue>");
    assert_ne!(capture(&mut server, &blue), original);
    let stale = call(
        &mut server,
        "state_screenshot",
        &json!({"state_id":red["state_id"]}),
    );
    assert_eq!(stale["isError"], true);
    assert!(stale["content"][0].get("data").is_none());
    content(&call(&mut server, "browse_snapshot", &json!({"tab":first})));
    let routed = content(&call(&mut server, "state_snapshot", &json!({})));
    assert_eq!(capture(&mut server, &routed), original);
    let visibility = content(&call(
        &mut server,
        "state_eval",
        &json!({"state_id":routed["state_id"],"expression":"document.hidden"}),
    ));
    assert_eq!(visibility["value"], "true");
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
fn child_frame_edits_and_clicks_require_an_uncovered_owner() {
    let Some(mut server) = tab_browser() else {
        return;
    };
    for covered in [true, false] {
        let overlay = if covered {
            "<div style='position:fixed;inset:0;background:white'></div>"
        } else {
            ""
        };
        let page = navigate(
            &mut server,
            &format!(
                r#"<title>idle</title>
        <iframe style="margin:95px" srcdoc="<input aria-label='Note' oninput='parent.document.title=this.value'><button onclick='parent.document.title+=event.isTrusted'>Mark</button>"></iframe>{overlay}"#
            ),
        );
        let field = page["actions"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["name"] == "Note")
            .unwrap();
        let edit = call(
            &mut server,
            "state_act",
            &json!({"state_id":page["state_id"],"action_id":field["id"],"value":"sample"}),
        );
        assert_eq!(edit["isError"], covered, "{edit}");
        let view = if covered {
            page
        } else {
            content(&edit)["next"].clone()
        };
        let result = click(&mut server, &view, "Mark");
        assert_eq!(result["isError"], covered, "{result}");
        let after = content(&call(&mut server, "state_snapshot", &json!({})));
        assert_eq!(after["title"], if covered { "idle" } else { "sampletrue" });
    }
}

#[test]
fn late_select_requires_a_unique_option_on_the_original_node() {
    let Some(mut server) = tab_browser() else {
        return;
    };
    for (mutation, ok) in [
        (
            "requestAnimationFrame(()=>s.add(new Option('North','n')))",
            true,
        ),
        (
            "s.add(new Option('North','n'));s.add(new Option('North','m'))",
            false,
        ),
        (
            "s.replaceWith(s.cloneNode(true));document.querySelector('select').add(new Option('North','n'))",
            false,
        ),
    ] {
        let page = navigate(
            &mut server,
            r#"<title>idle</title><select aria-label="Region" onchange="document.title+=this.value"><option>Pick</option></select>"#,
        );
        let id = &page["actions"][0]["id"];
        let expression =
            format!("(()=>{{const s=document.querySelector('select');{mutation};return true}})()");
        content(&call(
            &mut server,
            "state_eval",
            &json!({"state_id":page["state_id"],"expression":expression}),
        ));
        let result = call(
            &mut server,
            "state_act",
            &json!({"state_id":page["state_id"],"action_id":id,"operation":"select","value":"North"}),
        );
        assert_eq!(result["isError"], !ok, "{result}");
        let after = content(&call(&mut server, "state_snapshot", &json!({})));
        assert_eq!(after["title"], if ok { "idlen" } else { "idle" });
    }
}

#[test]
fn click_binds_href_presence_and_effective_base() {
    let Some(mut server) = tab_browser() else {
        return;
    };
    for edit in [
        "a.href='#different'",
        "a.removeAttribute('href')",
        "document.querySelector('base').href='https://other.invalid/'",
    ] {
        let page = navigate(
            &mut server,
            r#"<title>untouched</title>
            <base href="https://initial.invalid/">
            <a href="" onclick="document.title='WRONG';return false">Details</a>"#,
        );
        let expression =
            format!("(()=>{{const a=document.querySelector('a');{edit};return true}})()");
        let changed = content(&call(
            &mut server,
            "state_eval",
            &json!({"state_id":page["state_id"],"expression":expression}),
        ));
        assert_eq!(changed["value"], "true");
        let result = click(&mut server, &page, "Details");
        assert_eq!(result["isError"], true, "{result}");
        assert!(
            result["content"][0]["text"]
                .as_str()
                .unwrap()
                .contains("link destination")
        );
        let after = content(&call(&mut server, "state_snapshot", &json!({})));
        assert_eq!(after["title"], "untouched");
    }
}

#[test]
fn obstruction_links_only_the_stored_hit_to_its_dialog() {
    let Some(mut server) = tab_browser() else {
        return;
    };
    let label = "界".repeat(121);
    let page = navigate(
        &mut server,
        &format!(
            r#"
        <title>untouched</title>
        <button onclick="document.title='WRONG'">Apply</button>
        <div role="dialog" aria-modal="true" aria-label="{label}">
          <div style="position:fixed;inset:0;background:white"></div>
          <button>Dismiss</button>
        </div>"#
        ),
    );
    let refusal = |server: &mut ToolServer| {
        let result = click(server, &page, "Apply");
        assert_eq!(result["isError"], true, "{result}");
        let text = result["content"][0]["text"].as_str().expect("error");
        let error: Value = serde_json::from_str(text).expect("structured refusal");
        assert_eq!(error["error"], "target_obstructed");
        assert_eq!(error["dispatch"], "not_sent");
        assert_eq!(error["attempts"], 3);
        assert_eq!(error["state_id"], page["state_id"]);
        error
    };
    let context = &refusal(&mut server)["stored_context"];
    assert_eq!(context["observation_id"], page["observation_id"]);
    let dialog = &context["dialog"];
    assert_eq!(dialog["name"], "界".repeat(120));
    assert_eq!(dialog["clipped"], true);
    assert_eq!(dialog["aria_modal"], true);
    let region = content(&call(
        &mut server,
        "state_expand",
        &json!({"region":dialog["region"]}),
    ));
    assert_eq!(region["state_id"], page["state_id"]);
    assert!(region["surface"].as_str().unwrap().contains("Dismiss"));

    // Same geometry and markup, but a new blocker not in the ledger.
    let edit = content(&call(
        &mut server,
        "state_eval",
        &json!({
            "state_id":page["state_id"],
            "expression":"(() => {const n=document.querySelector('div > div');n.replaceWith(n.cloneNode(true));return document.title})()"
        }),
    ));
    assert_eq!(edit["dispatch"], "acknowledged");
    assert_eq!(refusal(&mut server)["stored_context"], Value::Null);
    let after = content(&call(&mut server, "state_snapshot", &json!({})));
    assert_eq!(after["title"], "untouched");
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
