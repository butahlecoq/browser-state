//! Two experimental policies, evaluated only on a closed local fixture.
//! Run with `cargo run -p state-eval --example portal_rehearsal`.
use std::fmt::Write;
use std::time::Instant;

use adapter_api::{BrowserAdapter, EvalWorld, WaitPredicate};
use adapter_cdp::CdpAdapter;
use serde_json::{Value, json};
use state_core::coverage::DataKind;
use state_core::ids::{ConnectionEpoch, NodeRef, TargetId};
use state_core::projection::{Projection, SemanticProjector};
use state_core::state::{DocumentState, DomNode};
use state_engine::action::{ActionInput, DispatchStatus, Executor, prepare_action};
use state_engine::session::{CaptureSession, Observed};

const HTML: &str = r#"<!doctype html><title>Two lists</title>
<input role="combobox" aria-label="A" aria-controls="p" aria-expanded="true">
<input role="combobox" aria-label="B" aria-controls="q" aria-expanded="true">
<div role="listbox" id="p"><div tabindex="0" role="option">North</div></div>
<div role="listbox" id="q"><div tabindex="0" role="option">South</div></div>
<script>
(() => {
  const [a,b]=document.querySelectorAll('input');
  const list=document.getElementById('p'), option=list.firstElementChild;
  let redirect=false,late=false;
  document.addEventListener('redirect',()=>{redirect=true});
  document.addEventListener('late',()=>{late=true});
  document.addEventListener('pointerdown',e=>{
    if(late && e.isTrusted){a.setAttribute('aria-controls','q');b.setAttribute('aria-controls','p')}
  });
  const events=[];
  document.addEventListener('click',e=>{
    if(!e.isTrusted) return;
    const n=e.target.closest('[role=option]');
    events.push([n===option,n?.parentElement===list]);
    if(n){
      const owner=redirect ? b : [a,b].find(f=>f.getAttribute('aria-controls')===n.parentElement.id)||a;
      owner.value=n.textContent;
    }
    document.documentElement.dataset.events=JSON.stringify(events);
  });
})();
</script>"#;

const SWAP: &str = "a.setAttribute('aria-controls','q');b.setAttribute('aria-controls','p')";
const REDIRECT: &str = "document.dispatchEvent(new Event('redirect'))";
const CASES: &[(&str, &str)] = &[
    ("stable", ""),
    ("hidden", "p.hidden=true"),
    ("reopen", "p.hidden=true;void p.offsetWidth;p.hidden=false"),
    ("option", "o.replaceWith(o.cloneNode(true))"),
    (
        "list",
        "const r=p.cloneNode(false);p.replaceWith(r);r.append(o)",
    ),
    (
        "transfer",
        "a.removeAttribute('aria-controls');b.setAttribute('aria-controls','p')",
    ),
    ("swap", SWAP),
    (
        "duplicate",
        "const d=document.createElement('span');d.id='p';document.body.append(d)",
    ),
    ("missing", "a.removeAttribute('aria-controls')"),
    ("redirect", REDIRECT),
    ("twins", ""),
    ("twins_swap", SWAP),
    ("late", "document.dispatchEvent(new Event('late'))"),
    ("live_only", REDIRECT),
    ("copy_only", ""),
    ("undeclared", ""),
];

struct Page {
    adapter: CdpAdapter,
    target: TargetId,
    session: CaptureSession,
}

impl Page {
    fn new(html: &str) -> Self {
        let mut adapter = CdpAdapter::launch().expect("launch");
        let target = adapter.open_target("about:blank").unwrap();
        let mut url = String::from("data:text/html;charset=utf-8,");
        for byte in html.bytes() {
            write!(&mut url, "%{byte:02X}").unwrap();
        }
        adapter.navigate(target, &url).unwrap();
        assert!(
            adapter
                .wait(&WaitPredicate::NavigationComplete { target })
                .unwrap()
                .satisfied
        );
        let mut session = CaptureSession::new(ConnectionEpoch::new(1));
        session.set_target(Some(target));
        Self {
            adapter,
            target,
            session,
        }
    }

    fn observe(&mut self) -> View {
        let obs = self.session.observe(&mut self.adapter).unwrap();
        let projection = SemanticProjector::flat(&obs.state);
        View { obs, projection }
    }

    fn eval(&mut self, expr: &str) -> Value {
        let reply = self
            .adapter
            .evaluate(self.target, expr, EvalWorld::Isolated, 3000)
            .unwrap();
        assert!(!reply.timed_out && reply.exception.is_none(), "{reply:?}");
        serde_json::from_str(&reply.value.unwrap()).unwrap()
    }

    fn change(&mut self, code: &str) {
        self.eval(&format!("(()=>{{const [a,b]=document.querySelectorAll('input'),p=document.getElementById('p'),o=p.firstElementChild;{code};return true}})()"));
    }

    fn click(&mut self, view: &View, option: NodeRef) -> String {
        let action = view
            .projection
            .actions
            .iter()
            .find(|a| a.node_ref == option && a.role == "option")
            .unwrap();
        let prepared =
            prepare_action(&view.projection, action.id.get(), ActionInput::default()).unwrap();
        match Executor::new().execute_prepared(&mut self.adapter, &view.obs.state, &prepared, "one")
        {
            Ok(outcome) if outcome.dispatch == DispatchStatus::Acknowledged => "ack".into(),
            Ok(outcome) => format!("{:?}", outcome.dispatch),
            Err(error) => error.to_string(),
        }
    }

    fn values(&mut self) -> Value {
        self.eval("[...document.querySelectorAll('input')].map(n=>n.value)")
    }
}

struct View {
    obs: Observed,
    projection: Projection,
}

#[derive(Debug, PartialEq, Eq)]
struct Binding {
    field: NodeRef,
    list: NodeRef,
    option: NodeRef,
    id: String,
}

fn unique<T>(mut iter: impl Iterator<Item = T>) -> Option<T> {
    let first = iter.next()?;
    iter.next().is_none().then_some(first)
}

fn attr<'a>(node: &'a DomNode, key: &str) -> Option<&'a str> {
    node.attributes.get(key).map(String::as_str)
}

fn nearest_list(doc: &DocumentState, option: NodeRef) -> Option<&DomNode> {
    let mut index = doc.index_of(option)?;
    loop {
        index = doc.parents()[index as usize]?;
        let parent = doc.node(index)?;
        if attr(parent, "role") == Some("listbox") {
            return Some(parent);
        }
    }
}

impl View {
    // Single-document light DOM only. Require a complete fresh scope for
    // negative evidence; do not use the first-match document ID index.
    fn doc(&self) -> Option<&DocumentState> {
        let state = &self.obs.state;
        let dom = unique(state.scopes().values())?.kind(DataKind::Dom)?;
        if !dom.coverage.is_complete() || !dom.freshness.is_observed() {
            return None;
        }
        unique(state.documents().iter())
    }

    fn resolve(&self, declared: bool, field_name: &str, label: &str) -> Option<Binding> {
        let doc = self.doc()?;
        let actions = &self.projection.actions;
        let field = unique(
            actions
                .iter()
                .filter(|a| a.role == "combobox" && a.name == field_name),
        )?
        .node_ref;
        let input = self.obs.state.node(field)?;
        let controls =
            attr(input, "aria-controls").and_then(|ids| unique(ids.split_ascii_whitespace()));
        if declared && (attr(input, "aria-expanded") != Some("true") || controls.is_none()) {
            return None;
        }
        let options = actions
            .iter()
            .filter(|a| a.role == "option" && a.name == label);
        let candidates = options.filter_map(|a| {
            let list = nearest_list(doc, a.node_ref)?;
            let id = attr(list, "id")?;
            if controls.is_some_and(|expected| expected != id) {
                return None;
            }
            Some(Binding {
                field,
                list: list.node_ref,
                option: a.node_ref,
                id: id.into(),
            })
        });
        let binding = unique(candidates)?;
        if declared {
            let id = binding.id.as_str();
            let list = unique(doc.nodes().iter().filter(|n| attr(n, "id") == Some(id)))?;
            let owner = unique(doc.nodes().iter().filter(|n| {
                attr(n, "aria-controls")
                    .is_some_and(|ids| ids.split_ascii_whitespace().any(|token| token == id))
            }))?;
            if list.node_ref != binding.list || owner.node_ref != field {
                return None;
            }
        }
        Some(binding)
    }

    fn retained(&self, pin: &Binding) -> bool {
        self.doc().is_some_and(|doc| {
            doc.index_of(pin.field).is_some()
                && nearest_list(doc, pin.option).is_some_and(|list| {
                    list.node_ref == pin.list && attr(list, "id") == Some(pin.id.as_str())
                })
        })
    }
}

// Recreate the local page, never transfer NodeRefs across sessions. A full
// DOM comparison is deliberately stronger than comparing visible labels.
fn rehearse(html: &str, change: &str, id: &str) -> (String, Value) {
    let mut copy = Page::new(html);
    let before = copy.observe();
    let pin = before
        .resolve(false, "A", "North")
        .expect("replica candidate");
    assert_eq!(pin.id, id);
    copy.change(change);
    let markup = copy.eval("document.documentElement.outerHTML");
    assert_eq!(copy.values(), json!(["", ""]));
    let status = copy.click(&before, pin.option);
    (
        if status == "ack" && copy.values() == json!(["North", ""]) {
            "allow".into()
        } else if status == "ack" {
            "other_field".into()
        } else {
            status
        },
        markup,
    )
}

fn cell(case: &str, change: &str, shadow: bool) -> Value {
    let html = match case {
        "twins" | "twins_swap" => HTML.replace("South", "North"),
        "undeclared" => HTML.replace(" aria-controls=\"p\"", ""),
        _ => HTML.into(),
    };
    let replica_change = match case {
        "live_only" => "",
        "copy_only" => REDIRECT,
        _ => change,
    };
    let mut page = Page::new(&html);
    let before = page.observe();
    assert_eq!(page.values(), json!(["", ""]));
    let lookup = Instant::now();
    let binding = before.resolve(!shadow, "A", "North");
    let lookup_us = lookup.elapsed().as_micros();
    page.change(change);
    let start = Instant::now();
    let mut decision = "unresolved".to_owned();
    let mut dispatch = None;
    let mut copied = false;
    if let Some(pin) = &binding {
        let now = page.observe();
        decision = if !now.retained(pin) {
            "lost".into()
        } else if shadow {
            copied = true;
            let (trial, markup) = rehearse(&html, replica_change, &pin.id);
            if !page.observe().retained(pin)
                || page.eval("document.documentElement.outerHTML") != markup
                || page.values() != json!(["", ""])
            {
                "mismatch".into()
            } else {
                trial
            }
        } else if now.resolve(true, "A", "North").as_ref() == Some(pin) {
            "allow".into()
        } else {
            "changed".into()
        };
    }
    let check_us = start.elapsed().as_micros();
    if decision == "allow" {
        dispatch = Some(page.click(&before, binding.unwrap().option));
    }
    let values = page.values();
    let events = page.eval("JSON.parse(document.documentElement.dataset.events||'[]')");
    json!({"case":case,"shadow":shadow,"lookup_us":lookup_us,"check_us":check_us,
           "copied":copied,"decision":decision,"dispatch":dispatch,"values":values,"events":events})
}

fn main() {
    let filter = std::env::args().nth(1);
    for &(case, change) in CASES {
        if filter.as_deref().is_some_and(|name| name != case) {
            continue;
        }
        for shadow in [false, true, true, false] {
            println!("{}", cell(case, change, shadow));
        }
    }
}
