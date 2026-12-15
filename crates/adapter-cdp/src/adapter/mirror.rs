//! One-shot interactive scope. CDP events can invalidate a candidate but
//! cannot certify freshness: re-read the leaf even when no events arrived.

use adapter_api::{CaptureRequest, DispatchRequest, Input};
use serde_json::json;
use state_core::capture::{AxNodeCapture, CaptureIssueKind, DocumentCapture, DomNodeCapture, Rect};
use state_core::ids::{NodeRef, TargetId};

use super::{CaptureAccumulator, CdpAdapter, CdpEvent, parse_ax};

#[derive(Default)]
pub(super) struct Mirror {
    leaf: Option<Leaf>,
    phase: Phase,
    events: bool,
}

#[derive(Default, PartialEq)]
enum Phase {
    #[default]
    Empty,
    Seeded,
    Sending,
    Ready,
    Reading,
}

struct Leaf {
    id: NodeRef,
    dom: DomNodeCapture,
    ax: AxNodeCapture,
}

impl Mirror {
    pub(super) fn configured() -> Option<Self> {
        let events = match std::env::var("BROWSER_STATE_CAPTURE").as_deref() {
            Ok("scoped") => false,
            Ok("mirror") => true,
            _ => return None,
        };
        Some(Self {
            events,
            ..Self::default()
        })
    }

    pub(super) fn invalidate(&mut self) {
        self.phase = Phase::Empty;
        self.leaf = None;
    }

    pub(super) fn seed(&mut self, documents: &[DocumentCapture], nodes: &[AxNodeCapture]) {
        self.invalidate();
        let [doc] = documents else { return };
        let mut inputs = doc.nodes.iter().filter(|n| n.node_name == "INPUT");
        let Some(dom) = inputs.next() else { return };
        if inputs.next().is_some() || dom.current_value.is_none() {
            return;
        }
        let Some(ax) = nodes.iter().find(|ax| {
            !ax.ignored
                && ax.backend_node_id == Some(dom.backend_node_id)
                && dom.ax_node_id.as_ref() == Some(&ax.ax_id)
        }) else {
            return;
        };
        self.leaf = Some(Leaf {
            id: NodeRef::new(
                doc.target,
                doc.frame,
                doc.document_epoch,
                dom.backend_node_id,
            ),
            dom: dom.clone(),
            ax: ax.clone(),
        });
        self.phase = Phase::Seeded;
    }

    pub(super) fn begin(&mut self, request: &DispatchRequest) {
        if self.phase == Phase::Seeded
            && matches!(request.input, Input::Fill(_))
            && self
                .leaf
                .as_ref()
                .is_some_and(|leaf| leaf.id == request.node_ref)
        {
            self.phase = Phase::Sending;
        } else {
            self.invalidate();
        }
    }

    pub(super) fn acknowledge(&mut self) {
        if self.phase == Phase::Sending {
            self.phase = Phase::Ready;
        }
    }

    pub(super) fn observe(&mut self, event: &CdpEvent, target: Option<TargetId>) {
        match event.method.as_str() {
            "Accessibility.nodesUpdated" => {
                if self.phase == Phase::Reading {
                    self.invalidate();
                } else if self.events
                    && let Some(leaf) = &mut self.leaf
                    && target == Some(leaf.id.target())
                {
                    let Ok(nodes) = parse_ax(&event.params, None) else {
                        self.invalidate();
                        return;
                    };
                    for mut node in nodes {
                        if node.ax_id == leaf.ax.ax_id {
                            if node.backend_node_id != Some(leaf.id.backend_node_id()) {
                                self.invalidate();
                                return;
                            }
                            node.target = leaf.ax.target;
                            node.frame = leaf.ax.frame;
                            leaf.ax = node;
                        }
                    }
                }
            }
            "Page.frameStartedLoading"
            | "Page.frameAttached"
            | "Page.navigatedWithinDocument"
            | "Accessibility.loadComplete"
            | "Target.attachedToTarget" => self.invalidate(),
            method if method.starts_with("DOM.") => self.invalidate(),
            _ => {}
        }
    }

    fn consume(&mut self) -> Option<Leaf> {
        let leaf = self.leaf.take();
        if self.phase == Phase::Ready {
            self.phase = Phase::Reading;
            leaf
        } else {
            self.invalidate();
            None
        }
    }
}

impl CdpAdapter {
    pub(super) fn try_scoped(
        &mut self,
        targets: &[TargetId],
        request: &CaptureRequest,
        out: &mut CaptureAccumulator,
    ) -> bool {
        let Some(mut leaf) = self.mirror.as_mut().and_then(Mirror::consume) else {
            return false;
        };
        let id = leaf.id;
        let target = id.target();
        if targets != [target]
            || request.scopes != [state_core::coverage::ScopeId::from("page")]
            || !request.include_accessibility
            || request.max_ax_depth.is_some()
            || !self.oopif_frames.parents.is_empty()
            || self.disconnected_pending
            || self.main_frames.get(&target) != Some(&id.frame())
            || !self
                .frames
                .get(&id.frame())
                .is_some_and(|frame| !frame.detached() && frame.epoch == id.document_epoch())
        {
            return false;
        }
        let Some((url, title)) = self.refresh_leaf(&mut leaf, request) else {
            return false;
        };
        if !self
            .mirror
            .as_ref()
            .is_some_and(|m| m.phase == Phase::Reading)
        {
            return false;
        }
        out.captured_frames.insert((target, id.frame()));
        out.captured_epochs
            .insert((target, id.frame()), id.document_epoch());
        out.documents.push(DocumentCapture {
            base_url: None,
            target,
            frame: id.frame(),
            document_epoch: id.document_epoch(),
            url,
            title,
            nodes: vec![leaf.dom],
        });
        out.ax_nodes.push(leaf.ax.clone());
        out.ax_by_target.insert(target, vec![leaf.ax]);
        out.issue(CaptureIssueKind::UnsupportedData,
            "Scoped input only: other DOM, AX, layout, ancestors, shadow trees and listener facts not observed; use state_snapshot for full capture".to_owned());
        true
    }

    fn refresh_leaf(
        &mut self,
        leaf: &mut Leaf,
        request: &CaptureRequest,
    ) -> Option<(String, String)> {
        let session = self.ensure_session(leaf.id.target()).ok()?;
        let world = self.create_isolated_world(&session).ok()?;
        let backend = leaf.id.backend_node_id();
        let resolved = self
            .call(
                Some(&session),
                "DOM.resolveNode",
                json!({
                    "backendNodeId":backend,"executionContextId":world
                }),
            )
            .ok()?;
        let object = resolved.pointer("/object/objectId")?.as_str()?;
        let result = self.call(
            Some(&session),
            "Runtime.callFunctionOn",
            json!({
                "objectId":object,"functionDeclaration":READ_INPUT,"returnByValue":true,
                "arguments":[{"value":request.computed_styles},{"value":request.include_layout},
                             {"value":leaf.dom.attributes}]
            }),
        );
        self.call(
            Some(&session),
            "Runtime.releaseObject",
            json!({"objectId":object}),
        )
        .ok()?;
        let result = result.ok()?;
        let row = result.pointer("/result/value")?;
        leaf.dom.current_value = Some(row.get("value")?.as_str()?.to_owned());
        leaf.dom.computed_style = serde_json::from_value(row.get("styles")?.clone()).ok()?;
        leaf.dom.layout = if request.include_layout {
            Some(serde_json::from_value::<Rect>(row.get("rect")?.clone()).ok()?)
        } else {
            None
        };
        leaf.dom.parent = None;
        leaf.dom.click_listener = None;
        let tree = self
            .call(
                Some(&session),
                "Accessibility.getPartialAXTree",
                json!({"backendNodeId":backend,"fetchRelatives":false}),
            )
            .ok()?;
        let mut nodes = parse_ax(&tree, None).ok()?;
        let mut ax = nodes.pop()?;
        if !nodes.is_empty()
            || ax.ignored
            || ax.backend_node_id != Some(backend)
            || ax.ax_id != leaf.ax.ax_id
            || ax.role != leaf.ax.role
            || ax.name != leaf.ax.name
        {
            return None;
        }
        ax.target = Some(leaf.id.target());
        ax.frame = Some(leaf.id.frame());
        ax.parent_id = None;
        leaf.ax = ax;
        Some((
            row.get("url")?.as_str()?.to_owned(),
            row.get("title")?.as_str()?.to_owned(),
        ))
    }
}

// Compare all attributes before reading the property: in particular, do
// not export a value after a change to type or autocomplete.
const READ_INPUT: &str = r"function(styles, layout, attrs) {
    if (!(this instanceof HTMLInputElement) || this.getRootNode() !== document ||
        document.activeElement !== this || window.frames.length || this.disabled ||
        this.attributes.length !== Object.keys(attrs).length ||
        Array.from(this.attributes).some(a => !Object.hasOwn(attrs,a.name) || attrs[a.name] !== a.value) ||
        !this.checkVisibility({visibilityProperty:true, opacityProperty:true})) return null;
    const r = this.getBoundingClientRect();
    if (r.width <= 0 || r.height <= 0 || r.right <= 0 || r.bottom <= 0 ||
        r.left >= innerWidth || r.top >= innerHeight) return null;
    const style = getComputedStyle(this);
    return {url:document.URL, title:document.title, value:this.value,
        styles:Object.fromEntries(styles.map(s => [s,style.getPropertyValue(s)])),
        rect:layout ? {x:r.x+scrollX,y:r.y+scrollY,width:r.width,height:r.height} : null};
}";

#[cfg(test)]
mod tests {
    use super::*;
    use adapter_api::{AdapterEventKind, BrowserAdapter, WaitPredicate};
    use state_core::coverage::Coverage;

    #[test]
    fn a_gap_after_send_discards_the_candidate_even_after_draining_events() {
        if std::env::var_os("BROWSER_STATE_CDP_URL").is_some()
            || !std::path::Path::new("/usr/bin/chromium").exists()
        {
            return;
        }
        let mut adapter = CdpAdapter::launch().expect("launch");
        adapter.mirror = Some(Mirror {
            events: true,
            ..Mirror::default()
        });
        let target = adapter.targets().unwrap()[0].target;
        adapter
            .navigate(
                target,
                "data:text/html,<input aria-label='Field'><button>Other</button>",
            )
            .unwrap();
        adapter
            .wait(&WaitPredicate::NavigationComplete { target })
            .unwrap();
        let request = CaptureRequest::initial();
        let before = adapter.capture(&request).unwrap();
        let id = adapter.mirror.as_ref().unwrap().leaf.as_ref().unwrap().id;
        adapter
            .dispatch(&DispatchRequest {
                node_ref: id,
                input: Input::Fill("new".to_owned()),
                request_id: "fill".to_owned(),
            })
            .unwrap();
        assert!(adapter.mirror.as_ref().unwrap().phase == Phase::Ready);
        adapter.push_unrouted(AdapterEventKind::QueueOverflow);
        assert!(
            adapter
                .drain_events()
                .iter()
                .any(|e| e.kind == AdapterEventKind::QueueOverflow)
        );
        let after = adapter.capture(&request).unwrap();
        assert!(
            after
                .scopes
                .values()
                .all(|c| *c == Coverage::CompleteInScope)
        );
        assert_eq!(
            before.documents[0].nodes.len(),
            after.documents[0].nodes.len()
        );
        assert!(
            after.documents[0]
                .nodes
                .iter()
                .any(|n| n.current_value.as_deref() == Some("new"))
        );

        adapter
            .dispatch(&DispatchRequest {
                node_ref: id,
                input: Input::Fill("second".to_owned()),
                request_id: "second".to_owned(),
            })
            .unwrap();
        adapter
            .navigate(
                target,
                "data:text/html,<input aria-label='Field'><button>Replacement</button>",
            )
            .unwrap();
        adapter
            .wait(&WaitPredicate::NavigationComplete { target })
            .unwrap();
        let next = adapter.capture(&request).unwrap();
        assert_ne!(next.documents[0].document_epoch, id.document_epoch());
        assert!(
            next.documents[0]
                .nodes
                .iter()
                .any(|n| n.node_value.as_deref() == Some("Replacement"))
        );
        assert!(!adapter.validate(id, None).unwrap().route_matches);
    }
}
