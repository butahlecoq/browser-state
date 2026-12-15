//! A declared control relation, not evidence about the recipient of an event.
use crate::coverage::DataKind;
use crate::ids::{NodeRef, StateId};
use crate::projection::{ActionId, ProjectedAction, Projection, ProjectionActionKind};
use crate::state::{CanonicalState, DomNode};

/// One expanded combobox and the listbox it uniquely references.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OptionScope {
    /// State in which the relation was read.
    pub state_id: StateId,
    /// Original controller.
    pub field: NodeRef,
    /// Controller name, when observed.
    pub name: Option<String>,
    /// Original listbox.
    pub list: NodeRef,
    /// Single declared ID, not a selector.
    pub id: String,
}

fn attr<'a>(node: &'a DomNode, key: &str) -> Option<&'a str> {
    node.attributes.get(key).map(String::as_str)
}

impl OptionScope {
    /// Resolve within a complete document, not the delivered subset. The
    /// normal first-ID index cannot establish uniqueness.
    pub fn resolve(
        state: &CanonicalState,
        projection: &Projection,
        controller: ActionId,
    ) -> Result<Self, &'static str> {
        if projection.state_id != state.id()
            || state.scopes().is_empty()
            || !state.scopes().values().all(|scope| {
                scope
                    .kind(DataKind::Dom)
                    .is_some_and(|dom| dom.coverage.is_complete() && dom.freshness.is_observed())
            })
        {
            return Err("option scope needs a fresh complete DOM");
        }
        let action = projection
            .action(controller)
            .ok_or("unknown controller action")?;
        let field = action.node_ref;
        let input = state.node(field).ok_or("controller missing")?;
        if action.role != "combobox"
            || attr(input, "role") != Some("combobox")
            || attr(input, "aria-expanded") != Some("true")
            || attr(input, "aria-disabled") == Some("true")
            || input.attributes.contains_key("disabled")
        {
            return Err("controlled_by requires an expanded enabled ARIA combobox");
        }
        let mut ids = attr(input, "aria-controls")
            .unwrap_or_default()
            .split_ascii_whitespace();
        let id = ids.next().ok_or("controller has no declared list")?;
        if ids.next().is_some() {
            return Err("multiple controlled IDs");
        }
        let doc = state
            .document(field.target(), field.frame())
            .ok_or("controller document missing")?;
        let mut targets = doc.nodes().iter().filter(|n| attr(n, "id") == Some(id));
        let list = targets.next().ok_or("controlled ID unresolved")?;
        if targets.next().is_some() {
            return Err("duplicate controlled ID");
        }
        if attr(list, "role") != Some("listbox") {
            return Err("controlled element is not a listbox");
        }
        if attr(list, "aria-disabled") == Some("true") || list.attributes.contains_key("disabled") {
            return Err("controlled list is disabled");
        }
        if doc.nodes().iter().any(|n| {
            n.node_ref != field
                && attr(n, "aria-controls")
                    .is_some_and(|ids| ids.split_ascii_whitespace().any(|token| token == id))
        }) {
            return Err("shared controlled list");
        }
        Ok(Self {
            state_id: state.id(),
            field,
            list: list.node_ref,
            id: id.into(),
            name: (!action.name.is_empty() || action.name_provenance.is_some())
                .then(|| action.name.clone()),
        })
    }

    /// Only actual projected clicks inside the nearest declared list qualify.
    #[must_use]
    pub fn contains(&self, state: &CanonicalState, action: &ProjectedAction) -> bool {
        if state.id() != self.state_id
            || action.kind != ProjectionActionKind::Click
            || action.role != "option"
        {
            return false;
        }
        let Some(doc) = state.document(self.list.target(), self.list.frame()) else {
            return false;
        };
        let Some(mut index) = doc.index_of(action.node_ref) else {
            return false;
        };
        if doc
            .node(index)
            .is_none_or(|node| attr(node, "role") != Some("option"))
        {
            return false;
        }
        while let Some(parent) = doc.parents()[index as usize] {
            let Some(node) = doc.node(parent) else {
                return false;
            };
            if attr(node, "role") == Some("listbox") {
                return node.node_ref == self.list;
            }
            index = parent;
        }
        false
    }
}
