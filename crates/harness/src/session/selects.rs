//! One budget for whole option domains, addressed by action, never by owner.
use super::{
    ActionId, BrowserSession, ObservationRecord, ProjectedAction, ProjectionActionKind, changes,
};
use crate::surface::{ChoicePreview, ControlPreview};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};

// A ranking hint only. Selection changes alone do not change the domain.
pub(super) fn changed_domains(
    previous: Option<&ObservationRecord>,
    current: Option<&ObservationRecord>,
) -> BTreeSet<ActionId> {
    let (Some(old), Some(new)) = (previous, current) else {
        return BTreeSet::new();
    };
    if !BrowserSession::complete_dom(old)
        || !BrowserSession::complete_dom(new)
        || !changes::comparable(old, new)
    {
        return BTreeSet::new();
    }
    let is_select = |a: &&ProjectedAction| a.kind == ProjectionActionKind::Select;
    let old_by_node: BTreeMap<_, _> = old
        .projection
        .actions
        .iter()
        .filter(is_select)
        .map(|a| (a.node_ref, &a.options))
        .collect();
    new.projection
        .actions
        .iter()
        .filter(is_select)
        .filter_map(|a| {
            let before = old_by_node.get(&a.node_ref)?;
            let changed = before.len() != a.options.len()
                || before.iter().zip(&a.options).any(|(x, y)| {
                    x.value != y.value || x.label != y.label || x.disabled != y.disabled
                });
            changed.then_some(a.id)
        })
        .collect()
}

#[derive(Clone, PartialEq, Eq, Debug, Serialize)]
struct Domain {
    action_id: u32,
    operation: ProjectionActionKind,
    entity: u32,
    name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    heading: Option<String>,
    choices: Vec<ChoicePreview>,
}

/// Supplemental select previews. The enclosing view supplies the state pin.
#[derive(Clone, Default, PartialEq, Eq, Debug, Serialize)]
pub struct SelectArguments {
    items: Vec<Domain>,
    omitted: usize,
}

impl SelectArguments {
    pub(crate) fn is_empty(&self) -> bool {
        self.items.is_empty() && self.omitted == 0
    }
}

struct Budget {
    options: usize,
    bytes: usize,
}

impl Budget {
    fn take(&mut self, action: &ProjectedAction, context: usize) -> bool {
        let options = &action.options;
        if options.is_empty() || options.len() > self.options {
            return false;
        }
        let cost = context
            + options
                .iter()
                .map(|o| o.label.len() + o.value.len())
                .sum::<usize>();
        if cost > self.bytes {
            return false;
        }
        self.options -= options.len();
        self.bytes -= cost;
        true
    }
}

impl BrowserSession {
    pub(super) fn select_arguments(
        &self,
        controls: &mut [ControlPreview],
        filter: Option<&BTreeSet<u32>>,
    ) -> SelectArguments {
        let mut result = SelectArguments::default();
        let Some(record) = self.observed_dom() else {
            return result;
        };
        let mut budget = Budget {
            options: 32,
            bytes: 1024,
        };
        let roots: BTreeSet<_> = controls.iter().filter_map(|c| c.action_id).collect();
        let mut selects: Vec<_> = record
            .projection
            .actions
            .iter()
            .filter(|a| {
                a.kind == ProjectionActionKind::Select
                    && filter.is_none_or(|ids| ids.contains(&a.id.get()))
            })
            .collect();
        selects.sort_by_key(|a| {
            (
                !self.changed_domains.contains(&a.id),
                !roots.contains(&a.id.get()),
            )
        });
        for action in selects {
            let id = action.id.get();
            let Some(node) = record.state.node(action.node_ref) else {
                continue;
            };
            let control = controls.iter_mut().find(|c| c.action_id == Some(id));
            let context = if control.is_some() {
                0
            } else {
                action.name.len() + action.heading.as_ref().map_or(0, String::len)
            };
            if node.attributes.contains_key("multiple")
                || control.as_ref().is_some_and(|c| c.option_count.is_none())
                || !budget.take(action, context)
            {
                result.omitted += 1;
                continue;
            }
            let current = action.selected_label(node);
            let choices = action
                .options
                .iter()
                .map(|o| ChoicePreview {
                    label: o.label.clone(),
                    value: o.value.clone(),
                    marked_disabled: o.disabled,
                    current: o.selected && current == Some(o.label.as_str()),
                    repeated_value: action
                        .options
                        .iter()
                        .filter(|other| other.value == o.value)
                        .nth(1)
                        .is_some(),
                })
                .collect();
            if let Some(control) = control {
                control.choices = choices;
            } else {
                result.items.push(Domain {
                    action_id: id,
                    operation: action.kind,
                    entity: action.entity.get(),
                    name: action.name.clone(),
                    heading: action.heading.clone(),
                    choices,
                });
            }
        }
        result
    }
}
