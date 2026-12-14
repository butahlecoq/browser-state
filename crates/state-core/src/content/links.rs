//! Positive text evidence at the destination of a literal fragment link.
//! Never resolve by label, and never treat the excerpt as a click outcome.
use super::{Grouping, PREVIEW, blocks, excluded};
use crate::capture::NodeType;
use crate::projection::{ProjectedAction, ProjectionActionKind};
use crate::state::{DocumentState, DomNode};
use crate::tree::{NodeIndex, Topology};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, Serialize)]
struct Destination {
    action_id: u32,
    relation: &'static str,
    paragraph: String,
    truncated: bool,
}

/// One shared evidence budget across all requested entities.
#[derive(Clone, Debug, Serialize)]
pub struct LinkDestinations {
    items: Vec<Destination>,
    omitted: usize,
}

fn tag(node: &DomNode, name: &str) -> bool {
    node.node_type == NodeType::Element && node.node_name.eq_ignore_ascii_case(name)
}

fn eligible(doc: &DocumentState, index: NodeIndex) -> bool {
    let mut current = Some(index);
    while let Some(i) = current {
        let node = &doc.nodes()[i as usize];
        if node.node_type == NodeType::Document {
            return true;
        }
        if node.node_type != NodeType::Element || excluded(node) {
            return false;
        }
        current = doc.parents()[i as usize];
    }
    false
}

fn fragment(node: &DomNode) -> Option<&str> {
    if !tag(node, "a") || node.attributes.contains_key("download") {
        return None;
    }
    let id = node.attributes.get("href")?.strip_prefix('#')?;
    (!id.is_empty()
        && !id.contains('%')
        && !id.contains(":~:")
        && !id.chars().any(|c| c.is_whitespace() || c.is_control()))
    .then_some(id)
}

fn paragraph(
    doc: &DocumentState,
    tree: &dyn Topology,
    target: NodeIndex,
) -> Option<(NodeIndex, &'static str)> {
    let node = |i: NodeIndex| &doc.nodes()[i as usize];
    if tag(node(target), "dt") {
        let list = tree.parent(target)?;
        if !tag(node(list), "dl") {
            return None;
        }
        let mut next = tree
            .children(list)
            .into_iter()
            .filter(|&i| i > target && node(i).node_type == NodeType::Element);
        let definition = next.next()?;
        if tag(node(definition), "dd") && !next.next().is_some_and(|i| tag(node(i), "dd")) {
            return first_paragraph(doc, tree.descendants(definition), "definition");
        }
        return None;
    }
    let mut current = Some(target);
    while let Some(i) = current {
        if tag(node(i), "summary") {
            let details = tree.parent(i)?;
            if tag(node(details), "details")
                && tree
                    .children(details)
                    .into_iter()
                    .find(|&j| tag(node(j), "summary"))
                    == Some(i)
            {
                return first_paragraph(
                    doc,
                    tree.subtree_range(i).end..tree.subtree_range(details).end,
                    "disclosure",
                );
            }
            return None;
        }
        current = tree.parent(i);
    }
    if tag(node(target), "section") || tag(node(target), "article") {
        return first_paragraph(doc, tree.descendants(target), "section");
    }
    None
}

fn first_paragraph(
    doc: &DocumentState,
    range: std::ops::Range<NodeIndex>,
    relation: &'static str,
) -> Option<(NodeIndex, &'static str)> {
    for i in range {
        let node = &doc.nodes()[i as usize];
        if tag(node, "p") {
            return Some((i, relation));
        }
        // A nested section's description is not the parent's description.
        if [
            "section", "article", "details", "summary", "dl", "aside", "nav", "table",
        ]
        .iter()
        .any(|name| tag(node, name))
        {
            return None;
        }
    }
    None
}

/// Caller establishes DOM/layout coverage and freshness for this document.
/// Only inspect actions delivered in this read, in delivery order.
pub fn link_destinations<'a>(
    doc: &DocumentState,
    actions: impl Iterator<Item = &'a ProjectedAction>,
) -> Option<LinkDestinations> {
    let mut seen = BTreeSet::new();
    let links: Vec<_> = actions
        .filter_map(|a| {
            if a.kind != ProjectionActionKind::Click || !seen.insert(a.id) {
                return None;
            }
            let index = doc.index_of(a.node_ref)?;
            let id = fragment(doc.node(index)?)?;
            eligible(doc, index).then_some((a.id.get(), id))
        })
        .collect();
    if links.is_empty() {
        return None;
    }
    let mut ids = BTreeMap::new();
    for (i, node) in doc.nodes().iter().enumerate() {
        if tag(node, "base") && node.attributes.contains_key("href") {
            return None;
        }
        if let Some(id) = node.attributes.get("id") {
            ids.entry(id.as_str())
                .and_modify(|entry| *entry = None)
                .or_insert(Some(NodeIndex::try_from(i).ok()?));
        }
    }
    let tree = doc.topology();
    let mut text = None;
    let mut items = Vec::new();
    let mut omitted = 0;
    for (action_id, id) in links {
        let Some(&Some(target)) = ids.get(id) else {
            continue;
        };
        if !eligible(doc, target) {
            continue;
        }
        let Some((p, relation)) = paragraph(doc, &tree, target) else {
            continue;
        };
        let blocks = text.get_or_insert_with(|| blocks(doc, Grouping::Search));
        let Some((_, body)) = &blocks[p as usize] else {
            continue;
        };
        if items.len() == super::LIMIT {
            omitted += 1;
            continue;
        }
        let mut chars = body.chars();
        items.push(Destination {
            action_id,
            relation,
            paragraph: chars.by_ref().take(PREVIEW).collect(),
            truncated: chars.next().is_some(),
        });
    }
    (!items.is_empty()).then_some(LinkDestinations { items, omitted })
}
