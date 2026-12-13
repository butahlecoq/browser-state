use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;

use adapter_api::{
    AdapterError, AdapterEvent, BrowserAdapter, Capabilities, CaptureRequest, DispatchReceipt,
    DispatchRequest, FrameInfo, Input, TargetInfo, TargetValidation, WaitOutcome, WaitPredicate,
    mock::MockAdapter,
};
use serde_json::{Value, json};
use state_core::capture::PageCapture;
use state_core::ids::{ConnectionEpoch, NodeRef, TargetId};
use state_harness::{BrowserSession, ToolServer};

use super::{action_id, adapter, call, content_json, queue_validation, two_field_capture};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Reply {
    Lost,
    Sent,
    Acknowledged,
}

const REPLIES: [Reply; 3] = [Reply::Lost, Reply::Sent, Reply::Acknowledged];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Fill {
    field: &'static str,
    value: &'static str,
}

#[derive(Clone, Debug)]
enum Call {
    Single(Fill),
    Batch(Vec<Fill>),
}

impl Call {
    fn fills(&self) -> &[Fill] {
        match self {
            Self::Single(fill) => std::slice::from_ref(fill),
            Self::Batch(items) => items,
        }
    }

    fn run(&self, server: &mut ToolServer, snapshot: &Value, id: u64, asserted: bool) -> Value {
        let item = |fill: &Fill| {
            let mut item = json!({
                "action_id": action_id(snapshot, fill.field), "value": fill.value
            });
            if asserted {
                item["operation"] = json!("fill");
            }
            item
        };
        let (name, mut args) = match self {
            Self::Single(fill) => ("state_act", item(fill)),
            Self::Batch(items) => (
                "state_act_batch",
                json!({
                    "items": items.iter().map(item).collect::<Vec<_>>()
                }),
            ),
        };
        args["state_id"] = snapshot["state_id"].clone();
        call(server, id, name, &args)
    }
}

fn calls() -> Vec<Call> {
    let fills: Vec<_> = ["Destination", "Guests"]
        .into_iter()
        .flat_map(|field| ["A", "B"].map(|value| Fill { field, value }))
        .collect();
    let mut cases = Vec::new();
    for &first in &fills {
        cases.push(Call::Single(first));
        cases.push(Call::Batch(vec![first]));
        for &second in &fills {
            if first.field != second.field {
                cases.push(Call::Batch(vec![first, second]));
            }
        }
    }
    cases
}

struct Probe {
    inner: MockAdapter,
    replies: VecDeque<Reply>,
    attempts: Rc<RefCell<Vec<Fill>>>,
}

impl BrowserAdapter for Probe {
    fn dispatch(&mut self, request: &DispatchRequest) -> Result<DispatchReceipt, AdapterError> {
        let field = match request.node_ref.backend_node_id() {
            3 => "Destination",
            5 => "Guests",
            other => panic!("unexpected target {other}"),
        };
        let Input::Fill(text) = &request.input else {
            panic!("unexpected input")
        };
        let value = match text.as_str() {
            "A" => "A",
            "B" => "B",
            other => panic!("unexpected value {other}"),
        };
        self.attempts.borrow_mut().push(Fill { field, value });
        let reply = self.replies.pop_front().unwrap_or(Reply::Acknowledged);
        if reply == Reply::Lost {
            self.replies.clear();
            return Err(AdapterError::Timeout {
                operation: "input".into(),
            });
        }
        let mut receipt = self.inner.dispatch(request)?;
        receipt.acknowledged = reply == Reply::Acknowledged;
        Ok(receipt)
    }

    fn capabilities(&self) -> &Capabilities {
        self.inner.capabilities()
    }
    fn targets(&mut self) -> Result<Vec<TargetInfo>, AdapterError> {
        self.inner.targets()
    }
    fn frames(&mut self, target: TargetId) -> Result<Vec<FrameInfo>, AdapterError> {
        self.inner.frames(target)
    }
    fn capture(&mut self, request: &CaptureRequest) -> Result<PageCapture, AdapterError> {
        self.inner.capture(request)
    }
    fn drain_events(&mut self) -> Vec<AdapterEvent> {
        self.inner.drain_events()
    }
    fn validate(
        &mut self,
        node: NodeRef,
        hit: Option<(f64, f64)>,
    ) -> Result<TargetValidation, AdapterError> {
        self.inner.validate(node, hit)
    }
    fn scroll_into_view(&mut self, node: NodeRef) -> Result<(), AdapterError> {
        self.inner.scroll_into_view(node)
    }
    fn navigate(&mut self, target: TargetId, url: &str) -> Result<(), AdapterError> {
        self.inner.navigate(target, url)
    }
    fn wait(&mut self, predicate: &WaitPredicate) -> Result<WaitOutcome, AdapterError> {
        self.inner.wait(predicate)
    }
}

#[test]
fn malformed_operation_never_defaults_to_a_fill() {
    let mut inner = adapter(two_field_capture("https://example.test/", "", ""));
    queue_validation(&mut inner);
    queue_validation(&mut inner);
    let attempts = Rc::new(RefCell::new(Vec::new()));
    let probe = Probe {
        inner,
        replies: [Reply::Acknowledged; 2].into(),
        attempts: Rc::clone(&attempts),
    };
    let mut server = ToolServer::new(BrowserSession::new(
        Box::new(probe),
        ConnectionEpoch::new(1),
    ));
    let view = content_json(&call(&mut server, 1, "state_snapshot", &json!({})));
    for (n, bad) in [
        json!(false),
        json!(null),
        json!(1),
        json!("unknown"),
        json!("click"),
        json!("select"),
    ]
    .into_iter()
    .enumerate()
    {
        let item = json!({"operation":bad,"action_id":action_id(&view,"Guests"),"value":"B"});
        for (tool, mut args) in [
            (
                "state_act_batch",
                json!({"items":[{"action_id":action_id(&view,"Destination"),"value":"A"},item]}),
            ),
            ("state_act", item),
        ] {
            args["state_id"] = view["state_id"].clone();
            let response = call(&mut server, n as u64 + 2, tool, &args);
            assert!(attempts.borrow().is_empty(), "{tool}: {response}");
            assert_eq!(response["result"]["isError"], true);
            assert!(super::content_text(&response).contains("default"));
        }
    }
    for invalid in [
        json!({"key":"Enter"}),
        json!({}),
        json!({"value":"x","code":"Enter"}),
    ] {
        let mut item = invalid;
        item["operation"] = json!("fill");
        item["action_id"] = json!(action_id(&view, "Guests"));
        let args = json!({"state_id":view["state_id"],"items":[{"action_id":action_id(&view,"Destination"),"value":"A"},item]});
        let response = call(&mut server, 12, "state_act_batch", &args);
        assert_eq!(response["result"]["isError"], true);
        assert!(attempts.borrow().is_empty(), "{response}");
    }
}

#[derive(Debug)]
struct Trace<'a> {
    first: &'a Call,
    retry: &'a Call,
    replies: [Reply; 2],
    capture_failed: bool,
}

impl Trace<'_> {
    fn check(&self, asserted: [bool; 2]) {
        let mut inner = adapter(two_field_capture("https://example.test/", "", ""));
        for _ in 0..4 {
            queue_validation(&mut inner);
        }
        inner.push_capture_success();
        if self.capture_failed {
            inner.push_capture_error(AdapterError::Timeout {
                operation: "capture".into(),
            });
        }
        let attempts = Rc::new(RefCell::new(Vec::new()));
        let probe = Probe {
            inner,
            replies: self
                .replies
                .into_iter()
                .take(self.first.fills().len())
                .collect(),
            attempts: Rc::clone(&attempts),
        };
        let mut server = ToolServer::new(BrowserSession::new(
            Box::new(probe),
            ConnectionEpoch::new(1),
        ));
        let snapshot = content_json(&call(&mut server, 1, "state_snapshot", &json!({})));
        let first = self.first.run(&mut server, &snapshot, 2, asserted[0]);
        assert_eq!(first["result"]["isError"], false, "{self:?}: {first}");
        assert_eq!(
            content_json(&first)["capture_error"].is_string(),
            self.capture_failed,
            "{self:?}"
        );

        let lost = self.replies.iter().position(|reply| *reply == Reply::Lost);
        let mut expected = self.first.fills().to_vec();
        if let Some(index) = lost {
            expected.truncate(index + 1);
        }
        assert_eq!(*attempts.borrow(), expected, "initial dispatch: {self:?}");
        let retry = self.retry.run(&mut server, &snapshot, 3, asserted[1]);
        assert_eq!(
            retry["result"]["isError"], !self.capture_failed,
            "{self:?}: {retry}"
        );
        if self.capture_failed {
            let unknown = lost.and_then(|index| self.first.fills().get(index));
            for fill in self.retry.fills() {
                if Some(fill) == unknown {
                    break;
                }
                if !expected.contains(fill) {
                    expected.push(*fill);
                }
            }
        }
        assert_eq!(*attempts.borrow(), expected, "retry dispatch: {self:?}");
    }
}

#[test]
fn bounded_retry_dispatch() {
    let calls = calls();
    let mut checked = 0;
    for first in &calls {
        for retry in &calls {
            for a in REPLIES {
                for b in REPLIES {
                    for capture_failed in [true, false] {
                        Trace {
                            first,
                            retry,
                            replies: [a, b],
                            capture_failed,
                        }
                        .check([false, false]);
                        checked += 1;
                    }
                }
            }
        }
    }
    assert_eq!(checked, 4608);
    println!("checked {checked} bounded MCP retry schedules");
}

#[test]
fn asserted_and_omitted_fills_share_retry_identity() {
    for call in calls() {
        let retry = Call::Batch(call.fills().to_vec());
        for asserted in [[true, false], [false, true]] {
            for reply in REPLIES {
                Trace {
                    first: &call,
                    retry: &retry,
                    replies: [reply; 2],
                    capture_failed: true,
                }
                .check(asserted);
            }
        }
    }
}
