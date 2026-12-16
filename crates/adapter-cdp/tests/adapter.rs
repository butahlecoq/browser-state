//! Integration coverage for the direct-CDP adapter.
//!
//! The test skips cleanly when Chromium is not installed. It uses only local
//! `data:` and loopback fixtures.

use std::collections::HashSet;
use std::path::Path;
use std::thread;
use std::time::{Duration, Instant};

use adapter_api::{
    AdapterEventKind, BrowserAdapter, Capability, CaptureRequest, DispatchRequest, Input,
    LiveClickPoint, MouseButton, Support, TargetKind, WaitPredicate,
};
use adapter_cdp::CdpAdapter;
use state_core::builder::{CaptureEnvelope, StateBuilder};
use state_core::capture::{CaptureIssueKind, DocumentCapture, PageCapture};
use state_core::ids::{ConnectionEpoch, DocumentEpoch, NodeRef, TargetId};
use state_core::projection::{SemanticProjector, TopologyBackend};

const CHROMIUM: &str = "/usr/bin/chromium";
const FIXTURE: &str = r#"data:text/html,<title>fixture</title><style>dialog{position:static;margin:0}</style><button aria-label="Confirm" style="width:160px;height:40px">OK</button><form aria-label="Profile"><label for="name">Name</label><input id="name" name="name"></form><div id="host"></div><script>document.getElementById('host').attachShadow({mode:'open'}).innerHTML='<button>Shadow</button>'</script><iframe srcdoc="<title>child</title><button>Child</button>"></iframe><dialog open><p>Dialog</p><button>Close</button></dialog>"#;
const SECOND: &str = "data:text/html,<title>second</title><button>Next</button>";
const INPUT_FIXTURE: &str = r#"data:text/html,<title>input</title><button aria-label="Go" style="width:160px;height:40px" onclick="window.__clicked='yes';this.remove()">Go</button><input aria-label="Name" value="old" onkeydown="window.__input_key=event.key" style="width:200px;height:30px"><div style="height:3000px"></div><button aria-label="Deep" style="width:160px;height:40px">Deep</button><script>window.__key=null;window.__input_key=null;addEventListener('keydown',event=>window.__key=event.key)</script>"#;
const TARGET_DEADLINE: Duration = Duration::from_secs(10);
const POLL_INTERVAL: Duration = Duration::from_millis(25);

fn launch_adapter() -> CdpAdapter {
    let mut last = None;
    for attempt in 1..=3 {
        match CdpAdapter::launch() {
            Ok(adapter) => return adapter,
            Err(error) => {
                eprintln!("Chromium launch attempt {attempt} failed: {error:?}");
                last = Some(error);
                if attempt < 3 {
                    thread::sleep(Duration::from_secs(2));
                }
            }
        }
    }
    panic!("launch Chromium through the adapter after 3 attempts: {last:?}");
}

#[test]
fn idle_wait_consumes_completion_without_an_intervening_command() {
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;
    use std::sync::mpsc;

    if !Path::new(CHROMIUM).exists() {
        return;
    }
    let mut adapter = launch_adapter();
    let target = wait_for_page(&mut adapter);
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/", listener.local_addr().unwrap());
    let (started, request) = mpsc::channel();
    listener.set_nonblocking(true).unwrap();
    let (stop, stopped) = mpsc::channel();
    let server = thread::spawn(move || {
        while let Err(mpsc::TryRecvError::Empty) = stopped.try_recv() {
            let Ok((socket, _)) = listener.accept() else {
                thread::sleep(Duration::from_millis(5));
                continue;
            };
            let started = started.clone();
            thread::spawn(move || {
                socket.set_nonblocking(false).unwrap();
                socket.set_read_timeout(Some(TARGET_DEADLINE)).unwrap();
                let mut socket = BufReader::new(socket);
                let mut line = String::new();
                if !matches!(socket.read_line(&mut line), Ok(n) if n > 0) {
                    return;
                }
                if line.starts_with("GET /redirect ") {
                    socket.get_mut().write_all(b"HTTP/1.1 302 Found\r\nLocation: /held\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").unwrap();
                    return;
                }
                if line.starts_with("GET /held ") {
                    started.send(socket.into_inner()).unwrap();
                    return;
                }
                let body = "<title>idle</title><link rel=icon href=data:,><script>fetch('/redirect')</script>";
                write!(socket.get_mut(), "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",body.len()).unwrap();
            });
        }
    });
    navigate_and_capture(&mut adapter, target, &url, "idle");
    let mut held = request.recv_timeout(TARGET_DEADLINE).unwrap();
    stop.send(()).unwrap();
    server.join().unwrap();
    let idle = |timeout_ms| WaitPredicate::NetworkIdle {
        target,
        quiet_ms: 20,
        timeout_ms,
    };
    let busy = adapter.wait(&idle(100)).unwrap();
    assert!(busy.timed_out, "{busy:?}");
    held.write_all(b"HTTP/1.1 204 No Content\r\nConnection: close\r\n\r\n")
        .unwrap();
    drop(held);
    let done = adapter.wait(&idle(1000)).unwrap();
    assert!(done.satisfied, "{done:?}");
}

#[test]
fn navigation_events_already_drained_precede_the_capture_interval() {
    if !Path::new(CHROMIUM).exists() {
        return;
    }
    let mut adapter = launch_adapter();
    let target = wait_for_page(&mut adapter);
    adapter.navigate(target, FIXTURE).unwrap();
    let ready = adapter
        .wait(&WaitPredicate::NavigationComplete { target })
        .unwrap();
    assert!(ready.satisfied);
    let events = adapter.drain_events();
    let capture = adapter.capture(&CaptureRequest::initial()).unwrap();
    let latest = events
        .iter()
        .map(|event| event.at)
        .max()
        .expect("navigation events");
    assert!(latest < capture.captured_from);
    assert!(capture.captured_from <= capture.captured_to);
}

#[test]
fn cdp_adapter_capture_validate_and_navigate() {
    if !Path::new(CHROMIUM).exists() {
        eprintln!(
            "skipping cdp_adapter_capture_validate_and_navigate: {CHROMIUM} is not installed"
        );
        return;
    }

    let mut adapter = launch_adapter();
    let target = wait_for_page(&mut adapter);
    let capture = navigate_and_capture(&mut adapter, target, FIXTURE, "fixture");

    let (node_ref, point) = assert_initial_capture(&mut adapter, target, &capture);
    assert_computed_styles(&mut adapter);
    assert_node_refs_stable(&mut adapter, &capture);
    assert_validation(&mut adapter, node_ref, point);
    assert_same_document_navigation(&mut adapter, target, &capture);
    assert_navigation_replaces_document(&mut adapter, target, &capture, node_ref);
}

#[test]
fn snapshot_keeps_transformed_bounds_and_distinguishes_unrendered_nodes() {
    if !Path::new(CHROMIUM).exists() {
        return;
    }
    let mut adapter = launch_adapter();
    let target = wait_for_page(&mut adapter);
    let fixture = r#"data:text/html,<!doctype html><title>bounds</title>
<div id="box" style="position:absolute;left:40px;top:50px;width:80px;height:20px;transform:translate(5px,7px);overflow:auto"><div style="width:300px;height:200px"></div></div>
<div id="hidden" style="display:none;width:80px;height:20px"></div>"#;
    let capture = navigate_and_capture(&mut adapter, target, fixture, "bounds");
    let doc = main_document(&capture, "bounds");
    let layout = |id: &str| {
        doc.nodes
            .iter()
            .find(|node| node.attributes.get("id").is_some_and(|v| v == id))
            .expect("fixture node")
            .layout
    };
    let rect = layout("box").expect("rendered bounds");
    assert_eq!(
        (rect.x, rect.y, rect.width, rect.height),
        (45., 57., 80., 20.)
    );
    assert_eq!(layout("hidden"), None);
}

#[test]
fn capture_rejects_a_missing_requested_target_instead_of_falling_back() {
    if !Path::new(CHROMIUM).exists() {
        eprintln!(
            "skipping capture_rejects_a_missing_requested_target_instead_of_falling_back: {CHROMIUM} is not installed"
        );
        return;
    }

    let mut adapter = launch_adapter();
    let _target = wait_for_page(&mut adapter);
    let capture = adapter
        .capture(&CaptureRequest {
            targets: Some(vec![TargetId::new(999)]),
            ..CaptureRequest::initial()
        })
        .expect("capture missing target");
    assert_eq!(capture.documents, Vec::<DocumentCapture>::new());
    assert!(
        capture
            .issues
            .iter()
            .any(|issue| issue.reason.contains("were not reported")),
        "missing target was not explicit: {:?}",
        capture.issues
    );
}

#[test]
fn cdp_observes_nonsemantic_handlers_without_cursor_heuristics() {
    if !Path::new(CHROMIUM).exists() {
        eprintln!("skipping handler test: {CHROMIUM} is not installed");
        return;
    }
    let mut adapter = launch_adapter();
    let target = wait_for_page(&mut adapter);
    // Two unrelated behaviors: a disclosure and a color choice. No native
    // control, role, tabindex, inline handler, class, or cursor hint.
    let fixture = r#"data:text/html,<title>handlers</title>
<div id="disclosure" aria-label="Expand details">Details</div>
<span id="swatch" title="Choose blue">Blue</span>
<div id="decoration" style="cursor:pointer">Decoration</div>
<script>
window.expanded=false;window.color='';
document.getElementById('disclosure').addEventListener('click',()=>window.expanded=true);
document.getElementById('swatch').addEventListener('click',()=>window.color='blue');
</script>"#;
    let capture = navigate_and_capture(&mut adapter, target, fixture, "handlers");
    let document = main_document(&capture, "handlers");
    for (id, expected) in [
        ("disclosure", true),
        ("swatch", true),
        ("decoration", false),
    ] {
        let node = document
            .nodes
            .iter()
            .find(|node| node.attributes.get("id").is_some_and(|value| value == id))
            .expect("fixture node");
        assert_eq!(node.click_listener, Some(expected), "{id}");
    }
    let state = StateBuilder::new(capture.connection_epoch)
        .accept(&CaptureEnvelope {
            generation: 1,
            capture,
        })
        .expect("canonical state")
        .state;
    let projection = SemanticProjector::flat(&state);
    assert_eq!(
        projection,
        SemanticProjector::project(&state, TopologyBackend::Bp)
    );
    assert_eq!(projection.actions.len(), 2);
    for action in &projection.actions {
        adapter.scroll_into_view(action.node_ref).expect("scroll");
        let LiveClickPoint::Ready { x, y } = adapter
            .live_click_point(action.node_ref)
            .expect("live geometry")
        else {
            panic!("no live point");
        };
        let point = (x, y);
        let validation = adapter
            .validate(action.node_ref, Some(point))
            .expect("validate");
        assert_eq!(validation.hit, Some(action.node_ref));
        adapter
            .dispatch(&DispatchRequest {
                node_ref: action.node_ref,
                input: Input::Click {
                    x: point.0,
                    y: point.1,
                    button: MouseButton::Left,
                    count: 1,
                },
                request_id: format!("handler-{}", action.id),
            })
            .expect("dispatch");
    }
    assert_wait(
        &mut adapter,
        target,
        "window.expanded && window.color === 'blue'",
        None,
        "both widget effects",
    );
}

#[test]
fn cdp_adapter_dispatches_input() {
    if !Path::new(CHROMIUM).exists() {
        eprintln!("skipping cdp_adapter_dispatches_input: {CHROMIUM} is not installed");
        return;
    }

    let mut adapter = launch_adapter();
    let target = wait_for_page(&mut adapter);
    let (button_ref, input_ref, point) = input_fixture(&mut adapter, target);

    assert_click(&mut adapter, target, button_ref, point);
    assert_click_removed(&mut adapter, button_ref);
    assert_text(&mut adapter, target, input_ref);
    assert_fill(&mut adapter, target, input_ref);
    assert_key(&mut adapter, target, input_ref);
    assert_scroll(&mut adapter, target, input_ref);
}

#[test]
fn cdp_adapter_maps_nested_click_to_the_child_hit() {
    if !Path::new(CHROMIUM).exists() {
        eprintln!("skipping nested click test: {CHROMIUM} is not installed");
        return;
    }
    let mut adapter = launch_adapter();
    let target = wait_for_page(&mut adapter);
    let capture = navigate_and_capture(&mut adapter, target, FIXTURE, "fixture");
    let document = capture
        .documents
        .iter()
        .find(|document| document.title == "child")
        .expect("child document");
    let button = document
        .nodes
        .iter()
        .find(|node| node.node_name.eq_ignore_ascii_case("button"))
        .expect("child button");
    let node_ref = NodeRef::new(
        document.target,
        document.frame,
        document.document_epoch,
        button.backend_node_id,
    );
    let sample = adapter.live_click_point(node_ref).expect("sample");
    let LiveClickPoint::Ready { x, y } = sample else {
        panic!("{sample:?}")
    };
    assert_eq!(
        adapter.validate(node_ref, Some((x, y))).unwrap().hit,
        Some(node_ref)
    );
}

#[test]
fn cdp_adapter_reaches_an_offscreen_target() {
    if !Path::new(CHROMIUM).exists() {
        eprintln!("skipping cdp_adapter_reaches_an_offscreen_target: {CHROMIUM} is not installed");
        return;
    }

    let mut adapter = launch_adapter();
    let target = wait_for_page(&mut adapter);
    let capture = navigate_and_capture(&mut adapter, target, INPUT_FIXTURE, "input");
    let document = main_document(&capture, "input");
    let deep = document
        .nodes
        .iter()
        .find(|node| node.attributes.get("aria-label").map(String::as_str) == Some("Deep"))
        .expect("deep button");
    let node_ref = NodeRef::new(
        document.target,
        document.frame,
        document.document_epoch,
        deep.backend_node_id,
    );

    assert!(matches!(
        adapter
            .live_click_point(node_ref)
            .expect("offscreen sample"),
        LiveClickPoint::NotReady { .. }
    ));
    adapter.scroll_into_view(node_ref).expect("scroll target");
    let LiveClickPoint::Ready { x, y } = adapter
        .live_click_point(node_ref)
        .expect("live click point")
    else {
        panic!("offscreen target has no live point after scrolling");
    };
    let point = (x, y);
    let validation = adapter
        .validate(node_ref, Some(point))
        .expect("validate live point");
    assert_eq!(
        validation.hit.map(NodeRef::backend_node_id),
        Some(node_ref.backend_node_id()),
        "the live point hits the target after scrolling"
    );
    assert_wait(
        &mut adapter,
        target,
        "window.scrollY > 0",
        None,
        "scroll into view",
    );
}

fn input_fixture(adapter: &mut CdpAdapter, target: TargetId) -> (NodeRef, NodeRef, (f64, f64)) {
    let capture = navigate_and_capture(adapter, target, INPUT_FIXTURE, "input");
    let document = main_document(&capture, "input");
    let button = document
        .nodes
        .iter()
        .find(|node| node.node_name == "BUTTON")
        .expect("button");
    let rect = button.layout.expect("button layout");
    let input = document
        .nodes
        .iter()
        .find(|node| node.node_name == "INPUT")
        .expect("input");
    (
        NodeRef::new(
            document.target,
            document.frame,
            document.document_epoch,
            button.backend_node_id,
        ),
        NodeRef::new(
            document.target,
            document.frame,
            document.document_epoch,
            input.backend_node_id,
        ),
        (rect.x + rect.width / 2.0, rect.y + rect.height / 2.0),
    )
}

fn assert_click(adapter: &mut CdpAdapter, target: TargetId, node_ref: NodeRef, (x, y): (f64, f64)) {
    adapter
        .dispatch(&DispatchRequest {
            node_ref,
            input: Input::Click {
                x,
                y,
                button: MouseButton::Left,
                count: 1,
            },
            request_id: "test-click".to_owned(),
        })
        .expect("click dispatch");
    assert_wait(
        adapter,
        target,
        "window.__clicked",
        Some("yes"),
        "click effect",
    );
}

fn assert_click_removed(adapter: &mut CdpAdapter, node_ref: NodeRef) {
    let vanished = adapter
        .validate(node_ref, None)
        .expect("validating a removed node is not an error");
    assert!(
        !vanished.exists,
        "removed button no longer exists: {vanished:?}"
    );
}

fn assert_text(adapter: &mut CdpAdapter, target: TargetId, node_ref: NodeRef) {
    adapter
        .dispatch(&DispatchRequest {
            node_ref,
            input: Input::Text("hello".to_owned()),
            request_id: "test-text".to_owned(),
        })
        .expect("text dispatch");
    assert_wait(
        adapter,
        target,
        "document.querySelector('input').value",
        Some("helloold"),
        "text effect",
    );
}

fn assert_fill(adapter: &mut CdpAdapter, target: TargetId, node_ref: NodeRef) {
    adapter
        .dispatch(&DispatchRequest {
            node_ref,
            input: Input::Fill("new".to_owned()),
            request_id: "test-fill".to_owned(),
        })
        .expect("fill dispatch");
    assert_wait(
        adapter,
        target,
        "document.querySelector('input').value",
        Some("new"),
        "fill replaces the value",
    );
}

fn assert_key(adapter: &mut CdpAdapter, target: TargetId, node_ref: NodeRef) {
    adapter
        .dispatch(&DispatchRequest {
            node_ref,
            input: Input::Key {
                key: "Enter".to_owned(),
                code: "Enter".to_owned(),
                modifiers: 0,
            },
            request_id: "test-key".to_owned(),
        })
        .expect("key dispatch");
    assert_wait(adapter, target, "window.__key", Some("Enter"), "key effect");
    assert_wait(
        adapter,
        target,
        "window.__input_key",
        Some("Enter"),
        "key is bound to the descriptor node",
    );
}

fn assert_scroll(adapter: &mut CdpAdapter, target: TargetId, node_ref: NodeRef) {
    adapter
        .dispatch(&DispatchRequest {
            node_ref,
            input: Input::Scroll {
                delta_x: 0.0,
                delta_y: 500.0,
            },
            request_id: "test-scroll".to_owned(),
        })
        .expect("scroll dispatch");
    assert_wait(adapter, target, "window.scrollY > 0", None, "scroll effect");
}

fn assert_wait(
    adapter: &mut CdpAdapter,
    target: TargetId,
    expression: &str,
    expected: Option<&str>,
    label: &str,
) {
    let outcome = adapter
        .wait(&WaitPredicate::Expression {
            target,
            expression: expression.to_owned(),
            expected: expected.map(ToOwned::to_owned),
        })
        .expect("wait for effect");
    assert!(
        outcome.satisfied && !outcome.timed_out,
        "{label} was not observed: {outcome:?}"
    );
}

fn navigate_and_capture(
    adapter: &mut CdpAdapter,
    target: TargetId,
    url: &str,
    title: &str,
) -> PageCapture {
    adapter.navigate(target, url).expect("navigate");
    let outcome = adapter
        .wait(&WaitPredicate::NavigationComplete { target })
        .expect("wait for navigation");
    assert!(
        outcome.satisfied && !outcome.timed_out,
        "navigation to {title:?} did not complete: {outcome:?}"
    );
    let capture = adapter
        .capture(&CaptureRequest::initial())
        .expect("capture");
    main_document(&capture, title);
    capture
}

fn assert_initial_capture(
    adapter: &mut CdpAdapter,
    target: TargetId,
    capture: &PageCapture,
) -> (NodeRef, (f64, f64)) {
    let document = main_document(capture, "fixture");
    assert_eq!(
        document.nodes.first().map(|node| node.node_name.as_str()),
        Some("#document")
    );

    let button = document
        .nodes
        .iter()
        .find(|node| {
            node.node_name == "BUTTON"
                && node.attributes.get("aria-label").map(String::as_str) == Some("Confirm")
        })
        .expect("fixture button is captured");
    let rect = button.layout.expect("fixture button has layout");
    assert!(rect.has_area(), "button layout has area: {rect:?}");

    let ax = capture
        .ax_nodes
        .iter()
        .find(|node| node.backend_node_id == Some(button.backend_node_id))
        .expect("button appears in the AX forest");
    assert_eq!(ax.role.as_deref(), Some("button"));
    assert_eq!(ax.name.as_deref(), Some("Confirm"));
    assert_eq!(ax.target, Some(document.target), "AX node keeps its target");
    assert_eq!(ax.frame, Some(document.frame), "AX node keeps its frame");
    assert_eq!(capture.connection_epoch, ConnectionEpoch::new(1));

    assert!(
        document.nodes.iter().any(|node| node.node_name == "INPUT"
            && node.attributes.get("name").map(String::as_str) == Some("name")),
        "form control is captured"
    );
    assert!(
        document
            .nodes
            .iter()
            .filter(|node| node.node_name == "BUTTON")
            .count()
            >= 2,
        "shadow-DOM button is captured alongside the light-DOM button"
    );

    let frames = adapter.frames(target).expect("enumerate frames");
    assert!(
        frames.iter().any(|frame| frame.parent.is_none()),
        "main frame is enumerated"
    );
    let child = frames
        .iter()
        .find(|frame| frame.parent.is_some())
        .expect("srcdoc iframe frame is enumerated");
    assert!(
        matches!(child.support, Support::Supported | Support::Partial(_)),
        "same-process child frame has a usable support report: {:?}",
        child.support
    );

    let oopif = adapter
        .capabilities()
        .get(Capability::OopifRouting)
        .expect("OOPIF capability is reported");
    assert!(
        matches!(oopif, Support::Partial(reason) if !reason.is_empty()),
        "OOPIF must stay visibly partial, not silently supported: {oopif:?}"
    );

    let node_ref = NodeRef::new(
        document.target,
        document.frame,
        document.document_epoch,
        button.backend_node_id,
    );
    let point = (rect.x + rect.width - 8.0, rect.y + rect.height / 2.0);
    (node_ref, point)
}

fn assert_computed_styles(adapter: &mut CdpAdapter) {
    let capture = adapter
        .capture(&CaptureRequest {
            computed_styles: vec!["display".to_owned()],
            ..CaptureRequest::initial()
        })
        .expect("capture with computed styles");
    let document = main_document(&capture, "fixture");
    let button = document
        .nodes
        .iter()
        .find(|node| node.node_name == "BUTTON")
        .expect("button is captured with computed styles");
    assert!(
        button
            .computed_style
            .get("display")
            .is_some_and(|view| !view.is_empty()),
        "computed display style is captured: {:?}",
        button.computed_style
    );
}

fn assert_node_refs_stable(adapter: &mut CdpAdapter, first: &PageCapture) {
    let second = adapter
        .capture(&CaptureRequest::initial())
        .expect("second capture");
    assert_eq!(
        node_refs(first),
        node_refs(&second),
        "a second capture of the same document must keep every node ref"
    );
}

fn assert_validation(adapter: &mut CdpAdapter, node_ref: NodeRef, point: (f64, f64)) {
    let validation = adapter
        .validate(node_ref, Some(point))
        .expect("validate button");
    assert!(validation.exists, "button exists: {validation:?}");
    assert!(validation.route_matches, "button route matches");
    assert!(validation.attached, "button is attached");
    assert_eq!(validation.material.role.as_deref(), Some("button"));
    assert_eq!(validation.material.name.as_deref(), Some("Confirm"));
    let hit = validation.hit.expect("hit-test returns a node");
    assert_eq!(
        hit.backend_node_id(),
        node_ref.backend_node_id(),
        "hit-test resolves the button"
    );
    assert_eq!(
        validation.material.role.as_deref(),
        Some("button"),
        "validation reads the current role"
    );
    assert_eq!(
        validation.material.name.as_deref(),
        Some("Confirm"),
        "validation reads the current accessible name"
    );
}

fn assert_same_document_navigation(
    adapter: &mut CdpAdapter,
    target: TargetId,
    before: &PageCapture,
) {
    let url = format!("{FIXTURE}#fragment");
    adapter
        .navigate(target, &url)
        .expect("same-document navigation");
    let outcome = adapter
        .wait(&WaitPredicate::NavigationComplete { target })
        .expect("wait for same-document navigation");
    assert!(
        outcome.satisfied && !outcome.timed_out,
        "same-document navigation did not complete: {outcome:?}"
    );
    let after = adapter
        .capture(&CaptureRequest::initial())
        .expect("capture after same-document navigation");
    assert_eq!(
        main_document(&after, "fixture").document_epoch,
        main_document(before, "fixture").document_epoch,
        "same-document navigation must not create a new document epoch"
    );
    assert_eq!(
        node_refs(&after),
        node_refs(before),
        "same-document navigation must keep node refs valid"
    );
}

fn assert_navigation_replaces_document(
    adapter: &mut CdpAdapter,
    target: TargetId,
    before: &PageCapture,
    old_ref: NodeRef,
) {
    let after = navigate_and_capture(adapter, target, SECOND, "second");
    let detached = |page: &PageCapture| {
        page.issues
            .iter()
            .any(|i| i.kind == CaptureIssueKind::FrameDetached)
    };
    assert!(
        detached(&after),
        "the first inventory must account for the lost child"
    );
    let refreshed = adapter
        .capture(&CaptureRequest::initial())
        .expect("refresh second");
    main_document(&refreshed, "second");
    assert!(
        !detached(&refreshed),
        "historical detach is not an ongoing gap"
    );
    let child = main_document(before, "child");
    let stale_child = adapter
        .validate(
            NodeRef::new(
                target,
                child.frame,
                child.document_epoch,
                child.nodes[0].backend_node_id,
            ),
            None,
        )
        .expect("stale child validation");
    assert!(!stale_child.route_matches);
    let next_document = main_document(&after, "second");
    let old_epoch: DocumentEpoch = main_document(before, "fixture").document_epoch;
    assert_ne!(
        next_document.document_epoch, old_epoch,
        "cross-document navigation creates a new document epoch"
    );
    assert_ne!(
        node_refs(&after),
        node_refs(before),
        "cross-document navigation invalidates the old node refs"
    );

    let stale = adapter
        .validate(old_ref, None)
        .expect("stale validation is not an error");
    assert!(!stale.exists, "old node ref no longer exists: {stale:?}");
    assert!(!stale.route_matches, "old node ref has a stale route");

    let events = adapter.drain_events();
    assert!(
        events.iter().any(|event| {
            event.target == target
                && matches!(
                    event.kind,
                    AdapterEventKind::DocumentUpdated | AdapterEventKind::ChildDocumentAttached
                )
        }),
        "navigation produced a document invalidation event: {events:?}"
    );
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
            "no page target appeared within {TARGET_DEADLINE:?}"
        );
        thread::sleep(POLL_INTERVAL);
    }
}

fn main_document<'a>(capture: &'a PageCapture, title: &str) -> &'a DocumentCapture {
    capture
        .documents
        .iter()
        .find(|document| document.title == title)
        .unwrap_or_else(|| {
            let seen = capture
                .documents
                .iter()
                .map(|document| (document.url.as_str(), document.title.as_str()))
                .collect::<Vec<_>>();
            panic!("capture has no document titled {title:?}; saw {seen:?}")
        })
}

fn node_refs(capture: &PageCapture) -> HashSet<NodeRef> {
    capture
        .documents
        .iter()
        .flat_map(|document| {
            document.nodes.iter().map(|node| {
                NodeRef::new(
                    document.target,
                    document.frame,
                    document.document_epoch,
                    node.backend_node_id,
                )
            })
        })
        .collect()
}
