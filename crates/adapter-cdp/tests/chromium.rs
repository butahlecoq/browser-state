//! Integration test for the direct CDP transport.
//!
//! The test skips cleanly when Chromium is not installed, so CI does not need a
//! browser.

use std::path::Path;
use std::thread;
use std::time::{Duration, Instant};

use adapter_cdp::cdp::{CdpClient, ChromiumProcess, PageTarget};
use serde_json::{Value, json};

const CHROMIUM: &str = "/usr/bin/chromium";
const FIXTURE_URL: &str = "data:text/html,<title>fixture</title><button>OK</button>";
const TARGET_DEADLINE: Duration = Duration::from_secs(5);
const POLL_INTERVAL: Duration = Duration::from_millis(25);

#[test]
fn chromium_page_round_trip() {
    if !Path::new(CHROMIUM).exists() {
        eprintln!("skipping chromium_page_round_trip: {CHROMIUM} is not installed");
        return;
    }

    let chromium = ChromiumProcess::launch().expect("launch Chromium");
    let mut browser =
        CdpClient::connect(chromium.browser_ws_url()).expect("connect to browser target");

    let created = browser
        .call("Target.createTarget", json!({ "url": FIXTURE_URL }))
        .expect("Target.createTarget");
    let target_id = created
        .get("targetId")
        .and_then(Value::as_str)
        .expect("Target.createTarget returned a targetId")
        .to_owned();

    let target = wait_for_target(&chromium, &target_id);
    let page_ws = target
        .web_socket_debugger_url
        .as_deref()
        .expect("page target has a webSocketDebuggerUrl");
    let mut page = CdpClient::connect(page_ws).expect("connect to page target");

    page.call("Page.enable", json!({}))
        .expect("Page.enable on the page target");

    let title = wait_for_title(&mut page, "fixture");
    assert_eq!(title, "fixture");

    let targets = browser
        .call("Target.getTargets", json!({}))
        .expect("Target.getTargets on the browser target");
    let entries = targets
        .get("targetInfos")
        .and_then(Value::as_array)
        .expect("Target.getTargets returned targetInfos");
    assert!(
        entries.iter().any(|entry| {
            entry.get("targetId").and_then(Value::as_str) == Some(target_id.as_str())
        }),
        "created target {target_id} missing from Target.getTargets"
    );

    let attached = browser
        .call(
            "Target.attachToTarget",
            json!({ "targetId": target_id, "flatten": true }),
        )
        .expect("Target.attachToTarget");
    let session_id = attached
        .get("sessionId")
        .and_then(Value::as_str)
        .expect("Target.attachToTarget returned a sessionId");
    let evaluated = browser
        .call_session(
            session_id,
            "Runtime.evaluate",
            json!({ "expression": "1 + 1", "returnByValue": true }),
        )
        .expect("Runtime.evaluate in attached session");
    assert_eq!(
        evaluated
            .get("result")
            .and_then(|result| result.get("value"))
            .and_then(Value::as_i64),
        Some(2)
    );
}

fn wait_for_target(chromium: &ChromiumProcess, target_id: &str) -> PageTarget {
    let deadline = Instant::now() + TARGET_DEADLINE;
    loop {
        let last_problem = match chromium.page_targets() {
            Ok(targets) => match targets.into_iter().find(|target| target.id == target_id) {
                Some(target) => return target,
                None => format!("target {target_id} is not listed yet"),
            },
            Err(error) => error.to_string(),
        };
        assert!(
            Instant::now() < deadline,
            "page target {target_id} did not appear: {last_problem}"
        );
        thread::sleep(POLL_INTERVAL);
    }
}

fn wait_for_title(page: &mut CdpClient, expected: &str) -> String {
    let deadline = Instant::now() + TARGET_DEADLINE;
    loop {
        let evaluated = page
            .call(
                "Runtime.evaluate",
                json!({ "expression": "document.title", "returnByValue": true }),
            )
            .expect("Runtime.evaluate document.title");
        let title = evaluated
            .get("result")
            .and_then(|result| result.get("value"))
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned();
        if title == expected {
            return title;
        }
        assert!(
            Instant::now() < deadline,
            "document.title never became {expected:?}; last value was {title:?}"
        );
        thread::sleep(POLL_INTERVAL);
    }
}
