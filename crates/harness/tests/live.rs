//! Opt-in live coverage for the CDP-backed bridge.
//!
//! Run with `cargo test -p state-harness --test live -- --ignored` on a machine
//! with Chromium. The fixture is a local `data:` URL, so the test never reaches
//! the network.

use state_harness::{ActRequest, BrowserSession};

const CHROMIUM: &str = "/usr/bin/chromium";
const FIXTURE: &str = r#"<!doctype html><html><head><title>bridge</title></head><body>
<form aria-label="Search">
  <input aria-label="Destination" name="dest">
  <button aria-label="Search">Search</button>
</form>
</body></html>"#;

const MUTATING: &str = r"<!doctype html><html><head><title>mutating</title></head><body>
<button>Search</button>
<script>setInterval(() => { const node = document.createElement('span'); node.textContent = String(Date.now()); document.body.appendChild(node); }, 50);</script>
</body></html>";

const VIEWPORT: &str = r"<!doctype html><html><head><title>viewport</title></head><body>
<button>probe</button>
<script>document.querySelector('button').setAttribute('aria-label', `viewport-${innerWidth}x${innerHeight}`);</script>
</body></html>";

#[test]
#[ignore = "launches headless Chromium"]
fn live_session_navigates_clicks_and_recaptures() {
    if !std::path::Path::new(CHROMIUM).exists() {
        eprintln!("skipping live_session_navigates_clicks_and_recaptures: {CHROMIUM} is missing");
        return;
    }
    let mut session = BrowserSession::launch().expect("launch Chromium");
    let snapshot = session.navigate(&data_url(FIXTURE)).expect("navigate");
    assert_eq!(snapshot.title, "bridge");
    assert!(!snapshot.actions.is_empty(), "no actions: {snapshot:?}");

    let action = snapshot
        .actions
        .iter()
        .find(|action| action.name == "Search" && action.kind == "click")
        .expect("search action");
    let result = session
        .act(&ActRequest {
            state_id: snapshot.state_id,
            action_id: action.id,
            value: None,
            key: None,
            code: None,
        })
        .expect("act");
    assert_eq!(result.dispatch, "acknowledged", "{result:?}");
    assert!(result.capture_error.is_none(), "{result:?}");
    let next = result.next.expect("next state");
    assert_ne!(next.state_id, snapshot.state_id);
}

#[test]
#[ignore = "launches headless Chromium"]
fn live_best_effort_returns_a_state_under_mutation() {
    if !std::path::Path::new(CHROMIUM).exists() {
        eprintln!(
            "skipping live_best_effort_returns_a_state_under_mutation: {CHROMIUM} is missing"
        );
        return;
    }
    let mut session = BrowserSession::launch().expect("launch Chromium");
    let snapshot = session
        .navigate(&data_url(MUTATING))
        .expect("best-effort navigate");
    assert_eq!(snapshot.title, "mutating");
    assert!(
        snapshot
            .actions
            .iter()
            .any(|action| action.name == "Search")
    );
}

#[test]
#[ignore = "launches headless Chromium"]
fn live_viewport_is_pinned() {
    if !std::path::Path::new(CHROMIUM).exists() {
        eprintln!("skipping live_viewport_is_pinned: {CHROMIUM} is missing");
        return;
    }
    let mut session = BrowserSession::launch().expect("launch Chromium");
    let snapshot = session
        .navigate(&data_url(VIEWPORT))
        .expect("navigate to viewport probe");
    assert!(
        snapshot
            .actions
            .iter()
            .any(|action| action.name == "viewport-1440x900"),
        "unexpected viewport: {snapshot:?}"
    );
}

fn data_url(html: &str) -> String {
    let mut encoded = String::with_capacity(html.len() * 3);
    for byte in html.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                encoded.push(char::from(byte));
            }
            _ => {
                use std::fmt::Write as _;
                let _ = write!(encoded, "%{byte:02X}");
            }
        }
    }
    format!("data:text/html;charset=utf-8,{encoded}")
}
