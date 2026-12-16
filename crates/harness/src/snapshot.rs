//! One renderer for the browse-shaped snapshot.
//!
//! Both the state snapshot and the browse-compatible surface work from the
//! same [`SnapshotView`]. This module only formats that view and mints
//! snapshot-scoped refs; it never reads the projection directly.

use std::collections::BTreeMap;

use crate::session::{ActionView, SnapshotView};

/// One browse-shaped ref: the entity and the actions it exposes.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct BrowseRef {
    /// State the ref was minted from.
    pub state_id: u64,
    /// Entity id.
    pub entity: u32,
    /// Action ids and kinds.
    pub actions: Vec<(u32, String)>,
}

/// A rendered browse snapshot.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct BrowseSnapshot {
    /// Text with `[ref=eN]` handles.
    pub lines: String,
    /// Snapshot-scoped refs.
    pub refs: BTreeMap<String, BrowseRef>,
}

/// Allocates short handles across all snapshots of a session.
#[derive(Default)]
pub struct SnapshotRenderer {
    last_ref: u64,
}

impl SnapshotRenderer {
    /// Renders a view without reissuing any previously delivered handle.
    pub fn render(&mut self, view: &SnapshotView) -> Result<BrowseSnapshot, String> {
        let mut refs = BTreeMap::new();
        let mut lines = vec![format!("# {} — {}", view.title, view.url)];
        for entity in &view.entities {
            let label = entity.label.clone().unwrap_or_default();
            let actions = entity
                .actions
                .iter()
                .filter_map(|id| {
                    view.actions
                        .iter()
                        .find(|action: &&ActionView| action.id == *id)
                        .map(|action| (action.id, action.kind.clone()))
                })
                .collect::<Vec<_>>();
            if actions.is_empty() {
                if !label.is_empty() {
                    lines.push(format!("- {} \"{}\"", entity.role, label));
                }
                continue;
            }
            self.last_ref = self
                .last_ref
                .checked_add(1)
                .ok_or("browse ref space exhausted")?;
            let reference = format!("e{}", self.last_ref);
            refs.insert(
                reference.clone(),
                BrowseRef {
                    state_id: view.state_id,
                    entity: entity.id,
                    actions,
                },
            );
            lines.push(format!(
                "- {} \"{}\" [ref={}]",
                entity.role, label, reference
            ));
        }
        Ok(BrowseSnapshot {
            lines: lines.join("\n"),
            refs,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::EntitySummary;

    fn view() -> SnapshotView {
        SnapshotView {
            select_arguments: crate::session::SelectArguments::default(),
            control_groups: crate::surface::ControlGroups::default(),
            state_id: 7,
            observation_id: 8,
            url: "https://example.test/".to_owned(),
            title: "Example".to_owned(),
            regions: Vec::new(),
            entities: vec![
                EntitySummary {
                    id: 1,
                    region: 0,
                    role: "textbox".to_owned(),
                    label: Some("Name".to_owned()),
                    actions: vec![10],
                    actions_omitted: 0,
                },
                EntitySummary {
                    id: 2,
                    region: 0,
                    role: "heading".to_owned(),
                    label: Some("Title".to_owned()),
                    actions: Vec::new(),
                    actions_omitted: 0,
                },
            ],
            actions: vec![ActionView {
                id: 10,
                same_target_as: None,
                readonly_value_match: false,
                entity: 1,
                kind: "fill".to_owned(),
                requires: Some("value"),
                role: "textbox".to_owned(),
                name: "Name".to_owned(),
                heading: None,
            }],
            actions_omitted: 0,
            entities_omitted: 0,
            hint: String::new(),
            global: Vec::new(),
            issues: Vec::new(),
            dirty_scopes: Vec::new(),
            navigation_error: None,
        }
    }

    #[test]
    fn one_ref_is_minted_per_actionable_entity() {
        let rendered = SnapshotRenderer::default().render(&view()).expect("render");
        assert!(rendered.lines.contains("textbox \"Name\" [ref=e1]"));
        assert!(rendered.lines.contains("heading \"Title\""));
        let reference = rendered.refs.get("e1").expect("ref");
        assert_eq!(reference.state_id, 7);
        assert_eq!(reference.entity, 1);
        assert_eq!(reference.actions, vec![(10, "fill".to_owned())]);
        assert!(!rendered.refs.values().any(|entry| entry.entity == 2));
    }
}
