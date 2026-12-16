//! Resolve matching actions before the entity delivery cap. Keep an entity
//! context hit (e.g. a date on a row) distinct from a direct control hit.
use super::{
    ActionId, ActionView, CanonicalState, FindCandidate, MAX_ENTITY_ACTIONS, ProjectedAction,
    Projection, ProjectionActionKind, SearchQuery, SearchScope, action_view, entity_actions,
    search_entity,
};
use state_core::projection::Entity;
use state_core::search::{MAX_QUERY_FIELD_CHARS, search_action};
use std::collections::HashMap;

pub(super) struct Filter<'a> {
    pub role: Option<&'a str>,
    pub kind: Option<&'a str>,
    pub query: Option<&'a SearchQuery>,
    pub state: Option<&'a CanonicalState>,
}

pub(super) struct Hit<'a> {
    pub score: (bool, u8),
    actions: Vec<(u8, &'a ProjectedAction, bool)>,
}

impl Filter<'_> {
    fn readonly_match(&self, action: &ProjectedAction, query: &SearchQuery) -> bool {
        if action.kind != ProjectionActionKind::Click {
            return false;
        }
        let Some(node) = self.state.and_then(|s| s.node(action.node_ref)) else {
            return false;
        };
        node.node_name.eq_ignore_ascii_case("input")
            && node.attributes.contains_key("readonly")
            && node
                .attributes
                .get("type")
                .is_none_or(|t| t.eq_ignore_ascii_case("text"))
            && node.current_value.as_deref().is_some_and(|v| {
                v.chars().count() <= MAX_QUERY_FIELD_CHARS
                    && v.trim().to_lowercase() == query.needle()
            })
    }

    pub fn search<'a>(
        &self,
        projection: &'a Projection,
        entity: &'a Entity,
        direct_role: bool,
    ) -> Option<Hit<'a>> {
        let context = self
            .query
            .map_or(Some(u8::from(entity.actions.is_empty())), |q| {
                search_entity(entity, None, q, SearchScope::Target).map(|h| h.score)
            });
        let mut actions = Vec::new();
        let mut fallback = Vec::new();
        for a in entity_actions(projection, entity) {
            if self.kind.is_some_and(|k| a.kind.as_str() != k)
                || ((!direct_role || self.kind.is_some())
                    && self
                        .role
                        .is_some_and(|role| !a.role.eq_ignore_ascii_case(role)))
            {
                continue;
            }
            let (score, value) = match self.query {
                None => (0, false),
                Some(q) if self.readonly_match(a, q) => (0, true),
                Some(q) => {
                    let hit = search_action(a, None, None, q, SearchScope::Target);
                    if let Some(hit) = hit {
                        (hit.score, false)
                    } else {
                        if context.is_some()
                            && (self.role.is_none() || self.kind.is_none())
                            && fallback.len() < MAX_ENTITY_ACTIONS
                        {
                            fallback.push((0, a, false));
                        }
                        continue;
                    }
                }
            };
            actions.push((score, a, value));
        }
        if actions.is_empty() {
            if fallback.is_empty() && (self.kind.is_some() || (self.role.is_some() && !direct_role))
            {
                return None;
            }
            return Some(Hit {
                score: (true, context?),
                actions: fallback,
            });
        }
        actions.sort_by_key(|a| a.0);
        Some(Hit {
            score: (false, actions[0].0),
            actions,
        })
    }
}

impl Hit<'_> {
    pub fn deliver(self) -> Vec<ActionView> {
        self.actions
            .into_iter()
            .take(MAX_ENTITY_ACTIONS)
            .map(|(_, action, value)| {
                let mut a = action_view(action);
                a.readonly_value_match = value;
                a
            })
            .collect()
    }
}

pub(super) fn mark_aliases(projection: &Projection, candidates: &mut [FindCandidate]) {
    let mut first = HashMap::new();
    for action in candidates.iter_mut().flat_map(|c| &mut c.actions) {
        let id = ActionId::new(action.id);
        let Some(a) = projection
            .actions
            .get(action.id as usize)
            .filter(|a| a.id == id)
            .or_else(|| projection.action(id))
        else {
            continue;
        };
        let id = first.entry((a.node_ref, a.kind)).or_insert(action.id);
        if *id != action.id {
            action.same_target_as = Some(*id);
        }
    }
}
