//! One search model for entities and actions.
//!
//! `state_find`, `state_entities`, and `state_expand` all use this module, so a
//! query has one field set, one bound, and one ranking. Scopes decide whether
//! the query is a target search (label/action/text context) or a text search
//! (all bounded facts).

use crate::delivery::searchable_fact;
use crate::projection::{Entity, ProjectedAction};

/// Longest field considered when matching a free-text query.
///
/// Aggregate entities carry the whole page as one label or text fact. Searching
/// such a field would make every descendant action match every query.
pub const MAX_QUERY_FIELD_CHARS: usize = 400;

/// Which fields a query may match.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SearchScope {
    /// Target resolution: label, action name, role, region, text/context.
    Target,
    /// Text discovery: label, role, region, and every bounded fact.
    Text,
}

/// The field that produced a hit.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SearchField {
    /// Entity label.
    Label,
    /// Action accessible name.
    ActionName,
    /// Region name.
    Region,
    /// Role.
    Role,
    /// `text` fact.
    Text,
    /// `context` fact.
    Context,
    /// `definition` fact.
    Definition,
    /// Any other searchable fact.
    Fact,
}

/// A ranked hit.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct SearchHit {
    /// Lower is better.
    pub score: u8,
    /// Field that matched.
    pub field: SearchField,
}

/// A normalized non-empty query.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct SearchQuery {
    needle: String,
}

impl SearchQuery {
    /// Returns `None` for an empty or whitespace-only query.
    #[must_use]
    pub fn new(text: &str) -> Option<Self> {
        let needle = text.trim().to_lowercase();
        (!needle.is_empty()).then_some(Self { needle })
    }

    /// Normalized needle.
    #[must_use]
    pub fn needle(&self) -> &str {
        &self.needle
    }

    /// Matches the same bounded structural hint on every search surface.
    #[must_use]
    pub fn matches_heading(&self, action: &ProjectedAction) -> bool {
        action
            .heading
            .as_deref()
            .is_some_and(|text| contains(text, self.needle()))
    }
}

/// Searches one entity in the chosen scope.
#[must_use]
pub fn search_entity(
    entity: &Entity,
    region_name: Option<&str>,
    query: &SearchQuery,
    scope: SearchScope,
) -> Option<SearchHit> {
    let mut best: Option<SearchHit> = None;
    consider(
        &mut best,
        entity.label.as_deref().and_then(|label| {
            ranked(label, query.needle(), 0, 1, 2).map(|score| (score, SearchField::Label))
        }),
    );
    if let Some(region) = region_name {
        consider(
            &mut best,
            contains(region, query.needle()).then_some((6, SearchField::Region)),
        );
    }
    consider(
        &mut best,
        contains(&entity.role, query.needle()).then_some((6, SearchField::Role)),
    );
    for (name, fact) in &entity.facts {
        let allowed = match scope {
            SearchScope::Target => matches!(name.as_str(), "text" | "context" | "definition"),
            SearchScope::Text => true,
        };
        if !allowed {
            continue;
        }
        let Some(text) = searchable_fact(&fact.value) else {
            continue;
        };
        if !bounded(&text) {
            continue;
        }
        let field = match name.as_str() {
            "text" => SearchField::Text,
            "context" => SearchField::Context,
            "definition" => SearchField::Definition,
            _ => SearchField::Fact,
        };
        consider(
            &mut best,
            contains(&text, query.needle()).then_some((6, field)),
        );
    }
    best
}

/// Searches one action, including its owning entity.
#[must_use]
pub fn search_action(
    action: &ProjectedAction,
    entity: Option<&Entity>,
    region_name: Option<&str>,
    query: &SearchQuery,
    scope: SearchScope,
) -> Option<SearchHit> {
    let mut best = entity.and_then(|entity| search_entity(entity, region_name, query, scope));
    if query.matches_heading(action) {
        consider(&mut best, Some((6, SearchField::Context)));
    }
    consider(
        &mut best,
        ranked(&action.name, query.needle(), 3, 4, 5).map(|score| (score, SearchField::ActionName)),
    );
    consider(
        &mut best,
        contains(&action.role, query.needle()).then_some((6, SearchField::Role)),
    );
    consider(
        &mut best,
        contains(action.kind.as_str(), query.needle()).then_some((6, SearchField::Role)),
    );
    best
}

fn consider(best: &mut Option<SearchHit>, hit: Option<(u8, SearchField)>) {
    if let Some((score, field)) = hit
        && best.is_none_or(|current| score < current.score)
    {
        *best = Some(SearchHit { score, field });
    }
}

fn ranked(value: &str, needle: &str, exact: u8, prefix: u8, contains_score: u8) -> Option<u8> {
    if !bounded(value) {
        return None;
    }
    let value = value.to_lowercase();
    if value == needle {
        Some(exact)
    } else if value.starts_with(needle) {
        Some(prefix)
    } else if value.contains(needle) {
        Some(contains_score)
    } else {
        None
    }
}

fn contains(value: &str, needle: &str) -> bool {
    bounded(value) && value.to_lowercase().contains(needle)
}

fn bounded(value: &str) -> bool {
    value.chars().count() <= MAX_QUERY_FIELD_CHARS
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;
    use crate::projection::{Fact, FactValue, Provenance};

    fn entity(id: u32, label: &str, facts: &[(&str, &str)]) -> Entity {
        Entity {
            id: crate::projection::EntityId::new(id),
            region: crate::projection::RegionId::new(1),
            node_ref: crate::ids::NodeRef::new(
                crate::ids::TargetId::new(1),
                crate::ids::FrameId::new(1),
                crate::ids::DocumentEpoch::new(1),
                1,
            ),
            label: Some(label.to_owned()),
            role: "button".to_owned(),
            facts: facts
                .iter()
                .map(|(name, value)| {
                    (
                        (*name).to_owned(),
                        Fact {
                            value: FactValue::Text((*value).to_owned()),
                            provenance: Provenance::Text,
                        },
                    )
                })
                .collect::<BTreeMap<_, _>>(),
            actions: Vec::new(),
        }
    }

    #[test]
    fn label_ranking_beats_action_and_fact_matches() {
        let query = SearchQuery::new("save").expect("query");
        let hit = search_entity(&entity(1, "Save", &[]), None, &query, SearchScope::Target)
            .expect("label");
        assert_eq!(
            hit,
            SearchHit {
                score: 0,
                field: SearchField::Label
            }
        );
    }

    #[test]
    fn target_scope_ignores_unrelated_facts_but_text_scope_does_not() {
        let query = SearchQuery::new("hidden detail").expect("query");
        let entity = entity(1, "Other", &[("note", "hidden detail")]);
        assert!(search_entity(&entity, None, &query, SearchScope::Target).is_none());
        assert_eq!(
            search_entity(&entity, None, &query, SearchScope::Text),
            Some(SearchHit {
                score: 6,
                field: SearchField::Fact
            })
        );
    }

    #[test]
    fn unbounded_fields_are_not_searchable() {
        let query = SearchQuery::new("page").expect("query");
        let long = "page".repeat(MAX_QUERY_FIELD_CHARS);
        let entity = entity(1, "Other", &[("text", &long)]);
        assert!(search_entity(&entity, None, &query, SearchScope::Text).is_none());
    }

    #[test]
    fn region_and_role_matches_rank_below_label() {
        let query = SearchQuery::new("login").expect("query");
        let hit = search_entity(
            &entity(1, "Other", &[]),
            Some("Login"),
            &query,
            SearchScope::Target,
        )
        .expect("region");
        assert_eq!(hit.score, 6);
        assert_eq!(hit.field, SearchField::Region);
    }
}
