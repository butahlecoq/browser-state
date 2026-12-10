//! Opt-in live coverage for the CDP-backed bridge.
//!
//! Run with `cargo test -p state-harness --test live -- --ignored` on a machine
//! with Chromium. The fixture is a local `data:` URL, so the test never reaches
//! the network.

use state_harness::session::{ActionView, EntitySummary, SnapshotView};
use state_harness::{ActRequest, ActionOperation, BrowserSession};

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
            operation: ActionOperation::Default,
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
    let next = session
        .full_view(&next, state_harness::surface::DEFAULT_CAP)
        .expect("render next state");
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

#[test]
#[ignore = "launches headless Chromium against a live site; set BROWSER_STATE_LIVE_ROOT"]
fn live_homepage_flow_reaches_a_date_control() {
    if !std::path::Path::new(CHROMIUM).exists() {
        eprintln!("skipping live_homepage_flow_reaches_a_date_control: {CHROMIUM} is missing");
        return;
    }
    let Ok(root) = std::env::var("BROWSER_STATE_LIVE_ROOT") else {
        eprintln!(
            "skipping live_homepage_flow_reaches_a_date_control: set BROWSER_STATE_LIVE_ROOT"
        );
        return;
    };
    let mut session = BrowserSession::launch().expect("launch Chromium");
    let mut snapshot = session.navigate(&root).expect("navigate to the site root");
    snapshot = settle(&mut session, snapshot);
    if snapshot.entities.len() < 20 {
        eprintln!("skipping live_homepage_flow_reaches_a_date_control: page did not render");
        return;
    }

    for _ in 0..8 {
        let Some(dialog) = snapshot
            .regions
            .iter()
            .find(|region| region.kind == "dialog")
            .map(|region| region.id)
        else {
            break;
        };
        let Some(target) = dismiss_action(&snapshot, dialog) else {
            break;
        };
        snapshot = act(&mut session, &snapshot, target);
    }

    if let Some(fill) = snapshot.actions.iter().find(|action| {
        action.kind == "fill"
            && ["destination", "where", "search"]
                .iter()
                .any(|word| action.name.to_ascii_lowercase().contains(word))
    }) {
        snapshot = act(&mut session, &snapshot, fill.id);
    }

    let Some(date) = snapshot
        .actions
        .iter()
        .find(|action| action.kind == "click" && action.name.to_ascii_lowercase().contains("date"))
    else {
        eprintln!("skipping live_homepage_flow_reaches_a_date_control: no date control");
        return;
    };
    let next = act(&mut session, &snapshot, date.id);
    assert!(
        next.actions.iter().any(|action| {
            action
                .name
                .chars()
                .any(|character| character.is_ascii_digit())
                || action.name.to_ascii_lowercase().contains("date")
        }),
        "opening the date control exposed no selectable day: {:?}",
        next.actions
            .iter()
            .map(|action| &action.name)
            .collect::<Vec<_>>()
    );
}

fn settle(session: &mut BrowserSession, mut snapshot: SnapshotView) -> SnapshotView {
    for _ in 0..8 {
        if snapshot.entities.len() >= 20
            && snapshot
                .regions
                .iter()
                .any(|region| region.kind == "dialog")
        {
            break;
        }
        std::thread::sleep(std::time::Duration::from_secs(1));
        snapshot = session.snapshot().expect("re-capture");
    }
    snapshot
}

fn dismiss_action(snapshot: &SnapshotView, dialog: u32) -> Option<u32> {
    let entities = snapshot
        .regions
        .iter()
        .find(|region| region.id == dialog)
        .map(|region| &region.entities)?;
    entities.iter().find_map(|id| {
        let entity: &EntitySummary = snapshot.entities.iter().find(|entity| entity.id == *id)?;
        let label = entity
            .label
            .as_deref()
            .unwrap_or_default()
            .to_ascii_lowercase();
        if !["close", "accept", "dismiss", "reject", "agree", "decline"]
            .iter()
            .any(|word| label.contains(word))
        {
            return None;
        }
        let first = *entity.actions.first()?;
        let action: &ActionView = snapshot.actions.iter().find(|action| action.id == first)?;
        Some(action.id)
    })
}

fn act(session: &mut BrowserSession, snapshot: &SnapshotView, action: u32) -> SnapshotView {
    match session.act(&ActRequest {
        operation: ActionOperation::Default,
        state_id: snapshot.state_id,
        action_id: action,
        value: Some("Tokyo".to_owned()),
        key: None,
        code: None,
    }) {
        Ok(result) => match result.next {
            Some(observed) => session
                .full_view(&observed, state_harness::surface::DEFAULT_CAP)
                .expect("render next state"),
            None => session.snapshot().expect("re-capture"),
        },
        Err(_) => session
            .snapshot()
            .expect("re-capture after a rejected action"),
    }
}
