//! Structural holdout for the live algorithms.
//!
//! The live sites are evaluation targets, not training data. These generated
//! pages deliberately use different markup, label mechanisms, nesting, and
//! hidden/offscreen controls. The same capture, projection, and action grounding
//! path used live must pass here before a live result counts.

use std::path::Path;
use std::thread;
use std::time::{Duration, Instant};

use adapter_api::{BrowserAdapter, CaptureRequest, TargetKind, WaitPredicate};
use adapter_cdp::CdpAdapter;
use state_core::builder::{CaptureEnvelope, StateBuilder};
use state_core::ids::{ConnectionEpoch, TargetId};
use state_core::projection::TopologyBackend;
use state_core::projection::{
    ProjectedAction, Projection, ProjectionActionKind, SemanticProjector,
};

const CHROMIUM: &str = "/usr/bin/chromium";
const TARGET_DEADLINE: Duration = Duration::from_secs(10);
const POLL_INTERVAL: Duration = Duration::from_millis(25);

struct Variant {
    name: &'static str,
    html: &'static str,
}

const VARIANTS: &[Variant] = &[
    Variant {
        name: "table",
        html: r#"<!doctype html><html><head><title>holdout-table</title></head><body>
            <main><form>
            <table>
              <tr><td><label for="dest">Destination</label></td><td><input id="dest" name="dest"></td></tr>
              <tr><td><label for="checkin">Check-in</label></td><td><input id="checkin" name="checkin"></td></tr>
            </table>
            <button>Search</button>
            <button style="display:none">Hidden action</button>
            <button style="position:absolute;left:-9999px">Offscreen action</button>
            </form></main>
          </body></html>"#,
    },
    Variant {
        name: "div",
        html: r#"<!doctype html><html><head><title>holdout-div</title></head><body>
            <main><form>
            <div class="field"><span id="dest-label">Destination</span><input aria-labelledby="dest-label"></div>
            <div class="field"><input aria-label="Check-in"></div>
            <button aria-label="Search"></button>
            <button hidden>Hidden action</button>
            <button style="position:absolute;top:-9999px">Offscreen action</button>
            </form></main>
          </body></html>"#,
    },
    Variant {
        name: "nested",
        html: r#"<!doctype html><html><head><title>holdout-nested</title></head><body>
            <main><form>
            <label>Destination <input name="dest"></label>
            <label>Check-in <input name="checkin"></label>
            <button><span>Search</span></button>
            <div style="display:none"><button>Hidden action</button></div>
            <button style="position:absolute;left:-9999px">Offscreen action</button>
            </form></main>
          </body></html>"#,
    },
];

#[test]
fn structural_holdout_keeps_the_same_semantics() {
    if !Path::new(CHROMIUM).exists() {
        eprintln!("skipping structural_holdout_keeps_the_same_semantics: {CHROMIUM} is missing");
        return;
    }
    let mut adapter = CdpAdapter::launch().expect("launch Chromium");
    let target = wait_for_page(&mut adapter);
    for variant in VARIANTS {
        check_variant(&mut adapter, target, variant);
    }
}

fn check_variant(adapter: &mut CdpAdapter, target: TargetId, variant: &Variant) {
    let url = data_url(variant.html);
    adapter.navigate(target, &url).expect("navigate");
    let outcome = adapter
        .wait(&WaitPredicate::NavigationComplete { target })
        .expect("wait for navigation");
    assert!(
        outcome.satisfied,
        "{} navigation: {outcome:?}",
        variant.name
    );
    let capture = adapter
        .capture(&CaptureRequest::initial())
        .expect("capture");
    let built = StateBuilder::new(ConnectionEpoch::new(1))
        .accept(&CaptureEnvelope {
            generation: 1,
            capture,
        })
        .expect("build state");
    assert!(
        !built.requires_retry(),
        "{} produced a dirty capture",
        variant.name
    );
    let state = built.state;
    let flat = SemanticProjector::flat(&state);
    let bp = SemanticProjector::project(&state, TopologyBackend::Bp);
    assert_eq!(flat, bp, "{} Flat and BP differ", variant.name);

    let actions = action_names(&flat);
    eprintln!(
        "{} nodes: {:?}",
        variant.name,
        state
            .documents()
            .iter()
            .flat_map(|d| d.nodes().iter().map(|n| (
                n.node_name.as_str(),
                n.node_value.as_deref(),
                n.layout.is_some()
            )))
            .collect::<Vec<_>>()
    );
    eprintln!("{} actions: {:?}", variant.name, actions);
    for expected in ["Destination", "Check-in", "Search", "Offscreen action"] {
        assert!(
            actions.contains(&expected),
            "{} lost action {expected:?}; saw {actions:?}",
            variant.name
        );
    }
    assert!(
        !actions.contains(&"Hidden action"),
        "{} exposed a hidden action; saw {actions:?}",
        variant.name
    );
    let destination = flat
        .actions
        .iter()
        .find(|action| action.name == "Destination" && action.kind == ProjectionActionKind::Fill)
        .expect("destination action");
    assert_eq!(destination.kind, ProjectionActionKind::Fill);
    assert_eq!(destination.role, "textbox");

    for document in state.documents() {
        for node in document.nodes() {
            assert!(
                flat.is_reachable(node.node_ref),
                "{} lost node {}",
                variant.name,
                node.node_ref.backend_node_id()
            );
        }
    }
}

fn action_names(projection: &Projection) -> Vec<&str> {
    projection
        .actions
        .iter()
        .map(|action: &ProjectedAction| action.name.as_str())
        .collect()
}

fn wait_for_page(adapter: &mut CdpAdapter) -> TargetId {
    let deadline = Instant::now() + TARGET_DEADLINE;
    loop {
        if let Ok(targets) = adapter.targets() {
            if let Some(target) = targets
                .iter()
                .find(|target| target.kind == TargetKind::Page)
            {
                return target.target;
            }
        }
        assert!(
            Instant::now() < deadline,
            "no page target within {TARGET_DEADLINE:?}"
        );
        thread::sleep(POLL_INTERVAL);
    }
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
