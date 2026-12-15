//! An action identifies a document, not a control to dispatch or re-resolve.
use super::{ActionId, BrowserSession, SessionError, WaitResult, wait_result};
use state_core::capture::NodeType;

impl BrowserSession {
    pub(crate) fn wait_document(
        &mut self,
        state: u64,
        action: u32,
        text: &str,
        disappears: bool,
        timeout_ms: u64,
    ) -> Result<WaitResult, SessionError> {
        if self.current_state_id() != Some(state) {
            return Err(SessionError::UnknownState(state));
        }
        if text.trim().is_empty() {
            return Err(SessionError::Expand("wait text must not be empty".into()));
        }
        let record = self
            .observed_dom()
            .ok_or_else(|| SessionError::Expand("document_of needs a fresh complete DOM".into()))?;
        let anchor = record
            .projection
            .action(ActionId::new(action))
            .ok_or_else(|| SessionError::Expand("unknown document_of action".into()))?
            .node_ref;
        let root = record
            .state
            .document(anchor.target(), anchor.frame())
            .and_then(|d| d.nodes().first())
            .filter(|n| {
                n.node_type == NodeType::Document
                    && n.node_ref.document_epoch() == anchor.document_epoch()
            })
            .ok_or_else(|| SessionError::Expand("missing document root".into()))?
            .node_ref;
        let outcome = self
            .adapter
            .wait_document_text(root, text, disappears, timeout_ms);
        let current = self.observe_state()?;
        let continuous = self
            .observed_dom()
            .is_some_and(|r| r.state.node(root).is_some());
        let (status, evidence, detail) = match outcome {
            _ if !continuous => ("inconclusive", None, Some("document continuity lost")),
            Ok(Some(sample)) if sample.satisfied && !sample.timed_out => {
                ("satisfied", sample.last_value, None)
            }
            Ok(Some(sample)) if sample.timed_out => ("timeout", sample.last_value, None),
            _ => ("inconclusive", None, Some("document rendering unavailable")),
        };
        let mode = if disappears { "absent" } else { "present" };
        Ok(wait_result(
            status,
            Some(format!("document_of {action}: text {text:?} {mode}")),
            evidence,
            detail.map(str::to_owned),
            current,
        ))
    }
}
