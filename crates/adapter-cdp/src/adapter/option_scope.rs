//! Resolve the pinned objects, not whatever currently shares their IDs.
use super::{AdapterError, CdpAdapter, NodeRef, json};
use state_core::option_scope::OptionScope;

const GROUP: &str = "state-option-validation";
const CHECK: &str = r#"function(field,list,id) {
  const doc=this.ownerDocument;
  if (![field,list,this].every(n=>n.isConnected && n.getRootNode()===doc)) return false;
  if (field.getAttribute('role')!=='combobox' || field.getAttribute('aria-expanded')!=='true' ||
      field.matches(':disabled,[disabled]') || field.getAttribute('aria-disabled')==='true' ||
      list.hasAttribute('disabled') || this.matches('[disabled],[aria-disabled="true"]') ||
      list.id!==id || list.getAttribute('role')!=='listbox' ||
      list.getAttribute('aria-disabled')==='true' || this.getAttribute('role')!=='option' ||
      this.closest('[role="listbox"]')!==list) return false;
  const tokens=n=>(n.getAttribute('aria-controls')||'').split(/[ \t\n\f\r]+/).filter(Boolean);
  const refs=tokens(field);
  if (refs.length!==1 || refs[0]!==id) return false;
  for (const n of doc.querySelectorAll('[id],[aria-controls]')) {
    if ((n!==list && n.id===id) || (n!==field && tokens(n).includes(id))) return false;
  }
  return true;
}"#;

impl CdpAdapter {
    pub(super) fn check_option_relation(
        &mut self,
        scope: &OptionScope,
        option: NodeRef,
    ) -> Result<bool, AdapterError> {
        if [scope.field, scope.list].iter().any(|n| {
            n.target() != option.target()
                || n.frame() != option.frame()
                || n.document_epoch() != option.document_epoch()
        }) {
            return Ok(false);
        }
        let session = self.ensure_session(option.target())?;
        if let Some(name) = &scope.name {
            let material = self.read_material(&session, scope.field.backend_node_id())?;
            if material.name.as_ref() != Some(name) {
                return Ok(false);
            }
        }
        let result = self.sample_relation(&session, scope, option);
        let _ = self.call(
            Some(&session),
            "Runtime.releaseObjectGroup",
            json!({"objectGroup":GROUP}),
        );
        Ok(result?
            && self.frames.get(&option.frame()).is_some_and(|f| {
                !f.detached() && f.target == option.target() && f.epoch == option.document_epoch()
            }))
    }

    fn sample_relation(
        &mut self,
        session: &str,
        scope: &OptionScope,
        option: NodeRef,
    ) -> Result<bool, AdapterError> {
        let mut objects = Vec::new();
        for node in [option, scope.field, scope.list] {
            let resolved = self.call(
                Some(session),
                "DOM.resolveNode",
                json!({
                    "backendNodeId":node.backend_node_id(),"objectGroup":GROUP
                }),
            )?;
            let Some(id) = resolved["object"]["objectId"].as_str() else {
                return Ok(false);
            };
            objects.push(id.to_owned());
        }
        let result=self.call(Some(session),"Runtime.callFunctionOn",json!({
            "objectId":objects[0],"functionDeclaration":CHECK,"returnByValue":true,"silent":true,
            "arguments":[{"objectId":objects[1]},{"objectId":objects[2]},{"value":scope.id}]
        }))?;
        Ok(result["result"]["value"] == true)
    }
}
