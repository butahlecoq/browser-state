//! A heading is an orientation hint, not a computed name or identity key.
use super::{
    DocumentState, NodeIndex, NodeType, ProjectedAction, Topology, hidden_by_self_or_ancestor,
    is_heading, is_section_root, normalize, truncate,
};
use std::collections::BTreeMap;

const LIMIT: usize = 64;

pub(super) fn annotate(
    document: &DocumentState,
    tree: &dyn Topology,
    actions: &mut [ProjectedAction],
) {
    let mut groups = BTreeMap::new();
    for (index, action) in actions.iter().enumerate() {
        if !action.name.is_empty() {
            groups
                .entry((
                    action.kind.as_str(),
                    action.role.as_str(),
                    action.name.as_str(),
                ))
                .or_insert_with(Vec::new)
                .push(index);
        }
    }
    let repeated: Vec<_> = groups
        .into_values()
        .filter(|group| group.len() > 1)
        .flatten()
        .collect();
    if repeated.is_empty() {
        return;
    }
    let headings = heading_index(document);
    let mut labels = BTreeMap::new();
    for index in repeated {
        let action = &mut actions[index];
        let Some(heading) = document
            .index_of(action.node_ref)
            .and_then(|i| headings[i as usize])
        else {
            continue;
        };
        let label = labels
            .entry(heading)
            .or_insert_with(|| visible_text(document, tree, heading));
        if let Some(text) = label
            && text != &action.name
        {
            action.heading = Some(text.clone());
        }
    }
}

// Each heading labels only its next element sibling's subtree. A legend
// instead names its fieldset. Never scan backwards through unrelated panels.
fn heading_index(document: &DocumentState) -> Vec<Option<NodeIndex>> {
    let nodes = document.nodes();
    let mut headings = vec![None; nodes.len()];
    let mut pending = vec![None; nodes.len()];
    for (i, node) in nodes.iter().enumerate() {
        let Some(parent) = document.parents()[i].map(|p| p as usize) else {
            continue;
        };
        if node.node_type == NodeType::Comment
            || (node.node_type == NodeType::Text
                && node
                    .node_value
                    .as_deref()
                    .is_some_and(|s| s.trim().is_empty()))
        {
            continue;
        }
        let previous = pending[parent].take();
        let index = NodeIndex::try_from(i).expect("document node index fits u32");
        if is_heading(node) {
            pending[parent] = Some(index);
        } else if node.node_name.eq_ignore_ascii_case("legend")
            && nodes[parent].node_name.eq_ignore_ascii_case("fieldset")
        {
            headings[parent] = Some(index);
        } else if is_section_root(node)
            || matches!(
                node.node_name.to_ascii_lowercase().as_str(),
                "form" | "fieldset" | "dialog" | "nav" | "aside" | "main"
            )
        {
            headings[i] = previous;
        } else {
            headings[i] = previous.or(headings[parent]);
        }
    }
    headings
}

fn visible_text(document: &DocumentState, tree: &dyn Topology, root: NodeIndex) -> Option<String> {
    let mut text = String::new();
    for i in tree.subtree_range(root) {
        let node = document.node(i)?;
        if node.node_type != NodeType::Text
            || node.layout.is_none()
            || hidden_by_self_or_ancestor(document, tree, i)
        {
            continue;
        }
        let part = normalize(node.node_value.as_deref()?);
        if part.is_empty() {
            continue;
        }
        if !text.is_empty() {
            text.push(' ');
        }
        text.push_str(&part);
        if text.chars().count() > LIMIT {
            break;
        }
    }
    (!text.is_empty()).then(|| truncate(text, LIMIT))
}
