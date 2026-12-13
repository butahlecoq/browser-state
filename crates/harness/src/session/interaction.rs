use super::{ActResult, ActionTransaction, Attempt, BrowserSession, SessionError};
use state_engine::action::{Interaction, prepare_interaction};

impl BrowserSession {
    pub(crate) fn screenshot(&mut self) -> Result<String, SessionError> {
        let target = self.lease.current().ok_or(SessionError::NoPageTarget)?;
        Ok(self.adapter.screenshot(target)?)
    }

    pub(crate) fn interact(
        &mut self,
        state_id: u64,
        action_id: u32,
        operation: Interaction,
        digest: Option<&str>,
    ) -> Result<ActResult, SessionError> {
        let tx = ActionTransaction::pin(self, state_id)?;
        let key = match &operation {
            Interaction::Hover => "hover".to_owned(),
            Interaction::Drag(to) => format!("drag:{to}"),
            Interaction::Upload(path) => {
                if !tx.adapter.owns_browser() {
                    return Err(SessionError::Expand(
                        "upload requires managed Chromium".into(),
                    ));
                }
                format!("upload:{path}:{digest:?}")
            }
        };
        let prepared = prepare_interaction(&tx.record.projection, action_id, operation)?;
        let outcome = tx.executor.execute_prepared(
            tx.adapter,
            &tx.record.state,
            &prepared,
            &format!("interact:{state_id}:{action_id}:{key}"),
        )?;
        let attempt = Attempt::new(
            action_id,
            tx.record.handle.observation_id,
            &prepared.descriptor().kind,
            outcome,
        );
        Ok(self.finish_action(state_id, action_id, attempt, None, None, None))
    }
}
