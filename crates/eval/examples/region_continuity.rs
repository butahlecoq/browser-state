//! Compare canonical layout gains and projected addresses on one loopback page.
//! Inputs: URL, unique opener name and a text witness. No page JS or selectors.
use adapter_api::{BrowserAdapter, WaitPredicate};
use adapter_cdp::CdpAdapter;
use serde_json::json;
use state_core::capture::{NodeType, Rect};
use state_core::coverage::DataKind;
use state_core::ids::{ConnectionEpoch, NodeRef};
use state_core::projection::{ProjectionActionKind, SemanticProjector};
use state_core::state::{CanonicalState, DocumentState, DomNode};
use state_engine::action::{ActionInput, DispatchStatus, Executor, prepare_action};
use state_engine::session::CaptureSession;
use std::collections::HashSet;

fn document(state: &CanonicalState) -> &DocumentState {
    let [doc] = state.documents() else {
        panic!("requires one document")
    };
    assert_eq!(state.scopes().len(), 1);
    for kind in [DataKind::Dom, DataKind::Layout] {
        let evidence = state.scopes().values().next().unwrap().kind(kind).unwrap();
        assert!(evidence.coverage.is_complete() && evidence.freshness.is_observed());
    }
    doc
}

fn parent(doc: &DocumentState, node: NodeRef) -> Option<NodeRef> {
    let index = doc.index_of(node)?;
    Some(doc.node(doc.parents()[index as usize]?)?.node_ref)
}

fn area(n: &DomNode) -> bool {
    n.node_type == NodeType::Element && n.layout.is_some_and(Rect::has_area)
}

fn gains(old: &DocumentState, new: &DocumentState, opener: NodeRef) -> Vec<serde_json::Value> {
    let added: HashSet<_> = new
        .nodes()
        .iter()
        .filter(|n| {
            area(n)
                && !old
                    .index_of(n.node_ref)
                    .and_then(|i| old.node(i))
                    .is_some_and(area)
        })
        .map(|n| n.node_ref)
        .collect();
    new.nodes()
        .iter()
        .filter(|n| {
            added.contains(&n.node_ref)
                && !parent(new, n.node_ref).is_some_and(|p| added.contains(&p))
        })
        .map(|n| {
            let previous = parent(old, n.node_ref);
            json!({"tag":n.node_name,"retained":old.index_of(n.node_ref).is_some(),
                "moved":previous.map(|p|Some(p)!=parent(new,n.node_ref)),
                "old_sibling":previous.is_some() && previous==parent(old,opener)})
        })
        .collect()
}

fn main() {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let [url, label, text] = args.as_slice() else {
        panic!("URL opener text")
    };
    let port = url
        .strip_prefix("http://127.0.0.1:")
        .unwrap()
        .strip_suffix('/')
        .unwrap();
    assert!(port.parse::<u16>().is_ok());
    let mut adapter = CdpAdapter::launch().unwrap();
    let target = adapter.open_target("about:blank").unwrap();
    adapter.navigate(target, url).unwrap();
    assert!(
        adapter
            .wait(&WaitPredicate::NavigationComplete { target })
            .unwrap()
            .satisfied
    );
    let mut session = CaptureSession::new(ConnectionEpoch::new(1));
    session.set_target(Some(target));
    let before = session.observe(&mut adapter).unwrap();
    let old = document(&before.state);
    let projection = SemanticProjector::flat(&before.state);
    let mut actions = projection
        .actions
        .iter()
        .filter(|a| a.name == *label && a.kind == ProjectionActionKind::Click);
    let opener = actions.next().unwrap();
    assert!(actions.next().is_none());
    let prepared = prepare_action(&projection, opener.id.get(), ActionInput::default()).unwrap();
    let result = Executor::new()
        .execute_prepared(&mut adapter, &before.state, &prepared, "open")
        .unwrap();
    assert_eq!(result.dispatch, DispatchStatus::Acknowledged);
    let after = session.observe(&mut adapter).unwrap();
    let new = document(&after.state);
    assert!(new.index_of(opener.node_ref).is_some());
    let projected = SemanticProjector::flat(&after.state);
    let matches: Vec<_> = after
        .state
        .ax()
        .nodes()
        .iter()
        .filter(|n| !n.ignored && n.name.as_ref() == Some(text))
        .map(|n| {
            let node = n.backend_node_id.and_then(|id| {
                new.nodes()
                    .iter()
                    .find(|d| d.node_ref.backend_node_id() == id)
            });
            let address =
                node.is_some_and(|d| projected.actions.iter().any(|a| a.node_ref == d.node_ref));
            json!({"role":n.role,"tag":node.map(|d|&d.node_name),"box":node.map(area),
                "address":address})
        })
        .collect();
    println!(
        "{}",
        json!({"gains":gains(old,new,opener.node_ref),"ax_matches":matches})
    );
}
