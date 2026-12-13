//! Sparse rendered-text witnesses between two already captured documents.
//! A new owner is never treated as an edit of a lookalike it replaced.
use crate::capture::NodeType;
use crate::state::{DocumentState, DomNode};
use serde::Serialize;

const PREVIEW: usize = 160;
const LIMIT: usize = 4;

/// Observed text after the action, not an assertion about its cause.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ContentItem {
    kind: Kind,
    change: &'static str,
    text: String,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    prefix_omitted: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    suffix_omitted: bool,
}

// Priority under the shared delivery cap, then document order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
enum Kind {
    Alert,
    Status,
    Output,
    Row,
    Preview,
    Text,
}

fn kind(node: &DomNode) -> Option<Kind> {
    match node.attributes.get("role").map(String::as_str) {
        Some("alert") => return Some(Kind::Alert),
        Some("status") => return Some(Kind::Status),
        Some("row") => return Some(Kind::Row),
        _ => {}
    }
    if node
        .attributes
        .get("aria-live")
        .is_some_and(|s| matches!(s.as_str(), "polite" | "assertive"))
    {
        return Some(Kind::Status);
    }
    match node.node_name.to_ascii_lowercase().as_str() {
        "output" => Some(Kind::Output),
        "tr" => Some(Kind::Row),
        "pre" => Some(Kind::Preview),
        _ => None,
    }
}

fn excluded(node: &DomNode) -> bool {
    node.attributes.contains_key("hidden")
        || node
            .attributes
            .get("aria-hidden")
            .is_some_and(|s| s.eq_ignore_ascii_case("true"))
        || node
            .attributes
            .get("contenteditable")
            .is_some_and(|s| !s.eq_ignore_ascii_case("false"))
        || matches!(
            node.attributes.get("role").map(String::as_str),
            Some("textbox" | "searchbox")
        )
        || matches!(
            node.node_name.to_ascii_lowercase().as_str(),
            "input"
                | "textarea"
                | "select"
                | "option"
                | "script"
                | "style"
                | "template"
                | "noscript"
        )
        || node
            .computed_style
            .get("display")
            .is_some_and(|s| s == "none")
        || node
            .computed_style
            .get("visibility")
            .is_some_and(|s| matches!(s.as_str(), "hidden" | "collapse"))
}

#[derive(Clone, Copy, Default)]
struct Context {
    excluded: bool,
    block: Option<(usize, Kind)>,
}

// Preorder parents are always earlier in the capture. Assign each text
// leaf exactly once; projecting every ancestor would repeat whole pages.
fn blocks(doc: &DocumentState) -> Vec<Option<(Kind, String)>> {
    let mut contexts = vec![Context::default(); doc.nodes().len()];
    let mut blocks = vec![None; doc.nodes().len()];
    for (i, node) in doc.nodes().iter().enumerate() {
        let parent = doc.parents()[i].map(|p| p as usize);
        let context = parent.map_or_else(
            || Context {
                excluded: node.node_type != NodeType::Document,
                block: None,
            },
            |p| contexts[p],
        );
        if context.excluded || excluded(node) {
            contexts[i].excluded = true;
        } else if node.node_type == NodeType::Element {
            contexts[i].block = kind(node).map(|k| (i, k)).or(context.block);
        } else if node.node_type == NodeType::Text
            && let Some(parent) = parent
            && let Some(text) = node.node_value.as_deref()
        {
            let (owner, k) = context.block.unwrap_or((parent, Kind::Text));
            // A standalone newline between syntax-highlighted spans can
            // have zero width. Keep separators, never unlaid-out words.
            if text.trim().is_empty() {
                if k != Kind::Preview {
                    continue;
                }
            } else if !node.layout.is_some_and(crate::capture::Rect::has_area) {
                continue;
            }
            let (_, body) = blocks[owner].get_or_insert_with(|| (k, String::new()));
            if k == Kind::Preview {
                body.push_str(text);
                continue;
            }
            if !body.is_empty() {
                body.push(' ');
            }
            body.push_str(text.trim());
        }
    }
    blocks
}

fn preview(kind: Kind, old: Option<&str>, text: &str) -> ContentItem {
    let common = old.map_or(0, |s| {
        s.chars()
            .zip(text.chars())
            .take_while(|(a, b)| a == b)
            .count()
    });
    let start = common
        .saturating_sub(PREVIEW / 3)
        .min(text.chars().count().saturating_sub(PREVIEW));
    let mut chars = text.chars().skip(start);
    ContentItem {
        kind,
        change: if old.is_some() {
            "changed"
        } else {
            "first_observed"
        },
        text: chars.by_ref().take(PREVIEW).collect(),
        prefix_omitted: start > 0,
        suffix_omitted: chars.next().is_some(),
    }
}

/// Bounded positive observations. Omitted counts only additional candidates.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct ContentChanges {
    items: Vec<ContentItem>,
    omitted: usize,
}

impl ContentChanges {
    /// Compare only same-route, same-epoch documents. Caller checks connection,
    /// freshness, dispatch and capture gaps before supplying the pair.
    pub fn compare(&mut self, before: &DocumentState, after: &DocumentState) {
        if before.target() != after.target()
            || before.frame() != after.frame()
            || before.document_epoch() != after.document_epoch()
            || !before
                .nodes()
                .iter()
                .any(|n| n.node_type == NodeType::Document)
        {
            return;
        }
        let old = blocks(before);
        for (node, block) in after.nodes().iter().zip(blocks(after)) {
            let Some((kind, text)) = block else { continue };
            if text.trim().is_empty() {
                continue;
            }
            let previous = before
                .index_of(node.node_ref)
                .and_then(|i| old[i as usize].as_ref())
                .filter(|(k, s)| *k == kind && !s.trim().is_empty())
                .map(|(_, s)| s.as_str());
            if previous == Some(text.as_str()) {
                continue;
            }
            let pos = self.items.partition_point(|item| item.kind <= kind);
            if self.items.len() == LIMIT {
                self.omitted += 1;
                if pos == LIMIT {
                    continue;
                }
                self.items.pop();
            }
            self.items.insert(pos, preview(kind, previous, &text));
        }
    }

    /// No deliverable witness is not evidence of an unchanged page.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }
}
