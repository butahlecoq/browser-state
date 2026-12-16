use super::{AdapterError, CdpAdapter, json};
use state_core::projection::ChildAddress;

const GROUP: &str = "state-child-validation";
const CHECK: &str = r#"function(parent,label,current,text,byText){
  const matches = byText
    ? this.matches('li:not([aria-label],[role],[aria-labelledby],[tabindex])') &&
      parent.matches('ul,ol') && text.trim()===label &&
      !Array.from(parent.children).some(n=>n!==this &&
        (n.textContent.trim()===label || n.getAttribute('aria-label')?.trim()===label))
    : this.getAttribute('aria-label')===label && this.hasAttribute('tabindex') && this.tabIndex>=0 &&
      !Array.from(parent.children).some(n=>n!==this && n.getAttribute('aria-label')===label);
  return this.isConnected && this.getRootNode()===this.ownerDocument &&
    this.parentElement===parent && !this.childElementCount &&
    matches && this.getAttribute('aria-current')===current && this.textContent===text &&
    !this.closest('[inert],[disabled],[aria-disabled="true" i],[aria-hidden="true" i],[hidden],[href],[contenteditable]');
}"#;

impl CdpAdapter {
    pub(super) fn check_child(&mut self, a: &ChildAddress) -> Result<bool, AdapterError> {
        let session = self.ensure_session(a.child.target())?;
        let result = self.sample_child(&session, a);
        let _ = self.call(
            Some(&session),
            "Runtime.releaseObjectGroup",
            json!({"objectGroup":GROUP}),
        );
        Ok(result?
            && self.frames.get(&a.child.frame()).is_some_and(|f| {
                !f.detached() && f.target == a.child.target() && f.epoch == a.child.document_epoch()
            }))
    }

    fn sample_child(&mut self, session: &str, a: &ChildAddress) -> Result<bool, AdapterError> {
        let mut objects = Vec::new();
        for node in [a.parent, a.child] {
            let resolved = self.call(
                Some(session),
                "DOM.resolveNode",
                json!({"backendNodeId":node.backend_node_id(),"objectGroup":GROUP}),
            )?;
            let Some(id) = resolved["object"]["objectId"].as_str() else {
                return Ok(false);
            };
            let listeners = self.call(
                Some(session),
                "DOMDebugger.getEventListeners",
                json!({"objectId":id,"depth":1}),
            )?;
            let Some(list) = listeners["listeners"].as_array() else {
                return Ok(false);
            };
            if list.iter().any(|l| l["type"] == "click") != (node == a.parent) {
                return Ok(false);
            }
            objects.push(id.to_owned());
        }
        let result=self.call(Some(session),"Runtime.callFunctionOn",json!({
            "objectId":objects[1],"functionDeclaration":CHECK,"returnByValue":true,"silent":true,
            "arguments":[{"objectId":objects[0]},{"value":a.label},{"value":a.current},{"value":a.text},{"value":a.by_text}]
        }))?;
        Ok(result["result"]["value"] == true)
    }
}
