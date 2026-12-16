//! Per-commit regression scenarios through the real MCP surface and a real
//! browser. Deterministic local fixtures only: no network, no model calls.
//!
//! These mirror the shapes of the live benchmark tasks (late content after a
//! click, form fields, select, checkbox, submit with navigation) so a change to
//! state logic that breaks a real scenario fails here in seconds.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::thread;
use std::time::{Duration, Instant};

use adapter_api::BrowserAdapter;
use serde_json::{Value, json};
use state_core::ids::ConnectionEpoch;
use state_harness::{BrowserSession, ToolServer};

fn call(server: &mut ToolServer, tool: &str, arguments: &Value) -> Value {
    let request = json!({
        "jsonrpc": "2.0", "id": 1, "method": "tools/call",
        "params": { "name": tool, "arguments": arguments },
    });
    let trace = std::env::var_os("BROWSER_STATE_SCENARIO_TRACE").is_some();
    if trace {
        eprintln!("request {request}");
    }
    let response = server.handle(&request).expect("response");
    if trace {
        eprintln!("response {response}");
    }
    response["result"].clone()
}

fn content(response: &Value) -> Value {
    assert_eq!(response["isError"], false, "{response}");
    serde_json::from_str(response["content"][0]["text"].as_str().expect("text")).expect("JSON")
}

#[allow(
    clippy::needless_pass_by_value,
    reason = "every call site builds a json! literal; taking it by value keeps them short"
)]
fn tool(server: &mut ToolServer, name: &str, arguments: Value) -> Value {
    content(&call(server, name, &arguments))
}

fn navigate(server: &mut ToolServer, url: &str) -> Value {
    tool(
        server,
        "state_navigate",
        json!({ "url": url, "compact": false }),
    )
}

fn action_id(view: &Value, name: &str, kind: &str) -> u32 {
    let id = view["actions"]
        .as_array()
        .expect("actions")
        .iter()
        .find(|action| action["name"] == name && action["kind"] == kind)
        .unwrap_or_else(|| panic!("missing {kind} action {name:?}: {view}"))["id"]
        .as_u64()
        .expect("action id");
    u32::try_from(id).expect("action id fits u32")
}

fn act(
    server: &mut ToolServer,
    view: &Value,
    name: &str,
    kind: &str,
    value: Option<&str>,
) -> Value {
    let id = action_id(view, name, kind);
    let mut arguments = json!({ "state_id": view["state_id"], "action_id": id });
    if let Some(value) = value {
        arguments["value"] = json!(value);
    }
    tool(server, "state_act", arguments)
}

fn next_view(result: &Value) -> Value {
    result
        .get("next")
        .cloned()
        .unwrap_or_else(|| result.clone())
}

fn title(server: &mut ToolServer) -> String {
    tool(server, "state_snapshot", json!({}))["title"]
        .as_str()
        .unwrap_or_default()
        .to_owned()
}

fn button_page(name: &str) -> String {
    format!(
        r#"<title>{name}</title><button onclick="document.title='clicked-{name}'">{name}</button>"#
    )
}

const PULSE: &str = r#"<title>0</title><input aria-label="Signal" value="idle">
<button onclick="document.title=Number(document.title)+1;
const field=document.querySelector('input');
setTimeout(()=>field.value='ready',250);
setTimeout(()=>field.value='idle',2500)">Start</button>"#;

const CROSS_SITE: &str = r"<title>idle</title><iframe></iframe><script>
onmessage=e=>{if(e.source===frames[0]) document.title=e.data};
document.querySelector('iframe').src = 'http://localhost:' + location.port + '/child';
</script>";

fn frame_fixture(path: &str) -> Option<&'static str> {
    match path {
        "/cross-site" => Some(CROSS_SITE),
        "/documents" => Some(
            r#"<p>Shell only</p>
            <iframe srcdoc="<button onclick='this.innerText=99'>Anchor</button><p>Child only</p>"></iframe>
            <iframe srcdoc="<p>Sibling only</p>"></iframe>"#,
        ),
        "/child" => Some(
            r#"<input aria-label="Note" oninput="if(event.isTrusted)parent.postMessage(this.value,'*')"><button onclick="if(event.isTrusted)parent.postMessage('clicked','*')">a</button>
            <input aria-label="Redirect" onfocus="document.querySelector('input').focus();parent.postMessage('redirected','*')">"#,
        ),
        _ => None,
    }
}

/// Serves the fixture routes and returns the origin. The thread ends when the
/// test process exits; each test uses its own listener.
fn fixture_origin() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind fixture");
    let origin = format!("http://{}", listener.local_addr().expect("addr"));
    thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            // One thread per connection: the browser opens speculative
            // connections that would otherwise block a sequential accept loop.
            thread::spawn(move || {
                let mut buffer = [0_u8; 8192];
                let read = stream.read(&mut buffer).unwrap_or(0);
                let request = String::from_utf8_lossy(&buffer[..read]);
                let line = request.lines().next().unwrap_or_default();
                let mut parts = line.split_whitespace();
                let method = parts.next().unwrap_or_default();
                let path = parts.next().unwrap_or_default();
                let (status, location, body) = if method == "POST" && path == "/login" {
                    ("303 See Other", "Location: /secure\r\n", String::new())
                } else if matches!(path, "/a" | "/b") {
                    ("200 OK", "", button_page(&path[1..]))
                } else if let Some(frame) = frame_fixture(path) {
                    ("200 OK", "", frame.to_owned())
                } else if path == "/values" {
                    ("200 OK", "", VALUES.to_owned())
                } else if path == "/replace" {
                    ("200 OK", "", r#"<title>original</title><input aria-label="Name" oninput="const copy=this.cloneNode(true);copy.setAttribute('value',this.value);this.replaceWith(copy);document.title='replaced'">"#.to_owned())
                } else if path == "/pulse" {
                    ("200 OK", "", PULSE.to_owned())
                } else if path == "/late" {
                    (
                    "200 OK",
                    "",
                    r#"<title>late</title><button id="start">Start</button><div id="finish"></div>
<script>document.getElementById('start').addEventListener('click',()=>{
const f=document.getElementById('finish');f.textContent='Loading';
setTimeout(()=>{f.textContent='Hello World!';document.title='late:done'},250)})</script>"#
                        .to_owned(),
                )
                } else if path == "/eval" {
                    ("200 OK", "", EVAL.to_owned())
                } else if path == "/delta" {
                    (
                        "200 OK",
                        "",
                        r#"<title>delta</title><button id="target" aria-label="Old">Old</button>
<button id="change" onclick="let t=document.getElementById('target');t.textContent='New';t.setAttribute('aria-label','New')">Change</button>
<button id="remove" onclick="document.getElementById('target').remove()">Remove</button>"#
                            .to_owned(),
                    )
                } else if path == "/form" {
                    (
                        "200 OK",
                        "",
                        r#"<title>starting</title>
<input aria-label="Amount" type="number" oninput="document.title='value:'+this.value">
<select aria-label="Choice" onchange="document.title='choice:'+this.value">
<option value="1">Option 1</option><option value="2">Option 2</option><option value="3" disabled>Disabled</option></select>
<input aria-label="Agree" type="checkbox" onchange="document.title='checked:'+this.checked">"#
                            .to_owned(),
                    )
                } else if path == "/names" {
                    (
                        "200 OK",
                        "",
                        r#"<title>names</title><form>
<label>Column label</label>
<label>Wrapped label<input type="text" id="wrapped"></label>
<label>Send <input type="submit" value="Submit"></label>
<button aria-label="Save">Submit</button>
</form>"#
                            .to_owned(),
                    )
                } else if path == "/login" {
                    (
                    "200 OK",
                    "",
                    r#"<title>login</title><form method="post" action="/login">
<input name="username" aria-label="Username"><input name="password" type="password" aria-label="Password">
<button type="submit">Sign in</button></form>"#
                        .to_owned(),
                )
                } else if path == "/secure" {
                    (
                    "200 OK",
                    "",
                    "<title>secure</title><h1>Secure Area</h1><div id=\"flash\">You logged into a secure area!</div>"
                        .to_owned(),
                )
                } else {
                    ("404 Not Found", "", "not found".to_owned())
                };
                let response = format!(
                    "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\n{location}Connection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = stream.write_all(response.as_bytes());
            });
        }
    });
    origin
}

fn browser() -> Option<ToolServer> {
    // The adapter resolves BROWSER_STATE_CHROMIUM, then /usr/bin/chromium, then
    // chromium on PATH.
    if std::env::var("BROWSER_STATE_CHROMIUM").is_err()
        && !std::path::Path::new("/usr/bin/chromium").exists()
    {
        eprintln!("skipping scenario: no browser configured");
        return None;
    }
    Some(ToolServer::new(
        BrowserSession::launch().expect("launch browser"),
    ))
}

#[test]
fn wait_allows_the_same_owner_to_return_despite_an_impossible_alternative() {
    let Some(mut server) = browser() else { return };
    let page = navigate(
        &mut server,
        r#"data:text/html,<input aria-label="Name" value="old"><button onclick="const a=document.querySelector('input');a.remove();setTimeout(()=>{a.value='back';document.body.append(a)},800)">Go</button>"#,
    );
    let input = action_id(&page, "Name", "fill");
    let entity = &page["actions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["id"] == input)
        .unwrap()["entity"];
    let after = tool(
        &mut server,
        "state_act",
        json!({
            "state_id":page["state_id"],"action_id":action_id(&page,"Go","click"),"wait_ms":4000,
            "expect":{"op":"or","args":[{"op":"enabled","entity":9999},{"op":"changed","entity":entity,"field":"value"}]}
        }),
    );
    let check = &after["expectation"];
    assert_eq!(check["leaves"][0]["result"], "Unknown", "{check}");
    assert_eq!(check["leaves"][1]["result"], "True", "{check}");
    assert_eq!(check["basis"], json!({"decisive":[1]}));
    assert!(check.get("obligations").is_none());
    assert_eq!(check["wait"]["status"], "satisfied", "{check}");
}

#[test]
fn predicate_wait_samples_a_transient_change_without_replaying_input() {
    let Some(mut server) = browser() else { return };
    for automatic in [false, true] {
        let view = navigate(&mut server, &format!("{}/pulse", fixture_origin()));
        let id = action_id(&view, "Signal", "fill");
        let entity = &view["actions"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["id"] == id)
            .unwrap()["entity"];
        let mut args =
            json!({"state_id":view["state_id"],"action_id":action_id(&view,"Start","click")});
        let ready = json!({"op":"equals","entity":entity,"field":"value","value":"ready"});
        if automatic {
            args["expect"] =
                json!({"op":"and","args":[ready,{"op":"changed","entity":entity,"field":"value"}]});
            args["wait_ms"] = json!(2000);
        }
        let start = Instant::now();
        let result = tool(&mut server, "state_act", args);
        assert_eq!(result["dispatch"], "acknowledged");
        assert_eq!(result["effect"], "inconclusive");
        let mut current = result["next"].clone();
        let mut calls = 1;
        if automatic {
            let check = &result["expectation"];
            assert_eq!(check["wait"]["status"], "satisfied", "{check}");
            assert_eq!(check["from_observation_id"], view["observation_id"]);
            assert_eq!(check["observation_id"], current["observation_id"]);
            assert_eq!(
                check["wait"]["captures"].as_u64().unwrap(),
                current["observation_id"].as_u64().unwrap()
                    - view["observation_id"].as_u64().unwrap()
            );
        } else {
            loop {
                calls += 1;
                let check = tool(
                    &mut server,
                    "state_read",
                    json!({"state_id":current["state_id"],"expect":ready}),
                );
                if check["result"] == "True" {
                    break;
                }
                assert!(start.elapsed() < Duration::from_secs(3));
                thread::sleep(Duration::from_millis(100));
                current = tool(&mut server, "state_observe", json!({}));
                calls += 1;
            }
        }
        eprintln!(
            "automatic={automatic} calls={calls} captures={} wall_ms={}",
            current["observation_id"].as_u64().unwrap() - view["observation_id"].as_u64().unwrap(),
            start.elapsed().as_millis()
        );
        assert_eq!(current["title"], "1");
        let timeout = tool(
            &mut server,
            "state_wait",
            json!({"state_id":current["state_id"],"timeout_ms":100,"expect":{"op":"not","arg":ready}}),
        );
        assert_eq!(timeout["status"], "timeout", "{}", timeout["expectation"]);
        assert_eq!(timeout["expectation"]["result"], "False");
    }
}

#[test]
fn late_content_after_click_becomes_observable() {
    let Some(mut server) = browser() else { return };
    let origin = fixture_origin();
    let view = navigate(&mut server, &format!("{origin}/late"));
    let after = act(&mut server, &view, "Start", "click", None);
    assert_eq!(after["dispatch"], "acknowledged", "{after}");
    assert_eq!(after["effect"], "inconclusive");
    assert_eq!(after["evidence"]["gap"], "no_postcondition");
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let title = title(&mut server);
        if title == "late:done" {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "late title never updated: {title}"
        );
        thread::sleep(Duration::from_millis(100));
        tool(&mut server, "state_observe", json!({}));
    }
}

#[test]
fn find_marks_only_repeated_physical_targets_in_the_delivered_set() {
    let Some(mut server) = browser() else { return };
    navigate(
        &mut server,
        r#"data:text/html,<div onclick="void 0"><input readonly><ul><li onclick="void 0">Maple</li></ul></div><ul><li onclick="void 0">Maple</li></ul>"#,
    );
    let found = tool(
        &mut server,
        "state_find",
        json!({"action":"click","name":"Maple"}),
    );
    let items: Vec<_> = found["candidates"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|c| c["actions"].as_array().unwrap())
        .filter(|a| a["role"] == "listitem")
        .collect();
    assert_eq!(items.len(), 3, "{found}");
    let aliases: Vec<_> = items
        .iter()
        .filter_map(|a| a.get("same_target_as"))
        .collect();
    assert_eq!(aliases.len(), 1, "{found}");
    assert_eq!(*aliases[0], items[0]["id"], "{found}");
}

#[test]
fn listener_child_addresses_pin_both_objects_and_reject_ambiguity() {
    let Some(mut server) = browser() else { return };
    let page = navigate(
        &mut server,
        r#"data:text/html,<title>untouched</title>
        <div onclick="document.title='first'"><span tabindex="0" aria-label="Blue">Ink</span></div>
        <div onclick="document.title=event.isTrusted+':'+event.target.textContent"><span tabindex="0" aria-label="Blue">Sky</span></div>
        <div><span tabindex="0" aria-label="Blue">Inert</span></div>
        <div onclick="document.title='wrong'"><span tabindex="0" aria-label="Blue">Copy</span><span hidden aria-label="Blue"></span></div>
        <div onclick="document.title='wrong'"><span tabindex="0" aria-disabled="true" aria-label="Blue">Disabled</span></div>"#,
    );
    let pin = &page["state_id"];
    let query = json!({"state_id":pin,"child_label":"Blue"});
    let found = tool(&mut server, "state_find", query);
    assert_eq!(found["matched"], 2, "{found}");
    let by_text = tool(
        &mut server,
        "state_find",
        json!({"state_id":pin,"child_label":"Sky"}),
    );
    assert_eq!(by_text["matched"], 1);
    assert_eq!(by_text["candidates"][0]["child_label"], "Blue");
    assert_eq!(
        call(&mut server, "state_find", &json!({"child_label":"Blue"}))["isError"],
        true
    );
    let click = json!({"state_id":pin,"action_id":found["candidates"][1]["action_id"],"child_label":"Blue"});
    for mutation in [
        "p.append(n.cloneNode(true))",
        "n.replaceWith(n.cloneNode(true))",
        "p.replaceWith(p.cloneNode(true))",
        "document.body.append(n)",
        "n.setAttribute('aria-disabled','true')",
        "n.tabIndex=-1",
        "n.setAttribute('aria-label','Red')",
        "n.textContent='Other'",
    ] {
        let expr = format!(
            "(()=>{{const p=document.querySelectorAll('div')[1],n=p.firstElementChild;window.undo=()=>{{document.querySelectorAll('div')[1].replaceWith(p);p.replaceChildren(n);n.removeAttribute('aria-disabled');n.tabIndex=0;n.setAttribute('aria-label','Blue');n.textContent='Sky'}};{mutation}}})()"
        );
        tool(
            &mut server,
            "state_eval",
            json!({"state_id":pin,"expression":expr}),
        );
        let refused = call(&mut server, "state_act", &click);
        assert_eq!(refused["isError"], true, "{mutation}: {refused}");
        tool(
            &mut server,
            "state_eval",
            json!({"state_id":pin,"expression":"window.undo()"}),
        );
    }
    let result = tool(&mut server, "state_act", click);
    assert_eq!(result["dispatch"], "acknowledged");
    assert_eq!(result["evidence"]["gap"], "child_effect_unverified");
    assert_eq!(result["next"]["title"], "true:Sky");
}

#[test]
fn click_observation_includes_an_option_after_its_ancestor_opens() {
    let Some(mut server) = browser() else { return };
    let page = navigate(
        &mut server,
        r#"data:text/html,<title>idle</title>
        <button onclick="requestAnimationFrame(()=>requestAnimationFrame(()=>panel.style.transform='scaleY(1)'))">Show</button>
        <div id="panel" style="transform:scaleY(0);transition:transform 300ms">
        <button onclick="document.title+=event.isTrusted">Choose</button></div>
        <script>document.body.animate([{opacity:1},{opacity:0.99}],{duration:200,iterations:Infinity})</script>"#,
    );
    let opened = act(&mut server, &page, "Show", "click", None);
    let chosen = act(&mut server, &opened["next"], "Choose", "click", None);
    assert_eq!(chosen["next"]["title"], "idletrue");
}

#[test]
fn parent_click_avoids_nested_actions_or_stops_before_dispatch() {
    let Some(mut server) = browser() else { return };
    for (inset, ok) in [("40px", true), ("0", false)] {
        let page = navigate(
            &mut server,
            &format!(
                r#"data:text/html,<title>idle</title>
          <div role="button" aria-label="Open" style="position:relative;width:300px;height:120px"
               onclick="document.title+=event.isTrusted">
            <button style="position:absolute;inset:{inset}" onclick="document.title='wrong'"><span>Archive</span></button>
          </div>"#
            ),
        );
        let result = call(
            &mut server,
            "state_act",
            &json!({"state_id":page["state_id"],"action_id":action_id(&page,"Open","click")}),
        );
        assert_eq!(result["isError"], !ok, "{result}");
        assert_eq!(title(&mut server), if ok { "idletrue" } else { "idle" });
    }
}

#[test]
fn delegated_list_text_requires_an_unchanged_unique_leaf() {
    let Some(mut server) = browser() else { return };
    let page = navigate(
        &mut server,
        r#"data:text/html,<title>untouched</title>
        <style>li{list-style:none}</style>
        <ol onclick="document.title=event.isTrusted+':'+event.target.textContent.trim()"><li>West</li><li> East </li><li>North</li></ol>
        <ul onclick="document.title='wrong'"><li>East</li><li hidden><b>East</b></li></ul>
        <ul onclick="document.title='wrong'"><li>East</li><li hidden aria-label="East">Far</li></ul>
        <ul onclick="document.title='wrong'"><li aria-disabled="true">East</li></ul>
        <ul onclick="document.title='wrong'"><li><span>East</span></li></ul>
        <ul onclick="document.title='wrong'"><li tabindex="-1">East</li></ul>"#,
    );
    let pin = &page["state_id"];
    let found = tool(
        &mut server,
        "state_find",
        json!({"state_id":pin,"child_label":"East","action":"click"}),
    );
    assert_eq!(found["matched"], 1, "{found}");
    let unified = tool(
        &mut server,
        "state_find",
        json!({"state_id":pin,"name":"East","action":"click"}),
    );
    assert_eq!(unified["delegated"]["candidates"], found["candidates"]);
    for extra in [
        json!({"action":"fill"}),
        json!({"region":9999}),
        json!({"role":"button"}),
    ] {
        let mut query = extra;
        query["name"] = json!("East");
        let excluded = tool(&mut server, "state_find", query);
        assert!(excluded.get("delegated").is_none(), "{excluded}");
    }
    let click = json!({"state_id":pin,"action_id":found["candidates"][0]["action_id"],"child_label":"East"});
    for mutation in [
        "p.append(n.cloneNode(true))",
        "p.lastElementChild.innerHTML='<b hidden>East</b>'",
        "n.replaceWith(n.cloneNode(true))",
        "n.setAttribute('aria-label','East')",
        "n.setAttribute('aria-current','page')",
        "n.textContent='South'",
    ] {
        let expr = format!(
            "(()=>{{const p=document.querySelector('ol'),n=p.children[1],kids=[...p.children];window.undo=()=>{{p.replaceChildren(...kids);n.removeAttribute('aria-label');n.removeAttribute('aria-current');n.textContent=' East ';p.lastElementChild.textContent='North'}};{mutation}}})()"
        );
        tool(
            &mut server,
            "state_eval",
            json!({"state_id":pin,"expression":expr}),
        );
        let refused = call(&mut server, "state_act", &click);
        assert_eq!(refused["isError"], true, "{mutation}: {refused}");
        tool(
            &mut server,
            "state_eval",
            json!({"state_id":pin,"expression":"window.undo()"}),
        );
    }
    let result = tool(&mut server, "state_act", click);
    assert_eq!(result["next"]["title"], "true:East");
    assert_eq!(result["evidence"]["gap"], "child_effect_unverified");
}

#[test]
fn explicit_eval_isolates_worlds_and_reports_results() {
    let Some(mut server) = browser() else { return };
    let origin = fixture_origin();
    let view = navigate(&mut server, &format!("{origin}/eval"));
    let isolated = tool(
        &mut server,
        "state_eval",
        json!({
            "state_id": view["state_id"],
            "expression": "window.secret",
            "observe": true
        }),
    );
    assert_eq!(isolated["world"], "isolated", "{isolated}");
    assert!(
        isolated["value"]
            .as_str()
            .is_none_or(|value| !value.contains("main-secret")),
        "{isolated}"
    );

    let next = next_view(&isolated);
    let main = tool(
        &mut server,
        "state_eval",
        json!({
            "state_id": next["state_id"],
            "expression": "window.secret",
            "observe": true,
            "world": "main"
        }),
    );
    assert_eq!(main["world"], "main", "{main}");
    assert!(
        main["value"]
            .as_str()
            .is_some_and(|value| value.contains("main-secret")),
        "{main}"
    );

    let next = next_view(&main);
    let mutated = tool(
        &mut server,
        "state_eval",
        json!({
            "state_id": next["state_id"],
            "expression": "document.title='eval-done'",
            "observe": true
        }),
    );
    assert_eq!(mutated["next"]["title"], "eval-done", "{mutated}");

    let next = next_view(&mutated);
    let exception = tool(
        &mut server,
        "state_eval",
        json!({
            "state_id": next["state_id"],
            "expression": "throw new Error('boom')",
            "observe": true
        }),
    );
    assert!(
        exception["exception"]
            .as_str()
            .is_some_and(|value| value.contains("boom")),
        "{exception}"
    );

    let next = next_view(&exception);
    let timeout = tool(
        &mut server,
        "state_eval",
        json!({
            "state_id": next["state_id"],
            "expression": "new Promise(()=>{})",
            "observe": true,
            "timeout_ms": 100
        }),
    );
    assert_eq!(timeout["timed_out"], true, "{timeout}");
    assert_eq!(timeout["dispatch"], "unknown", "{timeout}");
}

#[test]
fn document_wait_ignores_shell_and_siblings_and_never_redispatches() {
    let Some(mut server) = browser() else { return };
    let mut page = navigate(&mut server, &format!("{}/documents", fixture_origin()));
    let first = page["state_id"].clone();
    let anchor = action_id(&page, "Anchor", "click");
    for bad in [
        json!({"document_of":anchor,"text":"Child only"}),
        json!({"state_id":first,"document_of":anchor,"text":"x","settle":true}),
        json!({"state_id":first,"document_of":anchor,"text":"x","expect":{"op":"exists","text":"x"}}),
        json!({"state_id":first,"document_of":9999,"text":"x"}),
    ] {
        assert_eq!(call(&mut server, "state_wait", &bad)["isError"], true);
    }
    for (text, absent, status) in [
        ("Child only", false, "satisfied"),
        ("Shell only", false, "timeout"),
        ("Sibling only", false, "timeout"),
        ("Child only", true, "timeout"),
        ("Sibling only", true, "satisfied"),
    ] {
        let id = action_id(&page, "Anchor", "click");
        let wait = tool(
            &mut server,
            "state_wait",
            json!({
                "state_id":page["state_id"],"document_of":id,"text":text,
                "text_disappears":absent,"timeout_ms":if status=="timeout"{150}else{2000}
            }),
        );
        assert_eq!(wait["status"], status, "{wait}");
        page = wait["next"].clone();
    }
    let current_anchor = action_id(&page, "Anchor", "click");
    let stale = call(
        &mut server,
        "state_wait",
        &json!({
            "state_id":first,"document_of":anchor,"text":"Child only"
        }),
    );
    assert_eq!(stale["isError"], true);
    tool(
        &mut server,
        "state_eval",
        json!({
            "state_id":page["state_id"],
            "expression":"setTimeout(()=>document.querySelector('iframe').contentDocument.body.innerText='Ready',150)"
        }),
    );
    let delayed = tool(
        &mut server,
        "state_wait",
        json!({
            "state_id":page["state_id"],"document_of":current_anchor,"text":"Ready","timeout_ms":3000
        }),
    );
    assert_eq!(delayed["status"], "satisfied", "{delayed}");
}

#[test]
fn document_wait_cannot_certify_absence_across_an_inaccessible_owner() {
    let Some(mut server) = browser() else { return };
    navigate(&mut server, &format!("{}/cross-site", fixture_origin()));
    let page = tool(&mut server, "state_snapshot", json!({}));
    let wait = tool(
        &mut server,
        "state_wait",
        json!({
            "state_id":page["state_id"],"document_of":action_id(&page,"Note","fill"),
            "text":"missing","text_disappears":true,"timeout_ms":1500
        }),
    );
    assert_eq!(wait["status"], "inconclusive", "{wait}");
}

#[test]
fn document_wait_never_confirms_a_hidden_or_replaced_frame() {
    let Some(mut server) = browser() else { return };
    let url = format!("{}/documents", fixture_origin());
    for (mutation, absent) in [
        ("document.querySelector('iframe').hidden=true", true),
        (
            "document.querySelector('iframe').srcdoc='<button>Anchor</button><p>Replacement</p>'",
            false,
        ),
    ] {
        navigate(&mut server, &url);
        // Pin after navigation/detach events from the previous case, before
        // mutating the frame. The test must actually enter the live wait.
        let page = tool(&mut server, "state_snapshot", json!({}));
        let id = action_id(&page, "Anchor", "click");
        let result = tool(
            &mut server,
            "state_eval",
            json!({
                "state_id":page["state_id"],"expression":mutation
            }),
        );
        assert_eq!(result["dispatch"], "acknowledged");
        let wait = tool(
            &mut server,
            "state_wait",
            json!({
                "state_id":page["state_id"],"document_of":id,"text":"Replacement",
                "text_disappears":absent,"timeout_ms":1500
            }),
        );
        assert_eq!(wait["status"], "inconclusive", "{wait}");
    }
}

#[test]
fn explicit_wait_finds_late_content_and_settles_once() {
    let Some(mut server) = browser() else { return };
    let origin = fixture_origin();
    let view = navigate(&mut server, &format!("{origin}/late"));
    let after = act(&mut server, &view, "Start", "click", None);
    assert_eq!(after["dispatch"], "acknowledged", "{after}");
    let waited = tool(
        &mut server,
        "state_wait",
        json!({ "text": "Hello World!", "timeout_ms": 3000 }),
    );
    assert_eq!(waited["status"], "satisfied", "{waited}");
    let timeout = tool(
        &mut server,
        "state_wait",
        json!({ "text": "never appears", "timeout_ms": 100 }),
    );
    assert_eq!(timeout["status"], "timeout", "{timeout}");
    let settled = tool(&mut server, "state_wait", json!({ "settle": true }));
    assert_eq!(settled["status"], "scope_stable", "{settled}");
    let again = tool(&mut server, "state_wait", json!({ "settle": true }));
    assert_eq!(again["status"], "already_settled", "{again}");
}

#[test]
fn settle_timeout_returns_the_latest_observation_without_claiming_success() {
    let Some(mut server) = browser() else { return };
    let origin = fixture_origin();
    let view = navigate(&mut server, &format!("{origin}/late"));
    // Keep an unrelated request open while the existing late fixture updates.
    let pending = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = pending.local_addr().unwrap();
    tool(
        &mut server,
        "state_eval",
        json!({"state_id": view["state_id"], "expression": format!(
            "void fetch('http://{addr}/stream',{{mode:'no-cors'}})"
        )}),
    );
    let after = act(&mut server, &view, "Start", "click", None);
    assert_eq!(after["dispatch"], "acknowledged");
    let waited = tool(&mut server, "state_wait", json!({"settle":true}));
    assert_eq!(waited["status"], "timeout", "{waited}");
    assert_eq!(waited["detail"], "network did not become quiet");
    assert_eq!(waited["next"]["title"], "late:done");
}

#[test]
fn filling_a_number_field_reaches_the_page() {
    let Some(mut server) = browser() else { return };
    let origin = fixture_origin();
    let view = navigate(&mut server, &format!("{origin}/form"));
    let after = act(&mut server, &view, "Amount", "fill", Some("42"));
    assert_eq!(after["dispatch"], "acknowledged", "{after}");
    assert_eq!(title(&mut server), "value:42");
}

#[test]
fn relative_action_preserves_changed_controls_and_reuses_identical_sections() {
    let Some(mut server) = browser() else { return };
    let page = navigate(&mut server, &format!("{}/form", fixture_origin()));
    let result = tool(
        &mut server,
        "state_act",
        json!({"state_id":page["state_id"],"action_id":action_id(&page,"Choice","select"),"value":"2","applied_observation_id":page["observation_id"]}),
    );
    let mut next = result["next"].clone();
    let bytes = next.to_string().len();
    assert_eq!(next["title"], "choice:2");
    let reuse = next
        .as_object_mut()
        .unwrap()
        .remove("reuse")
        .expect("reuse unchanged sections");
    assert_eq!(reuse["observation_id"], page["observation_id"]);
    for field in reuse["fields"].as_array().unwrap() {
        let key = field.as_str().unwrap();
        next[key] = page[key].clone();
    }
    let fresh = tool(&mut server, "state_snapshot", json!({}));
    for key in ["actions", "entities", "regions", "title", "url"] {
        assert_eq!(next[key], fresh[key], "{key}");
    }
    eprintln!(
        "relative={bytes} full={} reuse={reuse}",
        next.to_string().len()
    );
    assert!(bytes < next.to_string().len());
}

#[test]
fn action_delta_reports_change_and_removal() {
    let Some(mut server) = browser() else { return };
    let origin = fixture_origin();
    let view = navigate(&mut server, &format!("{origin}/delta"));
    let base = view["observation_id"].as_u64().expect("base");
    let change = action_id(&view, "Change", "click");
    let changed = tool(
        &mut server,
        "state_act",
        json!({
            "state_id": view["state_id"],
            "action_id": change,
            "base_observation_id": base
        }),
    );
    assert_eq!(changed["delta"]["checkpoint_required"], false, "{changed}");
    let summary = &changed["delta"]["changes"];
    assert!(
        summary["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|item| item["kind"] == "updated"),
        "{summary}"
    );
    eprintln!("update summary bytes={}", summary.to_string().len());
    assert!(
        changed["delta"]["patch"]["ops"]
            .as_array()
            .expect("ops")
            .iter()
            .any(|op| op["op"] == "upsert"),
        "{changed}"
    );

    let next = next_view(&changed);
    let base = next["observation_id"].as_u64().expect("base");
    let remove = action_id(&next, "Remove", "click");
    let removed = tool(
        &mut server,
        "state_act",
        json!({
            "state_id": next["state_id"],
            "action_id": remove,
            "base_observation_id": base
        }),
    );
    let summary = &removed["delta"]["changes"];
    assert!(
        summary["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|item| item["kind"] == "removed"),
        "{summary}"
    );
    eprintln!("removal summary bytes={}", summary.to_string().len());
    if removed["delta"]["checkpoint_required"] == true {
        assert!(
            removed["delta"]["reason"]
                .as_str()
                .is_some_and(|reason| reason.contains("not smaller")),
            "a small page may prefer a checkpoint: {removed}"
        );
    } else {
        assert!(
            removed["delta"]["patch"]["ops"]
                .as_array()
                .expect("ops")
                .iter()
                .any(|op| op["op"] == "remove"),
            "{removed}"
        );
    }
}

const EVAL: &str = r"<title>eval</title><script>window.secret='main-secret'</script>";
const VALUES: &str = r#"<title>values</title>
<input aria-label="Blank">
<input aria-label="Default" value="old">
<input aria-label="Changed" value="new" oninput="this.value='other';document.title=this.value">
<textarea aria-label="Notes">original</textarea>
<input aria-label="Secret" type="password">"#;

#[test]
fn scoped_input_is_one_shot_and_replacement_requires_full_capture() {
    // Set adapter launch options in a private process, never in the parallel test runner.
    if std::env::var_os("MIRROR_SCENARIO_CHILD").is_none() {
        for mode in ["scoped", "mirror"] {
            let status = std::process::Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "scoped_input_is_one_shot_and_replacement_requires_full_capture",
                    "--nocapture",
                ])
                .env("BROWSER_STATE_CAPTURE", mode)
                .env("MIRROR_SCENARIO_CHILD", "1")
                .status()
                .unwrap();
            assert!(status.success(), "{mode}");
        }
        return;
    }
    let Some(mut server) = browser() else { return };
    let view = navigate(
        &mut server,
        "data:text/html,<button>Other</button><input aria-label='Field' oninput=\"this.value='rewritten'\">",
    );
    let args = json!({
        "state_id":view["state_id"],"action_id":action_id(&view,"Field","fill"),
        "value":"intent","base_observation_id":view["observation_id"]
    });
    let result = tool(&mut server, "state_act", args.clone());
    assert_eq!(result["observed_value"], "rewritten", "{result}");
    assert_eq!(result["effect"], "unsatisfied");
    assert_eq!(result["evidence"]["coverage"], "Partial", "{result}");
    assert_eq!(result["delta"]["checkpoint_required"], true);
    assert!(
        result["next"]["issues"]
            .to_string()
            .contains("Scoped input only")
    );
    assert_eq!(call(&mut server, "state_act", &args)["isError"], true);
    let stored = tool(&mut server, "state_observe", json!({"refresh":false}));
    assert_eq!(stored["observation_id"], result["next"]["observation_id"]);
    let restored = tool(
        &mut server,
        "state_observe",
        json!({"base_observation_id":stored["observation_id"]}),
    );
    assert_eq!(restored["delta"]["checkpoint_required"], true, "{restored}");
    assert!(restored["surface"].as_str().unwrap().contains("Other"));
    let view = navigate(
        &mut server,
        "data:text/html,<button>Other</button><input aria-label='Field' oninput=\"this.replaceWith(this.cloneNode())\">",
    );
    let result = act(&mut server, &view, "Field", "fill", Some("intent"));
    assert_eq!(result["effect"], "inconclusive", "{result}");
    assert_eq!(result["evidence"]["gap"], "target_unavailable");
    action_id(&result["next"], "Other", "click");
}

#[test]
fn nested_fill_evidence_belongs_to_the_action_not_its_container() {
    let Some(mut server) = browser() else { return };
    let view = navigate(
        &mut server,
        "data:text/html,<ul><li><input aria-label='First' value='old'><input aria-label='Second' value='other'></li></ul>",
    );
    let result = act(&mut server, &view, "First", "fill", Some("new"));
    assert_eq!(result["observed_value"], "new");
    assert_eq!(result["effect"], "satisfied");
    assert_eq!(result["evidence"]["control"], "value changed");
    let second = act(
        &mut server,
        &result["next"],
        "Second",
        "fill",
        Some("other"),
    );
    assert_eq!(second["observed_value"], "other");
    assert!(second["evidence"]["control"].is_null());
}

#[test]
fn grouped_fields_keep_distinct_addresses_and_require_the_original_pin() {
    use std::fmt::Write as _;
    let Some(mut server) = browser() else { return };
    let mut html = String::from(
        "data:text/html,<ul><li><input aria-label='Term' value='first'>\
        <input aria-label='Term' value='second'><button>Pick</button>\
        <select aria-label='Unit'><option value='x'>X</option><option value='y'>Y</option></select>",
    );
    write!(html, "<input aria-label='{}'>", "z".repeat(1025)).unwrap();
    for i in 0..20 {
        write!(html, "<input aria-label='Field{i}'>").unwrap();
    }
    let full = navigate(&mut server, &html);
    let view = tool(
        &mut server,
        "state_observe",
        json!({"refresh":false,"cap":1}),
    );
    assert_eq!(view["control_groups"], full["control_groups"]);
    assert_eq!(view["shown"], 1);
    let groups = &view["control_groups"];
    assert_eq!(groups["omitted_targets"], 4);
    let group = &groups["groups"][0];
    let targets = group["targets"].as_array().unwrap();
    assert_eq!(targets.len(), 20);
    assert_eq!(targets[0]["name"], targets[1]["name"]);
    assert_ne!(targets[0]["action_id"], targets[1]["action_id"]);
    for target in targets {
        let address = full["actions"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["id"] == target["action_id"])
            .unwrap();
        assert_eq!(address["entity"], group["owner_entity"]);
        assert_eq!(address["name"], target["name"]);
        assert_eq!(address["kind"], target["operation"]);
        assert!(target.get("value").is_none());
    }
    assert_eq!(targets[2]["name"], "Unit");
    let args = json!({"state_id":view["state_id"],"action_id":targets[2]["action_id"],
                      "operation":targets[2]["operation"],"value":"y"});
    let selected = tool(&mut server, "state_act", args.clone());
    assert_eq!(selected["effect"], "satisfied");
    assert_eq!(selected["observed_value"], "y");
    let stale = call(&mut server, "state_act", &args);
    assert_eq!(stale["isError"], true);
    let error: Value = serde_json::from_str(stale["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(error["request_executed"], false);
}

#[test]
fn changed_domain_precedes_unchanged_lists_but_not_on_a_recreated_select() {
    let Some(mut server) = browser() else { return };
    let html = format!(
        "data:text/html,<select aria-label='Large'>{}</select>\
        <select id=s aria-label='Small'><option value='a'>A</option></select>\
        <button onclick=\"s.add(new Option('B','b'))\">Grow</button>\
        <button onclick=\"s.replaceWith(s.cloneNode(true));s.add(new Option('C','c'))\">Recreate</button>",
        "<option value='n'>N</option>".repeat(32)
    );
    let page = navigate(&mut server, &html);
    assert_eq!(page["select_arguments"]["items"][0]["name"], "Large");
    let grown = act(&mut server, &page, "Grow", "click", None);
    let next = &grown["next"];
    assert_eq!(next["select_arguments"]["items"][0]["name"], "Small");
    let compact = tool(&mut server, "state_observe", json!({"refresh":false}));
    assert_eq!(compact["controls"][1]["choices"][1]["value"], "b");
    let replaced = act(&mut server, next, "Recreate", "click", None);
    assert_eq!(
        replaced["next"]["select_arguments"]["items"][0]["name"],
        "Large"
    );
}

#[test]
fn select_arguments_follow_targets_and_share_one_budget() {
    let Some(mut server) = browser() else { return };
    let options = "<option value='n'>N</option>".repeat(30);
    let html = format!(
        "data:text/html;charset=utf-8,<select aria-label='Large'>{options}</select>\
        <ul><li><select aria-label='Unit'><option selected value='01'>East</option><option value='02'>West</option></select>\
        <select aria-label='Other'><option value='x'>East</option><option disabled value='x'>西</option></select></li></ul>\
        <select multiple aria-label='Many'><option value='y'>Y</option></select>\
        <script>document.querySelectorAll('select')[1].value='02'</script>"
    );
    let full = navigate(&mut server, &html);
    let unit = action_id(&full, "Unit", "select");
    let other = action_id(&full, "Other", "select");
    let domains = &full["select_arguments"];
    assert_eq!(domains["omitted"], 2);
    let unit_domain = domains["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|d| d["action_id"] == unit)
        .unwrap();
    let choices = &unit_domain["choices"];
    assert_eq!(choices[0], json!({"label":"East","value":"01"}));
    assert_eq!(choices[1]["current"], true);
    let compact = tool(
        &mut server,
        "state_observe",
        json!({"refresh":false,"cap":1}),
    );
    assert_eq!(
        compact["controls"][0]["choices"].as_array().unwrap().len(),
        30
    );
    assert_eq!(
        compact["select_arguments"]["items"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert_eq!(&compact["select_arguments"]["items"][0], unit_domain);
    let found = tool(
        &mut server,
        "state_find",
        json!({"action":"select","name":"Other"}),
    );
    assert_eq!(found["state_id"], full["state_id"]);
    let items = found["select_arguments"]["items"].as_array().unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["action_id"], other);
    assert_eq!(
        items[0]["choices"][1],
        json!({"value":"x","label":"西","marked_disabled":true,"repeated_value":true})
    );
    assert_eq!(
        tool(&mut server, "state_observe", json!({"refresh":false}))["observation_id"],
        full["observation_id"]
    );
}

#[test]
fn compact_controls_bind_actions_and_preserve_unclipped_choice_values() {
    let Some(mut server) = browser() else { return };
    let page = navigate(
        &mut server,
        &format!(
            "data:text/html;charset=utf-8,<form><button>Start</button><input aria-label='Note' readonly>\
         <input aria-label='Locked' disabled><select aria-label='Long'><option value='{}'>Large</option></select>\
         <select aria-label='Region'><option disabled value='0'>Other</option>\
         <option value='1'>East</option><option value='17'>西</option></select></form>",
            "x".repeat(1025)
        ),
    );
    let view = tool(
        &mut server,
        "state_observe",
        json!({"refresh":false,"cap":1}),
    );
    assert_eq!(view["shown"], 1);
    assert_eq!(view["state_id"], page["state_id"]);
    let controls = view["controls"].as_array().unwrap();
    let control = |name: &str| {
        controls
            .iter()
            .find(|c| c["name"] == name)
            .unwrap_or_else(|| panic!("{name}: {controls:?}"))
    };
    assert_eq!(control("Note")["operation"], "click");
    assert!(control("Locked").get("action_id").is_none());
    assert_eq!(control("Long")["option_count"], 1);
    assert!(control("Long").get("choices").is_none());
    let region = control("Region");
    assert_eq!(region["operation"], "select");
    assert_eq!(region["action_id"], action_id(&page, "Region", "select"));
    assert_eq!(region["choices"][0]["marked_disabled"], true);
    assert_eq!(region["choices"][2], json!({"label":"西","value":"17"}));
    let result = tool(
        &mut server,
        "state_act",
        json!({
            "state_id":view["state_id"],"action_id":region["action_id"],
            "value":region["choices"][2]["value"],"operation":region["operation"]
        }),
    );
    assert_eq!(result["effect"], "satisfied");
}

#[test]
fn compact_fill_reports_the_actual_value_without_a_follow_up_read() {
    let mut server = ToolServer::launch().expect("launch");
    for (field, actual, effect) in [
        ("Changed", "other", "unsatisfied"),
        ("Default", "new", "satisfied"),
    ] {
        let view = navigate(&mut server, &format!("{}/values", fixture_origin()));
        let result = tool(
            &mut server,
            "state_act",
            json!({
                "state_id":view["state_id"],"action_id":action_id(&view,field,"fill"),
                "value":"new","compact":true,"cap":1
            }),
        );
        assert_eq!(result["effect"], effect);
        assert_eq!(result["observed_value"], actual);
        assert_eq!(result["evidence"]["predicate"], "value_equals");
        assert_eq!(
            result["evidence"]["source"],
            json!({"kind":"rule","value":"current-control-value"})
        );
        assert_eq!(result["evidence"]["control"], "value changed");
        assert_eq!(result["evidence"]["title_changed"], field == "Changed");
    }
}

#[test]
fn batch_verifies_live_values_not_initial_markup() {
    let mut server = ToolServer::launch().expect("launch");
    let page = navigate(&mut server, &format!("{}/values", fixture_origin()));
    let inputs = [
        ("Blank", "new"),
        ("Default", "new"),
        ("Changed", "new"),
        ("Notes", "edited"),
        ("Secret", "private-marker"),
    ];
    let items =
        inputs.map(|(name, value)| json!({"action_id":action_id(&page,name,"fill"),"value":value}));
    let result = tool(
        &mut server,
        "state_act_batch",
        json!({"state_id":page["state_id"],"items":items}),
    );
    assert_eq!(result["next"]["title"], "other");
    let fields = &result["items"];
    assert_eq!(
        fields[2]["verified"], false,
        "initial markup cannot verify a rewrite"
    );
    assert_eq!(fields[2]["observed_value"], "other");
    for i in [0, 1, 3] {
        assert_eq!(fields[i]["verified"], true, "{}", fields[i]);
        assert_eq!(fields[i]["observed_value"], inputs[i].1);
    }
    assert_eq!(fields[4]["dispatch"], "acknowledged");
    assert_eq!(fields[4]["verified"], false);
    assert!(fields[4]["observed_value"].is_null());
    assert!(!result.to_string().contains("private-marker"));
    let next = &result["next"];
    let typed = tool(
        &mut server,
        "state_act_batch",
        json!({
            "state_id":next["state_id"],
            "items":[{"action_id":action_id(next,"Changed","fill"),"operation":"type","value":"the"}]
        }),
    );
    assert_eq!(typed["items"][0]["observed_value"], "other");
    assert_eq!(typed["items"][0]["verified"], false);
}

#[test]
fn batch_does_not_credit_a_recreated_input() {
    let origin = fixture_origin();
    let mut server = ToolServer::launch().expect("launch");
    let page = navigate(&mut server, &format!("{origin}/replace"));
    let result = tool(
        &mut server,
        "state_act_batch",
        json!({
            "state_id": page["state_id"],
            "items": [{"action_id": action_id(&page, "Name", "fill"), "value":"Ada"}]
        }),
    );
    assert_eq!(result["next"]["title"], "replaced", "{result}");
    assert_eq!(result["items"][0]["dispatch"], "acknowledged", "{result}");
    assert_eq!(result["items"][0]["verified"], false, "{result}");
    let read = tool(
        &mut server,
        "state_read",
        json!({"entity_id": result["next"]["actions"][0]["entity"]}),
    );
    assert_eq!(read["facts"]["value"]["value"], "Ada", "{read}");
}

#[test]
fn same_value_preserves_independent_conflicts_and_gaps_after_repair() {
    let Some(mut server) = browser() else { return };
    let page = navigate(
        &mut server,
        r#"data:text/html,<title>0</title>
        <input aria-label="Source" value="a"><input aria-label="Copy" value="a">
        <input aria-label="Peer" value="a">
        <button onclick="document.title=Number(document.title)+1;
          const [s,c,p]=document.querySelectorAll('input');c.value='b';p.remove();
          setTimeout(()=>{c.value=s.value;document.body.prepend(p)},800)">Change</button>"#,
    );
    let fields = page["actions"].as_array().unwrap();
    let pair = |i: usize| json!({"op":"same_value","entity":fields[0]["entity"],"other":fields[i]["entity"]});
    let result = tool(
        &mut server,
        "state_act",
        json!({
            "state_id":page["state_id"],"action_id":action_id(&page,"Change","click"),"wait_ms":4000,
            "expect":{"op":"and","args":[{"op":"exists","role":"button"},pair(1),pair(2)]}
        }),
    );
    let check = &result["expectation"];
    assert_eq!(check["wait"]["status"], "satisfied", "{check}");
    assert_eq!(check["result"], "True");
    assert_eq!(
        check["history"],
        json!({"leaves":[1,2],"conflicts":[1],"gaps":[2]})
    );
    assert_eq!(title(&mut server), "1");
}

#[test]
fn same_value_distinguishes_wait_pin_from_post_transfer_and_rejects_clones() {
    let Some(mut server) = browser() else { return };
    let page = navigate(
        &mut server,
        r#"data:text/html,<input aria-label="Source" value="a">
        <input aria-label="Copy" value="b"><button onclick="const s=document.querySelector('input');s.replaceWith(s.cloneNode())">Clone</button>"#,
    );
    let pair = |view: &Value| json!({"op":"same_value","entity":view["actions"][0]["entity"],"other":view["actions"][1]["entity"]});
    let read = tool(
        &mut server,
        "state_read",
        json!({"state_id":page["state_id"],"expect":pair(&page)}),
    );
    assert_eq!(read["result"], "False");
    assert!(read.get("history").is_none());
    tool(
        &mut server,
        "state_eval",
        json!({"state_id":page["state_id"],"expression":"document.querySelectorAll('input')[1].value='a'"}),
    );
    let waited = tool(
        &mut server,
        "state_wait",
        json!({"state_id":page["state_id"],"expect":pair(&page)}),
    );
    assert_eq!(waited["status"], "satisfied", "{waited}");
    assert_eq!(waited["expectation"]["history"]["conflicts"], json!([0]));
    let next = &waited["next"];
    let cloned = tool(
        &mut server,
        "state_act",
        json!({"state_id":next["state_id"],
        "action_id":action_id(next,"Clone","click"),"expect":pair(next)}),
    );
    assert_eq!(cloned["expectation"]["result"], "Unknown", "{cloned}");
    assert_eq!(cloned["expectation"]["history"]["gaps"], json!([0]));
    let fresh = navigate(
        &mut server,
        r#"data:text/html,<input aria-label="Source" value="a"><input aria-label="Copy" value="b">"#,
    );
    let copied = tool(
        &mut server,
        "state_act",
        json!({"state_id":fresh["state_id"],
        "action_id":action_id(&fresh,"Copy","fill"),"value_from":action_id(&fresh,"Source","fill"),"expect":pair(&fresh)}),
    );
    assert_eq!(copied["expectation"]["result"], "True", "{copied}");
    assert_eq!(
        copied["expectation"]["history"],
        json!({"leaves":[0],"conflicts":[],"gaps":[]})
    );
}

#[test]
fn obligations_separate_reset_from_replacement_in_one_sample() {
    let Some(mut server) = browser() else { return };
    let page = navigate(
        &mut server,
        r#"data:text/html,
        <input aria-label="Region" value="North">
        <input aria-label="City" value="Town">
        <input aria-label="Code" value="123">
        <button onclick="const [r,c,k]=document.querySelectorAll('input');r.value='South';c.value='';k.replaceWith(k.cloneNode())">Change</button>"#,
    );
    let equals = |name, value| {
        let id = action_id(&page, name, "fill");
        let action = page["actions"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["id"] == id)
            .unwrap();
        json!({"op":"equals","entity":action["entity"],"field":"value","value":value})
    };
    let result = tool(
        &mut server,
        "state_act",
        json!({
            "state_id":page["state_id"], "action_id":action_id(&page,"Change","click"),
            "expect":{"op":"and","args":[equals("Region","South"),equals("City","Town"),
                equals("Code","123"),equals("City","Other")]}
        }),
    );
    let check = &result["expectation"];
    assert_eq!(check["result"], "False", "{check}");
    assert_eq!(check["basis"], json!({"decisive":[1]}));
    assert_eq!(
        check["obligations"],
        json!({"prior_true":[1,2],"conflicts":[1,3],"gaps":[2]})
    );
    assert_eq!(check["leaves"][2]["reason"], "target_unavailable");
    assert_eq!(check["observation_id"], result["next"]["observation_id"]);
    let next = &result["next"];
    let id = action_id(next, "Region", "fill");
    let entity = &next["actions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["id"] == id)
        .unwrap()["entity"];
    let waited = tool(
        &mut server,
        "state_wait",
        json!({
            "state_id":next["state_id"],"expect":{"op":"and","args":[
                {"op":"equals","entity":entity,"field":"value","value":"South"},
                {"op":"visible","entity":entity}
            ]}
        }),
    );
    assert_eq!(
        waited["expectation"]["obligations"],
        json!({"prior_true":[0,1],"conflicts":[],"gaps":[]}),
        "{waited}"
    );
}

#[test]
fn composable_expectations_check_the_pinned_pair_without_granting_effect() {
    let Some(mut server) = browser() else { return };
    let view = navigate(&mut server, &format!("{}/form", fixture_origin()));
    let id = action_id(&view, "Choice", "select");
    let entity = &view["actions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["id"] == id)
        .unwrap()["entity"];
    let matches = json!({"op":"equals","entity":entity,"field":"value","value":"2"});
    let initial = tool(
        &mut server,
        "state_read",
        json!({"state_id":view["state_id"],"expect":matches}),
    );
    assert_eq!(initial["result"], "False", "{initial}");
    assert_eq!(initial["basis"], json!({"decisive":[0]}));
    let exclusive = json!({"op":"and","args":[matches,{"op":"not","arg":matches}]});
    let before = tool(
        &mut server,
        "state_read",
        json!({"state_id":view["state_id"],"expect":exclusive}),
    );
    assert_eq!(before["basis"], json!({"decisive":[0]}));
    assert_eq!(before["observation_id"], initial["observation_id"]);
    let result = tool(
        &mut server,
        "state_act",
        json!({"state_id":view["state_id"],"action_id":id,"value":"2","expect":{"op":"and","args":[
            matches,{"op":"changed","entity":entity,"field":"value"},
            {"op":"unchanged","entity":entity,"field":"disabled"},
            {"op":"visible","entity":entity},{"op":"enabled","entity":entity},
            {"op":"contains","entity":entity,"field":"value","value":"2"},
            {"op":"exists","role":"combobox","name":"choice"}
        ]}}),
    );
    assert_eq!(
        result["expectation"]["result"], "True",
        "{}",
        result["expectation"]
    );
    assert_eq!(
        result["expectation"]["from_observation_id"],
        initial["observation_id"]
    );
    assert_eq!(
        result["expectation"]["basis"],
        json!({"decisive":[0,1,2,3,4,5,6]})
    );
    let next = &result["next"];
    let next_id = action_id(next, "Choice", "select");
    let next_entity = &next["actions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["id"] == next_id)
        .unwrap()["entity"];
    let current_match = json!({"op":"equals","entity":next_entity,"field":"value","value":"2"});
    let now = tool(
        &mut server,
        "state_read",
        json!({"state_id":next["state_id"],"expect":{"op":"and","args":[current_match,{"op":"not","arg":current_match}]}}),
    );
    assert_eq!(now["result"], "False");
    assert_eq!(now["basis"], json!({"decisive":[1]}));
    assert_eq!(now["observation_id"], result["next"]["observation_id"]);
    assert_eq!(
        result["expectation"]["observation_id"],
        result["next"]["observation_id"]
    );
    let dom = tool(
        &mut server,
        "state_eval",
        json!({"state_id":result["next"]["state_id"],"expression":"document.querySelector('select').value"}),
    );
    assert_eq!(dom["value"], "\"2\"");
    let page = navigate(&mut server, &format!("{}/replace", fixture_origin()));
    let id = action_id(&page, "Name", "fill");
    let after = tool(
        &mut server,
        "state_act",
        json!({"state_id":page["state_id"],"action_id":id,"value":"x",
        "expect":{"op":"equals","entity":page["actions"][0]["entity"],"field":"value","value":"x"}}),
    );
    assert_eq!(after["expectation"]["result"], "Unknown", "{after}");
    assert_eq!(
        after["expectation"]["basis"],
        json!({"unresolved":{"observation":[0]}})
    );
    assert_eq!(
        after["expectation"]["leaves"][0]["reason"],
        "target_unavailable"
    );
}

#[test]
fn asserted_defaults_execute_only_matching_capabilities() {
    let Some(mut server) = browser() else { return };
    let view = navigate(&mut server, &format!("{}/form", fixture_origin()));
    let fill = action_id(&view, "Amount", "fill");
    let click = action_id(&view, "Agree", "click");
    let invalid = call(
        &mut server,
        "state_act_batch",
        &json!({"state_id":view["state_id"],"items":[
            {"action_id":fill,"operation":"fill","value":"42"},
            {"action_id":click,"operation":"select","value":"2"}
        ]}),
    );
    assert_eq!(invalid["isError"], true, "{invalid}");
    let view = tool(&mut server, "state_snapshot", json!({}));
    assert_eq!(view["title"], "starting");
    let fill = action_id(&view, "Amount", "fill");
    let select = action_id(&view, "Choice", "select");
    let result = tool(
        &mut server,
        "state_act_batch",
        json!({"state_id":view["state_id"],"items":[
            {"action_id":fill,"operation":"fill","value":"42"},
            {"action_id":select,"operation":"select","value":"2"}
        ]}),
    );
    assert_eq!(result["status"], "complete", "{result}");
    assert_eq!(result["items"][0]["observed_value"], "42");
    assert_eq!(result["items"][1]["observed_value"], "2");
    let next = &result["next"];
    let clicked = tool(
        &mut server,
        "state_act",
        json!({"state_id":next["state_id"],"action_id":action_id(next,"Agree","click"),"operation":"click"}),
    );
    assert_eq!(clicked["dispatch"], "acknowledged");
    assert_eq!(title(&mut server), "checked:true");
}

#[test]
fn disjoint_action_ids_do_not_establish_independence() {
    let Some(mut server) = browser() else { return };
    let mut surface = None;
    for coupled in [false, true] {
        for mode in ["sequential", "batch", "reverse"] {
            let html = format!(
                r#"data:text/html;charset=utf-8,<input aria-label="First"><input aria-label="Second">
<script>(()=>{{
const [a,b]=document.querySelectorAll('input');
const linked={coupled};
b.addEventListener('input',()=>{{if(linked)a.value=''}});
}})()</script>"#
            );
            let view = navigate(&mut server, &html);
            assert_eq!(
                surface.get_or_insert_with(|| view["actions"].clone()),
                &view["actions"]
            );
            let first = action_id(&view, "First", "fill");
            let second = action_id(&view, "Second", "fill");
            assert_ne!(first, second);
            let start = Instant::now();
            let (last, bytes, calls) = if mode == "batch" {
                let result = tool(
                    &mut server,
                    "state_act_batch",
                    json!({
                        "state_id":view["state_id"],"items":[{"action_id":first,"value":"a"},{"action_id":second,"value":"b"}]
                    }),
                );
                assert_eq!(
                    result["status"],
                    if coupled { "partial" } else { "complete" },
                    "{result}"
                );
                assert_eq!(result["items"][0]["verified"], !coupled);
                assert_eq!(result["items"][1]["verified"], true);
                (next_view(&result), result.to_string().len(), 1)
            } else {
                let mut requests = [("First", "a"), ("Second", "b")];
                if mode == "reverse" {
                    requests.reverse();
                }
                let a = act(
                    &mut server,
                    &view,
                    requests[0].0,
                    "fill",
                    Some(requests[0].1),
                );
                assert_eq!(a["effect"], "satisfied");
                let b = act(
                    &mut server,
                    &next_view(&a),
                    requests[1].0,
                    "fill",
                    Some(requests[1].1),
                );
                assert_eq!(b["effect"], "satisfied");
                (next_view(&b), a.to_string().len() + b.to_string().len(), 2)
            };
            let elapsed = start.elapsed().as_millis();
            let captures =
                last["observation_id"].as_u64().unwrap() - view["observation_id"].as_u64().unwrap();
            let dom = tool(
                &mut server,
                "state_eval",
                json!({"state_id":last["state_id"],"expression":"Array.from(document.querySelectorAll('input'), e=>e.value)"}),
            );
            let expected = if coupled && mode != "reverse" {
                ""
            } else {
                "a"
            };
            assert_eq!(dom["value"], json!([expected, "b"]).to_string());
            eprintln!(
                "coupled={coupled} mode={mode} calls={calls} captures={captures} bytes={bytes} ms={elapsed}"
            );
        }
    }
}

#[test]
fn batch_fills_two_fields_reaches_the_page() {
    let Some(mut server) = browser() else { return };
    let origin = fixture_origin();
    let view = navigate(&mut server, &format!("{origin}/form"));
    let amount = action_id(&view, "Amount", "fill");
    let choice = action_id(&view, "Choice", "select");
    let result = tool(
        &mut server,
        "state_act_batch",
        json!({
            "state_id": view["state_id"],
            "items": [
                { "action_id": amount, "value": "42" },
                { "action_id": choice, "value": "2" }
            ]
        }),
    );
    assert_eq!(result["items"][0]["dispatch"], "acknowledged", "{result}");
    assert_eq!(result["items"][1]["dispatch"], "acknowledged", "{result}");
    assert_eq!(result["items"][1]["verified"], true, "{result}");
    assert_eq!(
        result["items"][1]["evidence"]["selection"]["label"],
        "Option 2"
    );
    assert_eq!(title(&mut server), "choice:2");
}

#[test]
fn selecting_an_option_reaches_the_page() {
    let Some(mut server) = browser() else { return };
    let origin = fixture_origin();
    let view = navigate(&mut server, &format!("{origin}/form"));
    let after = act(&mut server, &view, "Choice", "select", Some("2"));
    assert_eq!(after["dispatch"], "acknowledged", "{after}");
    assert_eq!(after["effect"], "satisfied", "{after}");
    assert_eq!(after["observed_value"], "2");
    assert_eq!(after["evidence"]["selection"]["label"], "Option 2");
    assert_eq!(title(&mut server), "choice:2");
}

#[test]
fn selection_evidence_follows_live_owner_not_default_or_lookalike() {
    let Some(mut server) = browser() else { return };
    let view = navigate(
        &mut server,
        r#"data:text/html;charset=utf-8,<h2>配送</h2><select aria-label="Region" onchange="document.querySelectorAll('select')[1].value='c'"><option selected value="a">First</option><optgroup label="group"><option value="b" label="北京">Other</option></optgroup></select>
    <h2>账单</h2><select aria-label="Region"><option value="a">First</option><option value="c">上海</option></select>
    <select aria-label="Duplicate" onchange="this.selectedIndex=2"><option value="a">Default</option><option value="b">One</option><option value="b">Two</option><option value="trigger">Trigger</option></select>
    <select aria-label="Replace" onchange="this.replaceWith(this.cloneNode(true))"><option value="a">First</option><option value="b">Second</option></select>"#,
    );
    let first = act(&mut server, &view, "Region", "select", Some("b"));
    let evidence = &first["evidence"]["selection"];
    assert_eq!(evidence["heading"], "配送", "{first}");
    assert_eq!(evidence["label"], "北京");
    assert_eq!(first["observed_value"], "b");
    let peers = first["selection_changes"]["items"].as_array().unwrap();
    assert_eq!(peers.len(), 1);
    assert_eq!(peers[0]["heading"], "账单");
    assert_eq!(peers[0]["from"], "a");
    assert_eq!(peers[0]["to"], "c");
    assert_eq!(peers[0]["label"], "上海");
    let ambiguous = call(
        &mut server,
        "state_act",
        &json!({
            "state_id":first["next"]["state_id"],
            "action_id":action_id(&first["next"],"Duplicate","select"),
            "value":"b"
        }),
    );
    assert_eq!(ambiguous["isError"], true, "{ambiguous}");
    // The change handler still lands on the second duplicate. Observe the
    // actual selected label even when the requested option was different.
    let duplicate = act(
        &mut server,
        &first["next"],
        "Duplicate",
        "select",
        Some("trigger"),
    );
    assert_ne!(duplicate["effect"], "satisfied");
    assert_eq!(duplicate["observed_value"], "b");
    assert_eq!(duplicate["evidence"]["selection"]["label"], "Two");
    assert!(duplicate.get("selection_changes").is_none());
    let replaced = act(
        &mut server,
        &duplicate["next"],
        "Replace",
        "select",
        Some("b"),
    );
    assert_eq!(replaced["effect"], "inconclusive", "{replaced}");
    assert!(replaced["evidence"].get("selection").is_none());
    assert!(replaced.get("selection_changes").is_none());
}

#[test]
fn selecting_an_absent_option_reports_the_domain_without_mutating() {
    let Some(mut server) = browser() else { return };
    let origin = fixture_origin();
    let view = navigate(&mut server, &format!("{origin}/form"));
    let choice = action_id(&view, "Choice", "select");
    for value in ["nope", "3"] {
        let response = call(
            &mut server,
            "state_act",
            &json!({
                "state_id": view["state_id"],
                "action_id": choice,
                "value": value
            }),
        );
        assert_eq!(response["isError"], true, "{response}");
        let text = response["content"][0]["text"].as_str().expect("error text");
        assert!(text.contains("not in the observed domain"), "{text}");
        assert!(text.contains("Option 1"), "{text}");
        assert!(text.contains("Option 2"), "{text}");
        if value == "3" {
            assert!(text.contains("Disabled"), "{text}");
        }
    }
    assert_eq!(title(&mut server), "starting");
}

#[test]
fn keyboard_focus_is_observed_even_outside_the_action_cap() {
    let Some(mut server) = browser() else { return };
    let page = navigate(
        &mut server,
        "data:text/html;charset=utf-8,<input aria-label='搜索'><button aria-pressed=false>下一页</button>",
    );
    let result = tool(
        &mut server,
        "state_act",
        json!({
            "state_id":page["state_id"],"action_id":action_id(&page,"搜索","fill"),
            "operation":"press","key":"Tab","cap":1,"compact":true
        }),
    );
    let changes = &result["control_changes"];
    assert_eq!(changes["focused_action"]["name"], "下一页", "{result}");
    assert_eq!(changes["items"], json!([]));
    assert_eq!(result["effect"], "inconclusive");
    let live = tool(
        &mut server,
        "state_eval",
        json!({
            "state_id":result["next"]["state_id"],
            "expression":"document.activeElement.textContent"
        }),
    );
    assert!(live["value"].as_str().unwrap().contains("下一页"));
}

#[test]
fn remote_owner_focus_does_not_authorize_a_redirected_child() {
    let Some(mut server) = browser() else { return };
    navigate(&mut server, &format!("{}/cross-site", fixture_origin()));
    let page = tool(&mut server, "state_snapshot", json!({}));
    let result = tool(
        &mut server,
        "state_act",
        json!({
            "state_id":page["state_id"],"action_id":action_id(&page,"Redirect","fill"),"value":"wrong"
        }),
    );
    assert_eq!(result["dispatch"], "unknown", "{result}");
    assert!(
        result["detail"]
            .as_str()
            .unwrap()
            .contains("did not retain focus"),
        "{result}"
    );
    assert_eq!(title(&mut server), "redirected");
}

#[test]
fn foreign_iframe_does_not_remove_local_link_evidence() {
    let Some(mut server) = browser() else { return };
    let origin = fixture_origin();
    navigate(&mut server, &format!("{origin}/cross-site"));
    let first = tool(&mut server, "state_tabs", json!({"action":"list"}))["current"].clone();
    let unsupported = |v: &Value| {
        v["issues"]
            .as_array()
            .unwrap()
            .iter()
            .any(|issue| issue.as_str().unwrap().contains("UnsupportedFrame"))
    };
    let own = tool(&mut server, "state_snapshot", json!({}));
    assert!(!unsupported(&own), "{own}");
    let child = tool(
        &mut server,
        "state_find",
        json!({"name":"a","role":"button"}),
    );
    assert_eq!(child["matched"], 1, "{child}");
    let field = action_id(&own, "Note", "fill");
    let edit = json!({"state_id":own["state_id"],"action_id":field,"value":"sample"});
    let style = |server: &mut ToolServer, expr: &str| {
        tool(
            server,
            "state_eval",
            json!({"state_id":own["state_id"],"expression":expr}),
        );
    };
    style(
        &mut server,
        "document.body.insertAdjacentHTML('beforeend','<div style=\"position:fixed;inset:0;background:white\"></div>');true",
    );
    let refused = call(&mut server, "state_act", &edit);
    assert_eq!(refused["isError"], true, "{refused}");
    style(&mut server, "document.querySelector('div').remove();true");
    let sent = tool(&mut server, "state_act", edit);
    assert_eq!(sent["dispatch"], "acknowledged", "{}", sent["detail"]);
    assert_eq!(title(&mut server), "sample");
    tool(
        &mut server,
        "state_tabs",
        json!({"action":"open","url":"about:blank"}),
    );
    let local = navigate(
        &mut server,
        "data:text/html,<a href='%23topic'>Topic</a><section id=topic><p>Local</p></section>",
    );
    assert!(!unsupported(&local), "{local}");
    let found = tool(&mut server, "state_find", json!({"name":"Topic"}));
    assert_eq!(found["link_evidence"]["items"][0]["paragraph"], "Local");
    tool(
        &mut server,
        "state_tabs",
        json!({"action":"switch","tab":first}),
    );
    let again = tool(&mut server, "state_snapshot", json!({}));
    assert!(!unsupported(&again), "{again}");
    let child = tool(
        &mut server,
        "state_find",
        json!({"name":"a","role":"button"}),
    );
    let result = tool(
        &mut server,
        "state_act",
        json!({"state_id":again["state_id"],"action_id":child["candidates"][0]["actions"][0]["id"]}),
    );
    assert_eq!(result["dispatch"], "acknowledged");
    assert_eq!(title(&mut server), "clicked");
}

#[test]
fn fragment_links_bind_destination_evidence_to_the_delivered_action() {
    let Some(mut server) = browser() else { return };
    let html = format!(
        "data:text/html;charset=utf-8,<ul><li><a href='%23first'>Read</a>\
         <a href='%23second'>Other</a></li><li><a href='%23term'>Read</a></li></ul>\
         <section id=first><p>First <code>inline</code> text</p></section>\
         <details open><summary><span id=second>Title</span></summary>\
         <p>{}</p></details><dl><dt id=term>Term</dt><dd><p>Definition</p></dd></dl>",
        "界".repeat(180)
    );
    let page = navigate(&mut server, &html);
    let found = tool(
        &mut server,
        "state_find",
        json!({"name":"Read","role":"link"}),
    );
    let links = &found["link_evidence"];
    assert_eq!(links["state_id"], page["state_id"]);
    assert_eq!(links["observation_id"], page["observation_id"]);
    let items = links["items"].as_array().unwrap();
    assert_eq!(items.len(), 2);
    // Ranking can differ from document order. Join by ID, never by label.
    let actions = &page["actions"];
    let find_item = |index: usize| {
        items
            .iter()
            .find(|item| item["action_id"] == actions[index]["id"])
            .unwrap()
    };
    assert_eq!(find_item(0)["paragraph"], "First inline text");
    assert_eq!(find_item(2)["paragraph"], "Definition");
    let ids = [&actions[0]["entity"], &actions[2]["entity"]];
    let read = tool(
        &mut server,
        "state_read",
        json!({"state_id":page["state_id"],"entity_ids":ids}),
    );
    let evidence = &read["link_evidence"]["items"];
    assert_eq!(&evidence[0], find_item(0));
    assert_eq!(evidence[1]["action_id"], actions[1]["id"]);
    assert_eq!(evidence[1]["relation"], "disclosure");
    assert_eq!(evidence[1]["paragraph"], "界".repeat(160));
    assert_eq!(evidence[1]["truncated"], true);
    assert_eq!(&evidence[2], find_item(2));
    let stored = tool(&mut server, "state_observe", json!({"refresh":false}));
    assert_eq!(stored["observation_id"], page["observation_id"]);
}

#[test]
fn fragment_evidence_rejects_ambiguous_external_and_excluded_text() {
    let Some(mut server) = browser() else { return };
    let html = "data:text/html,<a href='%23a'>A</a><a href='%23b'>B</a>\
      <a href='%23c'>C</a><a href='%23d'>D</a><a href='%23e'>E</a>\
      <a href='%23f'>F</a><a href='other%23g'>G</a>\
      <section id=a><p>One</p></section><div hidden id=a>Two</div>\
      <section id=b><p hidden>Hidden</p></section>\
      <section id=c><p contenteditable>Private</p></section>\
      <section id=d><section><p>Nested</p></section></section>\
      <dl><dt id=e>E</dt><dd><p>One</p></dd><dd><p>Two</p></dd></dl>\
      <details><summary id=f>Closed</summary><p>Hidden</p></details>\
      <section id=g><p>Local</p></section>";
    navigate(&mut server, html);
    let found = tool(&mut server, "state_find", json!({"role":"link"}));
    assert_eq!(found["matched"], 7);
    assert!(found.get("link_evidence").is_none(), "{found}");
    let mut budget = String::new();
    for id in 0..6 {
        use std::fmt::Write as _;
        write!(
            budget,
            "<a href='%23s{id}'>Link{id}</a><section id=s{id}><p>Paragraph{id}</p></section>"
        )
        .unwrap();
    }
    let page = navigate(&mut server, &format!("data:text/html,{budget}"));
    let found = tool(&mut server, "state_find", json!({"role":"link"}));
    assert_eq!(found["link_evidence"]["omitted"], 2);
    assert_eq!(found["link_evidence"]["items"].as_array().unwrap().len(), 4);
    navigate(
        &mut server,
        &format!("data:text/html,<base href='https://example.test/'>{budget}"),
    );
    let found = tool(&mut server, "state_find", json!({"role":"link"}));
    assert!(found.get("link_evidence").is_none());
    let stale = call(
        &mut server,
        "state_read",
        &json!({"state_id":page["state_id"],"entity_id":0}),
    );
    assert_eq!(stale["isError"], true);
}

#[test]
fn empty_search_shows_only_bounded_stored_layout_evidence() {
    let Some(mut server) = browser() else { return };
    let long = "İ界".repeat(120);
    let page = navigate(
        &mut server,
        &format!(
            "data:text/html;charset=utf-8,<h2>Section <b>One</b></h2>\
        <p>{long}<code>Résumé</code> text{long}</p><p>Résumé again</p>\
        <div hidden>Résumé secret</div><div aria-hidden=true>Résumé secret</div>\
        <textarea>privateword</textarea><button>Apply</button>"
        ),
    );
    for name in ["state_expand", "state_entities"] {
        let result = tool(&mut server, name, json!({"query":"résumé","cap":1}));
        assert_eq!(result["state_id"], page["state_id"]);
        assert_eq!(result["matched"], 0, "{result}");
        assert_eq!(result["shown"], 0);
        let text = &result["rendered_text"];
        assert_eq!(text["observation_id"], page["observation_id"]);
        assert_eq!(text["omitted_blocks"], 1);
        let item = &text["items"][0];
        assert_eq!(item["preceding_heading"], "Section One");
        let body = item["text"].as_str().unwrap();
        assert!(body.contains("Résumé text"));
        assert_eq!(body.chars().count(), 160);
        assert_eq!(item["prefix_omitted"], true);
        assert_eq!(item["suffix_omitted"], true);
        for query in ["Apply", "secret", "privateword", "absent"] {
            let other = tool(&mut server, name, json!({"query":query}));
            assert!(other.get("rendered_text").is_none());
        }
    }
    let stored = tool(&mut server, "state_observe", json!({"refresh":false}));
    assert_eq!(stored["observation_id"], page["observation_id"]);
}

#[test]
fn rendered_changes_show_results_and_rows_without_credit_or_hidden_text() {
    let Some(mut server) = browser() else { return };
    let prefix = "界".repeat(220);
    let page = navigate(
        &mut server,
        &format!(
            r#"data:text/html;charset=utf-8,
      <pre>{prefix}<b>sum</b> <i>USD</i>%0A<span>10</span></pre>
      <table><tr><td>Price</td><td>10</td></tr></table>
      <output>10</output><div role=alert hidden>Check total</div>
      <div aria-hidden=true>secret</div><textarea>private</textarea>
      <button onclick="document.querySelector('span').textContent='20';
        document.querySelectorAll('td')[1].textContent='20';
        document.querySelector('output').value='20';
        document.querySelector('[role=alert]').hidden=false;
        document.querySelector('[aria-hidden]').textContent='secret-marker';
        document.querySelector('textarea').textContent='private-marker'">Update</button>"#
        ),
    );
    let result = act(&mut server, &page, "Update", "click", None);
    let changes = &result["content_changes"];
    let items = &changes["items"];
    assert_eq!(
        items[0],
        json!({"kind":"alert","change":"first_observed","text":"Check total"}),
        "{changes}"
    );
    assert_eq!(
        items[1],
        json!({"kind":"output","change":"changed","text":"20"})
    );
    assert_eq!(items[2]["text"], "Price 20");
    assert_eq!(items[3]["prefix_omitted"], true);
    let excerpt = items[3]["text"].as_str().unwrap();
    assert!(
        excerpt.ends_with("sum USD\n20") && excerpt.chars().count() == 160,
        "{excerpt}"
    );
    assert_eq!(changes["omitted"], 0);
    assert!(!changes.to_string().contains("marker"));
    assert_eq!(result["effect"], "inconclusive");
    let again = act(&mut server, &result["next"], "Update", "click", None);
    assert!(again.get("content_changes").is_none(), "{again}");
}

#[test]
fn batch_content_is_bounded_and_replacement_is_not_an_edit() {
    let Some(mut server) = browser() else { return };
    let page = navigate(
        &mut server,
        r#"data:text/html,<p>old</p>
        <button onclick="document.querySelector('p').outerHTML='<p>new</p><p>B</p><p>C</p><p>D</p><p>E</p>'">Replace</button>
        <button onclick="document.querySelector('output').value='Done'">Finish</button><output>Waiting</output>"#,
    );
    let items =
        ["Replace", "Finish"].map(|name| json!({"action_id":action_id(&page,name,"click")}));
    let result = tool(
        &mut server,
        "state_act_batch",
        json!({"state_id":page["state_id"],"items":items,"compact":true}),
    );
    let changes = &result["content_changes"];
    assert_eq!(changes["omitted"], 2, "{result}");
    assert_eq!(changes["items"][0]["text"], "Done");
    assert_eq!(
        changes["items"][1],
        json!({"kind":"text","change":"first_observed","text":"new"})
    );
    assert_eq!(
        changes["to_observation_id"],
        result["next"]["observation_id"]
    );
    assert!(
        result["items"]
            .as_array()
            .unwrap()
            .iter()
            .all(|i| i["verified"] == false && i.get("content_changes").is_none())
    );
}

#[test]
fn control_changes_include_peers_but_not_recreated_controls() {
    let Some(mut server) = browser() else { return };
    let page = navigate(
        &mut server,
        "data:text/html,<input type=radio name=g aria-label=First checked><input type=radio name=g aria-label=Second><button onclick=\"this.outerHTML='<button aria-pressed=true>Replace</button>'\" aria-pressed=false>Replace</button>",
    );
    let result = act(&mut server, &page, "Second", "click", None);
    let next = &result["next"];
    assert_eq!(result["effect"], "inconclusive");
    assert_eq!(
        result["control_changes"]["items"],
        json!([
            {"next_action_id":action_id(next,"First","click"),"name":"First","property":"checked","from":"true","to":"false"},
            {"next_action_id":action_id(next,"Second","click"),"name":"Second","property":"checked","from":"false","to":"true"}
        ]),
        "{result}"
    );
    let replaced = act(&mut server, next, "Replace", "click", None);
    assert_eq!(replaced["dispatch"], "acknowledged");
    assert!(replaced.get("control_changes").is_none());
}

#[test]
fn batch_control_changes_are_bounded_and_shared() {
    use std::fmt::Write as _;
    let Some(mut server) = browser() else { return };
    let mut controls = String::new();
    for i in 0..8 {
        write!(controls, "<input type=checkbox aria-label=Box{i}>").unwrap();
    }
    let page = navigate(&mut server, &format!("data:text/html,{controls}"));
    let items = (0..8)
        .map(|i| json!({"action_id":action_id(&page,&format!("Box{i}"),"click")}))
        .collect::<Vec<_>>();
    let result = tool(
        &mut server,
        "state_act_batch",
        json!({"state_id":page["state_id"],"items":items,"compact":true,"cap":1}),
    );
    assert_eq!(result["control_changes"]["omitted"], 2, "{result}");
    assert_eq!(result["control_changes"]["items"][5]["name"], "Box5");
    assert_eq!(
        result["control_changes"]["items"].as_array().unwrap().len(),
        6
    );
    assert!(
        result["items"]
            .as_array()
            .unwrap()
            .iter()
            .all(|i| i["verified"] == false)
    );
}

#[test]
fn checking_a_box_reaches_the_page() {
    let Some(mut server) = browser() else { return };
    let origin = fixture_origin();
    let view = navigate(&mut server, &format!("{origin}/form"));
    let after = act(&mut server, &view, "Agree", "click", None);
    assert_eq!(after["dispatch"], "acknowledged", "{after}");
    assert_eq!(after["evidence"]["control"], "checked false -> true");
    assert_eq!(after["effect"], "inconclusive");
    assert_eq!(title(&mut server), "checked:true");
}

#[test]
fn submitting_a_form_navigates_and_exposes_the_result() {
    let Some(mut server) = browser() else { return };
    let origin = fixture_origin();
    let view = navigate(&mut server, &format!("{origin}/login"));
    let filled = act(&mut server, &view, "Username", "fill", Some("tomsmith"));
    let view = next_view(&filled);
    let filled = act(
        &mut server,
        &view,
        "Password",
        "fill",
        Some("SuperSecretPassword"),
    );
    let view = next_view(&filled);
    let after = act(&mut server, &view, "Sign in", "click", None);
    assert_eq!(after["dispatch"], "acknowledged", "{after}");
    // The POST and the redirect are asynchronous; wait for the new document
    // instead of assuming it committed before the first snapshot.
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let snapshot = tool(&mut server, "state_snapshot", json!({}));
        if snapshot["url"]
            .as_str()
            .unwrap_or_default()
            .ends_with("/secure")
        {
            assert_eq!(snapshot["title"], "secure", "{snapshot}");
            break;
        }
        assert!(
            Instant::now() < deadline,
            "form submit never reached /secure: {snapshot}"
        );
        thread::sleep(Duration::from_millis(100));
        tool(&mut server, "state_observe", json!({}));
    }
}

#[test]
fn repeated_controls_keep_names_and_are_searchable_by_panel() {
    let Some(mut server) = browser() else { return };
    let page = navigate(
        &mut server,
        "data:text/html;charset=utf-8,<main><h3>配送 <span hidden>secret</span></h3><div><div><input aria-label='地址'></div></div><h3>账单 <em>Billing</em></h3><div><input aria-label='地址'></div><div><input aria-label='地址'></div></main>",
    );
    let actions = page["actions"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|a| a["kind"] == "fill")
        .collect::<Vec<_>>();
    assert_eq!(actions.len(), 3);
    assert!(actions.iter().all(|a| a["name"] == "地址"));
    assert_eq!(actions[0]["heading"], "配送");
    assert_eq!(actions[1]["heading"], "账单 Billing");
    assert!(actions[2].get("heading").is_none());
    let found = tool(
        &mut server,
        "state_find",
        json!({"name":"billing","action":"fill"}),
    );
    assert_eq!(found["matched"], 1, "{found}");
    let id = &found["candidates"][0]["actions"][0]["id"];
    assert_eq!(*id, actions[1]["id"]);
    let entities = tool(&mut server, "state_entities", json!({"query":"账单"}));
    assert!(
        entities["entities"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["id"] == actions[1]["entity"])
    );
    let expanded = tool(&mut server, "state_expand", json!({"query":"账单"}));
    assert!(
        expanded["surface"]
            .as_str()
            .unwrap()
            .contains("heading=\"账单 Billing\"")
    );
    let result = tool(
        &mut server,
        "state_act",
        json!({"state_id":page["state_id"],"action_id":id,"value":"B"}),
    );
    assert_eq!(result["effect"], "satisfied", "{result}");
    let check = tool(
        &mut server,
        "state_eval",
        json!({"state_id":result["next"]["state_id"],"expression":"Array.from(document.querySelectorAll('input'),i=>i.value).join('|')"}),
    );
    assert_eq!(check["value"], "\"|B|\"");
}

#[test]
fn one_search_model_answers_find_entities_and_expand() {
    let origin = fixture_origin();
    let mut server = ToolServer::launch().expect("launch");
    navigate(&mut server, &format!("{origin}/form"));

    let found = tool(
        &mut server,
        "state_find",
        json!({ "role": "textbox", "name": "Amount", "action": "fill" }),
    );
    assert_eq!(found["matched"], 1, "{found}");

    let entities = tool(&mut server, "state_entities", json!({ "query": "Amount" }));
    assert!(
        entities["matched"].as_u64().is_some_and(|n| n >= 1),
        "{entities}"
    );

    let expanded = tool(
        &mut server,
        "state_expand",
        json!({ "query": "Amount", "cap": 8 }),
    );
    assert!(
        expanded["matched"].as_u64().is_some_and(|n| n >= 1),
        "{expanded}"
    );
}

#[test]
fn material_names_follow_one_cascade_live() {
    let origin = fixture_origin();
    let mut server = ToolServer::launch().expect("launch");
    navigate(&mut server, &format!("{origin}/names"));

    let wrapped = tool(
        &mut server,
        "state_find",
        json!({ "role": "textbox", "name": "Wrapped label", "action": "fill" }),
    );
    assert_eq!(wrapped["matched"], 1, "{wrapped}");

    let column = tool(
        &mut server,
        "state_find",
        json!({ "role": "textbox", "name": "Column label", "action": "fill" }),
    );
    assert_eq!(column["matched"], 0, "{column}");

    let send = tool(
        &mut server,
        "state_find",
        json!({ "role": "button", "name": "Send", "action": "click" }),
    );
    assert_eq!(send["matched"], 1, "{send}");

    let save = tool(
        &mut server,
        "state_find",
        json!({ "role": "button", "name": "Save", "action": "click" }),
    );
    assert_eq!(save["matched"], 1, "{save}");
}

#[test]
fn a_shared_browser_gets_a_new_owned_tab() {
    // The session must never attach to the first page of a browser it did not
    // launch: that page may belong to browse or to a human.
    let mut adapter = adapter_cdp::CdpAdapter::launch().expect("launch Chromium");
    let before = adapter.targets().expect("targets").len();
    let opened = adapter
        .open_target("about:blank")
        .expect("open an owned tab");
    let after = adapter.targets().expect("targets");
    assert!(
        after.iter().any(|target| target.target == opened),
        "opened target is not listed: {after:?}"
    );
    assert!(
        after.len() > before,
        "open_target did not create a tab: {before} -> {}",
        after.len()
    );
}

#[test]
fn tabs_open_switch_and_close_keep_refs_scoped() {
    let origin = fixture_origin();
    let mut server = ToolServer::launch().expect("launch");
    let _first = navigate(&mut server, &format!("{origin}/form"));
    let list = tool(&mut server, "state_tabs", json!({ "action": "list" }));
    let first_tab = list["current"].as_u64().expect("current tab");
    assert_eq!(list["tabs"].as_array().expect("tabs").len(), 1);

    let opened = tool(
        &mut server,
        "state_tabs",
        json!({ "action": "open", "url": format!("{origin}/late") }),
    );
    let second_tab = opened["tab"].as_u64().expect("new tab");
    assert_ne!(second_tab, first_tab);

    let second_view = tool(&mut server, "state_snapshot", json!({}));
    let second_state = second_view["state_id"].as_u64().expect("state id");
    let stale_action = action_id(&second_view, "Start", "click");

    let switched = tool(
        &mut server,
        "state_tabs",
        json!({ "action": "switch", "tab": first_tab }),
    );
    assert_eq!(switched["tab"].as_u64(), Some(first_tab));

    let stale = call(
        &mut server,
        "state_act",
        &json!({ "state_id": second_state, "action_id": stale_action }),
    );
    assert_eq!(stale["isError"], true, "{stale}");

    let closed = tool(
        &mut server,
        "state_tabs",
        json!({ "action": "close", "tab": second_tab }),
    );
    assert!(
        !closed["tabs"]
            .as_array()
            .expect("tabs")
            .iter()
            .any(|tab| tab["tab"] == second_tab),
        "{closed}"
    );
    assert_eq!(closed["current"].as_u64(), Some(first_tab));

    let missing = call(
        &mut server,
        "state_tabs",
        &json!({ "action": "switch", "tab": 999_999 }),
    );
    assert_eq!(missing["isError"], true, "{missing}");
}

#[test]
fn cursors_expire_across_tab_changes_even_after_new_pages_are_issued() {
    let origin = fixture_origin();
    let mut server = ToolServer::launch().expect("launch");
    navigate(&mut server, &format!("{origin}/form"));
    let first = tool(&mut server, "state_tabs", json!({"action":"list"}))["current"].clone();
    let mut saved = Vec::new();
    let mut check = |server: &mut ToolServer, step: &str| {
        let view = tool(server, "state_observe", json!({"refresh":false,"cap":1}));
        let fresh = view["envelope"]["next_cursor"]
            .as_str()
            .expect("cursor")
            .to_owned();
        for old in &saved {
            let stale = call(server, "state_expand", &json!({"cursor":old,"cap":1}));
            assert_eq!(stale["isError"], true, "{step}: {stale}");
            assert!(
                stale["content"][0]["text"]
                    .as_str()
                    .is_some_and(|s| s.contains("READ_EXPIRED")),
                "{step}: {stale}"
            );
        }
        let page = tool(server, "state_expand", json!({"cursor":fresh,"cap":1}));
        assert_eq!(page["state_id"], view["state_id"]);
        assert_eq!(page["shown"], 1);
        saved.push(fresh);
    };
    check(&mut server, "initial");
    tool(
        &mut server,
        "state_tabs",
        json!({"action":"open","url":format!("{origin}/login")}),
    );
    check(&mut server, "open");
    tool(
        &mut server,
        "state_tabs",
        json!({"action":"switch","tab":first}),
    );
    check(&mut server, "switch");
    tool(
        &mut server,
        "state_tabs",
        json!({"action":"close","tab":first}),
    );
    navigate(&mut server, &format!("{origin}/form"));
    check(&mut server, "close and rebind");
}

#[test]
fn stale_recovery_shows_current_context_without_replaying_a_reused_id() {
    let Some(mut server) = browser() else { return };
    let origin = fixture_origin();
    let first = navigate(&mut server, &format!("{origin}/a"));
    let second = navigate(&mut server, &format!("{origin}/b"));
    let id = action_id(&first, "a", "click");
    assert_eq!(id, action_id(&second, "b", "click"));
    let stale = call(
        &mut server,
        "state_act",
        &json!({"state_id":first["state_id"],"action_id":id}),
    );
    assert_eq!(stale["isError"], true);
    let text = stale["content"][0]["text"].as_str().unwrap();
    let error: Value = serde_json::from_str(text).unwrap();
    assert_eq!(error["request_executed"], false);
    let view = &error["recovery"];
    assert_eq!(view["state_id"], second["state_id"]);
    assert_eq!(view["observation_id"], second["observation_id"]);
    assert_eq!(view["actions"], second["actions"]);
    let stored = tool(&mut server, "state_observe", json!({"refresh":false}));
    assert_eq!(stored["observation_id"], second["observation_id"]);
    eprintln!(
        "rejection={} stored_read={}",
        text.len(),
        stored.to_string().len()
    );
    assert_eq!(title(&mut server), "b");
}

#[test]
fn opening_a_tab_rejects_the_previous_first_action_immediately() {
    let origin = fixture_origin();
    let mut server = ToolServer::launch().expect("launch");
    let first = navigate(&mut server, &format!("{origin}/a"));
    let saved = json!({
        "state_id": first["state_id"],
        "action_id": action_id(&first, "a", "click")
    });
    let opened = tool(
        &mut server,
        "state_tabs",
        json!({
            "action": "open", "url": format!("{origin}/b")
        }),
    );
    let stale = call(&mut server, "state_act", &saved);
    let current = tool(&mut server, "state_snapshot", json!({}));
    assert_eq!(current["title"], "b", "{stale}");
    assert_eq!(stale["isError"], true, "{stale}");
    assert_ne!(opened["state_id"], first["state_id"]);
    act(&mut server, &current, "b", "click", None);
    assert_eq!(title(&mut server), "clicked-b");
    tool(
        &mut server,
        "state_tabs",
        json!({"action":"close", "tab":opened["tab"]}),
    );
    let rebound = navigate(&mut server, &format!("{origin}/a"));
    let stale = call(&mut server, "state_act", &saved);
    assert_eq!(stale["isError"], true, "{stale}");
    assert_eq!(rebound["title"], "a");
    assert_eq!(title(&mut server), "a");
}

#[test]
fn browse_refs_never_rebind_to_a_replacement_button() {
    let origin = fixture_origin();
    let mut server = ToolServer::launch().expect("launch");
    server.enable_browse_compat();
    navigate(&mut server, &format!("{origin}/a"));
    let first = tool(&mut server, "browse_snapshot", json!({}));
    let saved = json!({ "ref": first["refs"][0] });
    navigate(&mut server, &format!("{origin}/b"));
    let stale = call(&mut server, "browse_click", &saved);
    assert_eq!(stale["isError"], true, "{stale}");
    let second = tool(&mut server, "browse_snapshot", json!({}));
    let stale = call(&mut server, "browse_click", &saved);
    let current = tool(&mut server, "browse_snapshot", json!({}));
    assert_eq!(current["title"], "b", "{stale}");
    assert_eq!(stale["isError"], true, "{stale}");
    let expired = call(
        &mut server,
        "browse_click",
        &json!({"ref": second["refs"][0]}),
    );
    assert_eq!(expired["isError"], true, "{expired}");
    tool(
        &mut server,
        "browse_click",
        json!({"ref": current["refs"][0]}),
    );
    assert_eq!(title(&mut server), "clicked-b");
}

#[test]
fn compatibility_rejects_lossy_writes_before_input() {
    let mut server = ToolServer::launch().expect("launch");
    server.enable_browse_compat();
    navigate(
        &mut server,
        r#"data:text/html,<title>unchanged</title>
        <input aria-label=Text oninput="document.title='filled'">
        <button onclick="document.title='clicked'">Button</button>
        <select aria-label=Many multiple onchange="document.title='multiple'"><option>A</option><option>B</option><option>C</option></select>
        <select aria-label=Single onchange="document.title=this.value"><option value=A>A</option><option value=B>B</option></select>"#,
    );
    let snapshot = tool(&mut server, "browse_snapshot", json!({}));
    let reference = |name: &str| {
        snapshot["snapshot"]
            .as_str()
            .unwrap()
            .lines()
            .find(|line| line.contains(name) && line.contains("[ref="))
            .unwrap_or_else(|| panic!("{snapshot}"))
            .split_once("[ref=")
            .unwrap()
            .1
            .trim_end_matches(']')
    };
    let text = reference("Text");
    let button = reference("Button");
    let many = reference("Many");
    let single = reference("Single");
    for fields in [
        json!([]),
        json!([{"ref":button,"checked":true}]),
        json!([{"ref":text,"value":"x","checked":false}]),
        json!([{"ref":text,"value":"x"},{"ref":button,"checked":true}]),
        json!([{"ref":text,"value":"x"},{"ref":button,"value":"y"}]),
    ] {
        let error = call(&mut server, "browse_fill", &json!({"fields":fields}));
        assert_eq!(error["isError"], true, "{error}");
    }
    for args in [
        json!({"ref":many,"values":["B","C"]}),
        json!({"ref":many,"value":"B"}),
        json!({"ref":single,"values":[]}),
        json!({"ref":single,"values":["B"],"value":"A"}),
        json!({"ref":single,"values":["B","C"]}),
    ] {
        let error = call(&mut server, "browse_select", &args);
        assert_eq!(error["isError"], true, "{error}");
    }
    let before = tool(
        &mut server,
        "browse_eval",
        json!({"expression":"[document.title,document.querySelector('input').value,...Array.from(document.querySelectorAll('select'),s=>s.value)]"}),
    );
    assert_eq!(
        before["value"],
        json!(["unchanged", "", "", "A"]).to_string()
    );
    let fresh = tool(&mut server, "browse_snapshot", json!({}));
    let args = json!({"ref":fresh["refs"].as_array().unwrap().last().unwrap(),"values":["B"]});
    let selected = tool(&mut server, "browse_select", args.clone());
    assert_eq!(selected["dispatch"], "acknowledged", "{selected}");
    assert_eq!(selected["effect"], "satisfied", "{selected}");
    assert_eq!(call(&mut server, "browse_select", &args)["isError"], true);
    assert_eq!(title(&mut server), "B");
}

#[test]
fn browse_compat_tools_drive_the_same_engine() {
    let origin = fixture_origin();
    let mut server = ToolServer::launch().expect("launch");
    server.enable_browse_compat();
    let nav = tool(
        &mut server,
        "browse_navigate",
        json!({ "url": format!("{origin}/form"), "waitUntil": "settle" }),
    );
    assert_eq!(nav["wait_status"], "scope_stable", "{nav}");
    let tab = nav["tab"].as_u64().expect("tab");

    let snapshot = tool(&mut server, "browse_snapshot", json!({ "tab": tab }));
    let text = snapshot["snapshot"].as_str().expect("snapshot");
    assert!(text.contains("textbox"), "{snapshot}");
    let line = text
        .lines()
        .find(|line| line.contains("Amount"))
        .expect("Amount line");
    let reference = line
        .split("[ref=")
        .nth(1)
        .expect("ref")
        .trim_end_matches(']');

    let filled = tool(
        &mut server,
        "browse_fill",
        json!({ "tab": tab, "fields": [{ "ref": reference, "value": "42" }] }),
    );
    assert_eq!(filled["ok"], true, "{filled}");

    let evaluated = tool(
        &mut server,
        "browse_eval",
        json!({ "tab": tab, "expression": "() => document.title" }),
    );
    assert!(
        evaluated["value"]
            .as_str()
            .is_some_and(|value| value.contains("value:42")),
        "{evaluated}"
    );

    let tabs = tool(&mut server, "browse_tabs", json!({}));
    assert!(!tabs["tabs"].as_array().expect("tabs").is_empty(), "{tabs}");
}

fn shared_browser() -> (std::process::Child, std::path::PathBuf, String) {
    let chromium =
        std::env::var("BROWSER_STATE_CHROMIUM").unwrap_or_else(|_| "/usr/bin/chromium".to_owned());
    let dir = std::env::temp_dir().join(format!("browser-state-shared-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("profile dir");
    let child = std::process::Command::new(chromium)
        .args([
            "--headless=new",
            "--no-sandbox",
            "--disable-setuid-sandbox",
            "--remote-debugging-port=0",
            "--remote-debugging-address=127.0.0.1",
            "--no-first-run",
            "--no-default-browser-check",
            "--disable-gpu",
            "--disable-dev-shm-usage",
            &format!("--user-data-dir={}", dir.display()),
            "about:blank",
        ])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .expect("launch shared Chromium");
    let port_file = dir.join("DevToolsActivePort");
    for _ in 0..200 {
        if port_file.exists() {
            break;
        }
        thread::sleep(Duration::from_millis(25));
    }
    let text = std::fs::read_to_string(&port_file).expect("DevToolsActivePort");
    let mut lines = text.lines();
    let port = lines.next().expect("port");
    let path = lines.next().expect("browser path");
    let path = if path.starts_with('/') {
        path.to_owned()
    } else {
        format!("/devtools/browser/{path}")
    };
    (child, dir, format!("ws://127.0.0.1:{port}{path}"))
}

#[test]
fn one_engine_owns_separate_tabs() {
    if !std::path::Path::new("/usr/bin/chromium").exists() {
        eprintln!("skipping shared-browser test: Chromium is not installed");
        return;
    }
    let (mut child, dir, ws) = shared_browser();
    let origin = fixture_origin();
    let mut first = BrowserSession::new(
        Box::new(adapter_cdp::CdpAdapter::connect(&ws).expect("first client")),
        ConnectionEpoch::new(1),
    );
    let mut second = BrowserSession::new(
        Box::new(adapter_cdp::CdpAdapter::connect(&ws).expect("second client")),
        ConnectionEpoch::new(1),
    );
    first
        .navigate_state(&format!("{origin}/form"))
        .expect("first navigate");
    second
        .navigate_state(&format!("{origin}/late"))
        .expect("second navigate");
    let first_tab = first
        .tabs()
        .expect("first tabs")
        .current
        .expect("first tab");
    let second_tab = second
        .tabs()
        .expect("second tabs")
        .current
        .expect("second tab");
    let first_url = first
        .tabs()
        .expect("first tabs")
        .tabs
        .into_iter()
        .find(|tab| tab.tab == first_tab)
        .expect("first tab listed")
        .url;
    let second_url = second
        .tabs()
        .expect("second tabs")
        .tabs
        .into_iter()
        .find(|tab| tab.tab == second_tab)
        .expect("second tab listed")
        .url;
    assert!(first_url.ends_with("/form"), "{first_url}");
    assert!(second_url.ends_with("/late"), "{second_url}");
    assert_ne!(first_url, second_url);
    let first_key = first
        .tabs()
        .expect("first tabs")
        .tabs
        .into_iter()
        .find(|tab| tab.url == first_url)
        .and_then(|tab| tab.key)
        .expect("backend key");
    let seen_key = second
        .tabs()
        .expect("second tabs")
        .tabs
        .into_iter()
        .find(|tab| tab.url == first_url)
        .and_then(|tab| tab.key)
        .expect("the other client sees the same backend key");
    assert_eq!(first_key, seen_key);
    child.kill().ok();
    std::fs::remove_dir_all(dir).ok();
}
