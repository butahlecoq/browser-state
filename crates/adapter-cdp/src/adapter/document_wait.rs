//! Resolve one captured Document in its isolated world. Never retarget a poll.
use super::{AdapterError, CdpAdapter, Duration, Instant, NodeRef, WAIT_POLL, WaitOutcome, json};

const GROUP: &str = "state-document-wait";
const SAMPLE: &str = r"function(text) {
  if (this !== document || !this.body || this.visibilityState !== 'visible') return null;
  const rendered = el => el.checkVisibility({visibilityProperty:true, opacityProperty:true})
    && el.getClientRects().length > 0;
  if (!rendered(this.body)) return null;
  for (let w = window; w !== w.top; w = w.parent) {
    const owner = w.frameElement;
    if (!owner || !rendered(owner) || !owner.clientWidth || !owner.clientHeight) return null;
  }
  return this.body.innerText.includes(text);
}";

impl CdpAdapter {
    fn current_document(&self, root: NodeRef) -> bool {
        self.frames.get(&root.frame()).is_some_and(|f| {
            !f.detached() && f.target == root.target() && f.epoch == root.document_epoch()
        })
    }

    pub(super) fn poll_document(
        &mut self,
        root: NodeRef,
        text: &str,
        disappears: bool,
        timeout_ms: u64,
    ) -> Result<Option<WaitOutcome>, AdapterError> {
        let deadline = Instant::now() + Duration::from_millis(timeout_ms.clamp(1, 10_000));
        if !self.current_document(root) {
            return Ok(None);
        }
        let Some(frame) = self
            .frame_id_by_key
            .iter()
            .find_map(|((target, id), frame)| {
                (*target == root.target() && *frame == root.frame()).then(|| id.clone())
            })
        else {
            return Ok(None);
        };
        let session = self.ensure_session(root.target())?;
        let world = self.isolated_frame_world(&session, &frame, GROUP)?;
        let pinned = self.call(
            Some(&session),
            "DOM.resolveNode",
            json!({
                "backendNodeId": root.backend_node_id(), "executionContextId": world,
                "objectGroup": GROUP
            }),
        )?;
        let Some(object) = pinned["object"]["objectId"].as_str() else {
            return Ok(None);
        };
        let result = self.sample_document(&session, object, text, disappears, deadline);
        self.call(
            Some(&session),
            "Runtime.releaseObjectGroup",
            json!({"objectGroup":GROUP}),
        )?;
        if !self.current_document(root) {
            return Ok(None);
        }
        result
    }

    fn sample_document(
        &mut self,
        session: &str,
        object: &str,
        text: &str,
        disappears: bool,
        deadline: Instant,
    ) -> Result<Option<WaitOutcome>, AdapterError> {
        let params = json!({"objectId":object, "functionDeclaration":SAMPLE,
            "arguments":[{"value":text}], "returnByValue":true, "silent":true});
        let mut last_value = None;
        while Instant::now() < deadline {
            let result = self.call(Some(session), "Runtime.callFunctionOn", params.clone())?;
            let Some(present) = result["result"]["value"].as_bool() else {
                return Ok(None);
            };
            if Instant::now() >= deadline {
                break;
            }
            last_value = Some(present.to_string());
            if present != disappears {
                return Ok(Some(WaitOutcome {
                    satisfied: true,
                    timed_out: false,
                    last_value,
                }));
            }
            std::thread::sleep(WAIT_POLL.min(deadline.saturating_duration_since(Instant::now())));
        }
        Ok(Some(WaitOutcome {
            satisfied: false,
            timed_out: true,
            last_value,
        }))
    }
}
