//! Scoped finds are action-first. Entity labels or unrelated actions on a
//! merged entity cannot establish membership of an option.
use super::{
    ActionId, BrowserSession, FindCandidate, FindView, OptionScope, SessionError, action_view,
};

impl BrowserSession {
    pub(super) fn option_scope(&self, id: u32) -> Result<OptionScope, SessionError> {
        let record = self.observed_dom().ok_or_else(|| {
            SessionError::Expand(
                "option scope needs a fresh complete DOM; refresh and resolve the controller"
                    .into(),
            )
        })?;
        OptionScope::resolve(&record.state, &record.projection, ActionId::new(id))
            .map_err(|reason| SessionError::Expand(reason.into()))
    }

    pub(crate) fn find_options(
        &self,
        id: u32,
        name: Option<&str>,
        cap: usize,
    ) -> Result<FindView, SessionError> {
        let scope = self.option_scope(id)?;
        let record = self.ledger.current().ok_or(SessionError::NoState)?;
        let projection = &record.projection;
        let needle = name.unwrap_or_default().trim().to_lowercase();
        let mut candidates = Vec::new();
        let mut matched = 0;
        for action in &projection.actions {
            if !scope.contains(&record.state, action)
                || !action.name.to_lowercase().contains(&needle)
            {
                continue;
            }
            matched += 1;
            if candidates.len() >= cap {
                continue;
            }
            let entity = projection
                .entity(action.entity)
                .ok_or_else(|| SessionError::Expand("missing option entity".into()))?;
            let facts = if entity.node_ref == action.node_ref {
                self.entity_view(projection, entity, false)
                    .facts
                    .into_iter()
                    .filter(|(k, _)| matches!(k.as_str(), "selected" | "visibility" | "disabled"))
                    .collect()
            } else {
                serde_json::Map::new()
            };
            candidates.push(FindCandidate {
                entity: action.entity.get(),
                region: entity.region.get(),
                role: action.role.clone(),
                label: Some(action.name.clone()),
                actions: vec![action_view(action)],
                actions_omitted: 0,
                facts,
            });
        }
        Ok(FindView {
            select_arguments: super::SelectArguments::default(),
            state_id: scope.state_id.get(),
            matched,
            shown: candidates.len(),
            candidates,
            hint: format!(
                "Declared list only. Repeat controlled_by={id} on state_act with this state_id and option action_id. Verify the field after clicking."
            ),
        })
    }
}
