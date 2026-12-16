//! Scoped finds are action-first. Entity labels or unrelated actions on a
//! merged entity cannot establish membership of an option.
use super::{
    ActionId, BrowserSession, FindCandidate, FindView, OptionScope, SessionError, action_view,
};

impl BrowserSession {
    pub(crate) fn find_children(
        &self,
        label: &str,
        region: Option<u32>,
        cap: usize,
    ) -> Result<serde_json::Value, SessionError> {
        let record = self
            .observed_dom()
            .ok_or_else(|| SessionError::Expand("child_label needs fresh complete DOM".into()))?;
        if label.trim().is_empty() || label.len() > 400 {
            return Err(SessionError::Expand(
                "child_label must be nonempty and at most 400 bytes".into(),
            ));
        }
        let p = &record.projection;
        let mut matches = state_core::projection::child_addresses(&record.state, p, label);
        if let Some(region) = region {
            matches.retain(|a| {
                p.action(a.action)
                    .and_then(|a| p.entity(a.entity))
                    .is_some_and(|e| e.region.get() == region)
            });
        }
        let mut candidates = Vec::new();
        for a in matches.iter().take(cap) {
            let parent = p
                .action(a.action)
                .ok_or(SessionError::UnknownAction(a.action.get()))?;
            candidates.push(serde_json::json!({
                "action_id":a.action.get(), "entity":parent.entity.get(),
                "child_label":a.label, "text":a.text,
                "parent_name":parent.name.chars().take(100).collect::<String>(),
                "heading":parent.heading.as_deref().map(|h|h.chars().take(100).collect::<String>()),
                "aria_current":a.current.as_deref().map(|v|v.chars().take(32).collect::<String>())
            }));
        }
        Ok(serde_json::json!({
            "state_id":p.state_id.get(),"matched":matches.len(),"shown":candidates.len(),"candidates":candidates,
            "hint":"Pointer addresses only. Use the candidate's child_label and parent action_id with state_id on state_act. Check the result."
        }))
    }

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
        super::find::mark_aliases(projection, &mut candidates);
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
