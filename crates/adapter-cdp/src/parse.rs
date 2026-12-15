//! Parsing for raw `DOMSnapshot` and `Accessibility` payloads.
//!
//! These helpers keep CDP's flat, string-indexed tables out of the adapter
//! state machine. They return state-core capture records and never observe the
//! browser themselves.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use serde_json::Value;
use state_core::capture::{AxNodeCapture, DocumentCapture, DomNodeCapture, NodeType, Rect};
use state_core::ids::TargetId;

/// One document extracted from a `DOMSnapshot.captureSnapshot` result.
#[derive(Debug)]
pub(crate) struct ParsedDocument {
    /// CDP frame id from the document snapshot.
    pub(crate) cdp_frame_id: String,
    /// Document URL.
    pub(crate) url: String,
    pub(crate) base_url: Option<String>,
    /// Document title.
    pub(crate) title: String,
    /// Parsed DOM nodes in snapshot order.
    pub(crate) nodes: Vec<DomNodeCapture>,
}

/// Parses the flat tables of a `DOMSnapshot.captureSnapshot` result.
pub(crate) fn parse_snapshot(
    value: &Value,
    computed_styles: &[String],
) -> Result<Vec<ParsedDocument>, String> {
    let strings = value
        .get("strings")
        .and_then(Value::as_array)
        .ok_or_else(|| "snapshot has no strings table".to_owned())?;
    let documents = value
        .get("documents")
        .and_then(Value::as_array)
        .ok_or_else(|| "snapshot has no documents table".to_owned())?;

    let mut parsed = Vec::with_capacity(documents.len());
    for document in documents {
        parsed.push(parse_document(document, strings, computed_styles)?);
    }
    Ok(parsed)
}

fn parse_document(
    document: &Value,
    strings: &[Value],
    computed_styles: &[String],
) -> Result<ParsedDocument, String> {
    let cdp_frame_id = string_at(strings, integer(document, "frameId"))
        .ok_or_else(|| "document snapshot has no usable frameId".to_owned())?;
    let url = string_at(strings, integer(document, "documentURL")).unwrap_or_default();
    let title = string_at(strings, integer(document, "title")).unwrap_or_default();

    let nodes = document
        .get("nodes")
        .ok_or_else(|| "document snapshot has no node table".to_owned())?;
    let parent_index = column(nodes, "parentIndex");
    let node_type = column(nodes, "nodeType");
    let node_name = column(nodes, "nodeName");
    let node_value = column(nodes, "nodeValue");
    let backend_node_id = column(nodes, "backendNodeId");
    let attributes = column(nodes, "attributes");
    let clickable = nodes
        .get("isClickable")
        .and_then(|value| value.get("index"))
        .and_then(Value::as_array)
        .map(|indices| {
            indices
                .iter()
                .filter_map(Value::as_u64)
                .collect::<BTreeSet<_>>()
        });

    let count = node_type
        .len()
        .max(node_name.len())
        .max(backend_node_id.len())
        .max(parent_index.len());
    if count == 0 {
        return Err("document snapshot has no nodes".to_owned());
    }

    let mut parsed_nodes = Vec::with_capacity(count);
    for index in 0..count {
        let backend = backend_node_id
            .get(index)
            .map(table_index)
            .ok_or_else(|| format!("node {index} has no backendNodeId"))?;
        let backend_node_id = u64::try_from(backend)
            .map_err(|_| format!("node {index} has a negative backendNodeId"))?;
        parsed_nodes.push(DomNodeCapture {
            backend_node_id,
            parent: parent_index
                .get(index)
                .map(table_index)
                .and_then(|raw| u32::try_from(raw).ok()),
            node_type: node_kind(node_type.get(index).map_or(0, table_index)),
            node_name: string_at(strings, node_name.get(index).map(table_index))
                .unwrap_or_else(|| "#unknown".to_owned()),
            node_value: string_at(strings, node_value.get(index).map(table_index)),
            current_value: None,
            selected_option: None,
            attributes: parse_attributes(attributes.get(index), strings),
            ax_node_id: None,
            layout: None,
            computed_style: BTreeMap::new(),
            click_listener: clickable
                .as_ref()
                .map(|indices| indices.contains(&(index as u64))),
        });
    }

    if let Some(layout) = document.get("layout") {
        capture_layout(layout, strings, computed_styles, &mut parsed_nodes);
    }
    capture_values(nodes, strings, &mut parsed_nodes);
    capture_selections(nodes, &mut parsed_nodes);
    Ok(ParsedDocument {
        cdp_frame_id,
        base_url: string_at(strings, integer(document, "baseURL")),
        url,
        title,
        nodes: parsed_nodes,
    })
}

fn capture_values(table: &Value, strings: &[Value], nodes: &mut [DomNodeCapture]) {
    for (column, tag) in [("inputValue", "INPUT"), ("textValue", "TEXTAREA")] {
        let (Some(indices), Some(values)) = (
            table[column]["index"].as_array(),
            table[column]["value"].as_array(),
        ) else {
            continue;
        };
        if indices.len() != values.len() {
            continue;
        }
        for (index, value) in indices.iter().zip(values) {
            let Some(node) = index
                .as_u64()
                .and_then(|i| usize::try_from(i).ok())
                .and_then(|i| nodes.get_mut(i))
            else {
                continue;
            };
            if !node.node_name.eq_ignore_ascii_case(tag) || withheld(&node.attributes) {
                continue;
            }
            // Chromium emits an explicit -1 for an empty property. An absent row is unknown.
            node.current_value = match value.as_i64() {
                Some(-1) => Some(String::new()),
                other => string_at(strings, other),
            };
        }
    }
}

// DOMSnapshot's sparse optionSelected column reports live selectedness,
// unlike the selected attribute, which only sets the default. Only an
// explicit option value under one single-select supplies a scalar here.
fn capture_selections(table: &Value, nodes: &mut [DomNodeCapture]) {
    let Some(indices) = table["optionSelected"]["index"].as_array() else {
        return;
    };
    let mut selections = BTreeMap::new();
    for raw in indices {
        let Some(index) = raw.as_u64().and_then(|n| usize::try_from(n).ok()) else {
            return;
        };
        let Some(option) = nodes
            .get(index)
            .filter(|n| n.node_name.eq_ignore_ascii_case("OPTION"))
        else {
            return;
        };
        let Some(mut parent) = option.parent.map(|p| p as usize).filter(|p| *p < index) else {
            continue;
        };
        if nodes[parent].node_name.eq_ignore_ascii_case("OPTGROUP") {
            let Some(owner) = nodes[parent]
                .parent
                .map(|p| p as usize)
                .filter(|p| *p < parent)
            else {
                continue;
            };
            parent = owner;
        }
        let owner = &nodes[parent];
        if !owner.node_name.eq_ignore_ascii_case("SELECT")
            || owner.attributes.contains_key("multiple")
            || withheld(&owner.attributes)
        {
            continue;
        }
        selections
            .entry(parent)
            .and_modify(|entry| *entry = None)
            .or_insert(Some(index));
    }
    for (parent, index) in selections {
        if let Some(index) = index {
            nodes[parent].selected_option = Some(nodes[index].backend_node_id);
            nodes[parent].current_value = nodes[index].attributes.get("value").cloned();
        }
    }
}

fn withheld(attrs: &BTreeMap<String, String>) -> bool {
    attrs.get("type").is_some_and(|kind| {
        ["password", "hidden", "file"]
            .iter()
            .any(|ty| kind.eq_ignore_ascii_case(ty))
    }) || attrs.get("autocomplete").is_some_and(|tokens| {
        tokens.split_ascii_whitespace().any(|token| {
            let token = token.to_ascii_lowercase();
            token.starts_with("cc-")
                || matches!(
                    token.as_str(),
                    "current-password" | "new-password" | "one-time-code"
                )
        })
    })
}

/// Parses the accessibility forest and optionally trims it to `max_depth`.
pub(crate) fn parse_ax(
    value: &Value,
    max_depth: Option<u32>,
) -> Result<Vec<AxNodeCapture>, String> {
    let nodes = value
        .get("nodes")
        .and_then(Value::as_array)
        .ok_or_else(|| "AX result has no nodes".to_owned())?;

    let mut parsed = Vec::with_capacity(nodes.len());
    for node in nodes {
        let ax_id = node
            .get("nodeId")
            .and_then(Value::as_str)
            .ok_or_else(|| "AX node has no nodeId".to_owned())?
            .to_owned();
        parsed.push(AxNodeCapture {
            target: None,
            frame: None,
            ax_id,
            parent_id: node
                .get("parentId")
                .and_then(Value::as_str)
                .map(ToOwned::to_owned),
            ignored: node
                .get("ignored")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            role: ax_value(node.get("role")),
            name: ax_value(node.get("name")),
            description: ax_value(node.get("description")),
            backend_node_id: node
                .get("backendDOMNodeId")
                .and_then(Value::as_u64)
                .filter(|id| *id != 0),
            properties: ax_properties(node.get("properties")),
        });
    }

    if let Some(max_depth) = max_depth {
        parsed = trim_ax_depth(parsed, max_depth);
    }
    Ok(parsed)
}

/// Drops repeated AX ids, keeping the first occurrence.
///
/// Chromium can return the same AX id more than once in one tree, especially
/// for generated or ignored nodes. The builder requires unique ids per
/// `(target, frame, ax_id)`, so the adapter records the gap here instead of
/// handing the builder an invalid forest.
/// Drops repeated accessibility node ids, keeping the first occurrence.
///
/// The live sample that prompted this rule duplicated backend-less text nodes
/// only: actions resolve through backend ids, so dropping the later copy cannot
/// move an action to a different element. If a future capture duplicates an
/// actionable node, this rule must be revisited (prefer a visible or
/// hit-testable copy) rather than assumed correct.
pub(crate) fn dedup_ax(nodes: Vec<AxNodeCapture>) -> (Vec<AxNodeCapture>, usize) {
    let mut seen = BTreeSet::new();
    let mut unique = Vec::with_capacity(nodes.len());
    let mut dropped = 0_usize;
    for node in nodes {
        if seen.insert((node.target, node.frame, node.ax_id.clone())) {
            unique.push(node);
        } else {
            dropped = dropped.saturating_add(1);
        }
    }
    (unique, dropped)
}

/// Links DOM nodes to AX nodes by backend id, preferring non-ignored AX nodes.
///
/// AX ids and backend ids are scoped to a target, so the mapping is applied per
/// target rather than globally.
pub(crate) fn link_ax(
    documents: &mut [DocumentCapture],
    ax_by_target: &BTreeMap<TargetId, Vec<AxNodeCapture>>,
) {
    for (target, ax) in ax_by_target {
        let mut by_backend: HashMap<u64, (&str, bool)> = HashMap::new();
        for node in ax {
            let Some(backend) = node.backend_node_id else {
                continue;
            };
            let entry = by_backend
                .entry(backend)
                .or_insert((node.ax_id.as_str(), node.ignored));
            if entry.1 && !node.ignored {
                *entry = (node.ax_id.as_str(), false);
            }
        }

        for document in documents
            .iter_mut()
            .filter(|document| document.target == *target)
        {
            for node in &mut document.nodes {
                if let Some((ax_id, _)) = by_backend.get(&node.backend_node_id) {
                    node.ax_node_id = Some((*ax_id).to_owned());
                }
            }
        }
    }
}

/// AX parent references that point outside the captured forest.
pub(crate) fn missing_ax_parents(ax: &[AxNodeCapture]) -> usize {
    let ids = ax
        .iter()
        .map(|node| node.ax_id.as_str())
        .collect::<BTreeSet<_>>();
    ax.iter()
        .filter(|node| {
            node.parent_id
                .as_deref()
                .is_some_and(|parent| !ids.contains(parent))
        })
        .count()
}

fn capture_layout(
    layout: &Value,
    strings: &[Value],
    computed_styles: &[String],
    nodes: &mut [DomNodeCapture],
) {
    let node_index = column(layout, "nodeIndex");
    let bounds = column(layout, "bounds");
    let styles = column(layout, "styles");

    for (position, raw_node) in node_index.iter().enumerate() {
        let Ok(index) = usize::try_from(table_index(raw_node)) else {
            continue;
        };
        let Some(node) = nodes.get_mut(index) else {
            continue;
        };
        // A node may have several layout rows. Last valid row wins per column.
        if let Some(rect) = bounds.get(position).and_then(rect_from_value) {
            node.layout = Some(rect);
        }
        if let Some(inner) = styles.get(position).and_then(Value::as_array) {
            node.computed_style.clear();
            for (name, raw_index) in computed_styles.iter().zip(inner) {
                if let Some(value) = string_at(strings, raw_index.as_i64()) {
                    node.computed_style.insert(name.clone(), value);
                }
            }
        }
    }
}

fn rect_from_value(value: &Value) -> Option<Rect> {
    let entries = value.as_array()?;
    if entries.len() < 4 {
        return None;
    }
    Some(Rect {
        x: entries.first()?.as_f64()?,
        y: entries.get(1)?.as_f64()?,
        width: entries.get(2)?.as_f64()?,
        height: entries.get(3)?.as_f64()?,
    })
}

fn parse_attributes(indices: Option<&Value>, strings: &[Value]) -> BTreeMap<String, String> {
    let mut attributes = BTreeMap::new();
    let Some(indices) = indices.and_then(Value::as_array) else {
        return attributes;
    };
    let mut iter = indices.iter().map(table_index);
    while let (Some(name), Some(value)) = (iter.next(), iter.next()) {
        let Some(name) = string_at(strings, Some(name)) else {
            continue;
        };
        // DOMSnapshot encodes an empty attribute value, which is how every
        // boolean attribute is serialized (`readonly`, `disabled`, `hidden`),
        // as index -1 instead of a string index.
        let value = if value < 0 {
            Some(String::new())
        } else {
            string_at(strings, Some(value))
        };
        if let Some(value) = value {
            attributes.insert(name, value);
        }
    }
    attributes
}

fn node_kind(raw: i64) -> NodeType {
    match raw {
        9 => NodeType::Document,
        1 => NodeType::Element,
        3 => NodeType::Text,
        8 => NodeType::Comment,
        _ => NodeType::Other,
    }
}

fn string_at(strings: &[Value], index: Option<i64>) -> Option<String> {
    let index = usize::try_from(index?).ok()?;
    Some(strings.get(index)?.as_str().unwrap_or_default().to_owned())
}

fn integer(object: &Value, key: &str) -> Option<i64> {
    object.get(key).and_then(Value::as_i64)
}

fn column<'a>(table: &'a Value, key: &str) -> &'a [Value] {
    table
        .get(key)
        .and_then(Value::as_array)
        .map_or(&[], Vec::as_slice)
}

fn table_index(value: &Value) -> i64 {
    value.as_i64().unwrap_or(-1)
}

fn ax_value(value: Option<&Value>) -> Option<String> {
    let value = value?.get("value")?;
    match value {
        Value::Null => None,
        Value::String(text) => Some(text.clone()),
        other => Some(other.to_string()),
    }
}

fn ax_properties(value: Option<&Value>) -> BTreeMap<String, String> {
    let mut properties = BTreeMap::new();
    let Some(entries) = value.and_then(Value::as_array) else {
        return properties;
    };
    for entry in entries {
        let Some(name) = entry.get("name").and_then(Value::as_str) else {
            continue;
        };
        if let Some(rendered) = ax_value(entry.get("value")) {
            properties.insert(name.to_owned(), rendered);
        }
    }
    properties
}

fn trim_ax_depth(nodes: Vec<AxNodeCapture>, max_depth: u32) -> Vec<AxNodeCapture> {
    let index = nodes
        .iter()
        .enumerate()
        .map(|(position, node)| (node.ax_id.as_str(), position))
        .collect::<HashMap<_, _>>();

    let mut keep = BTreeSet::new();
    for node in &nodes {
        let mut depth = 0_u32;
        let mut current = node;
        let mut steps = 0_usize;
        while let Some(parent) = current.parent_id.as_deref() {
            let Some(position) = index.get(parent) else {
                break;
            };
            let Some(parent_node) = nodes.get(*position) else {
                break;
            };
            depth = depth.saturating_add(1);
            steps += 1;
            if steps > nodes.len() {
                break;
            }
            current = parent_node;
        }
        if depth <= max_depth {
            keep.insert(node.ax_id.clone());
        }
    }

    nodes
        .into_iter()
        .filter(|node| keep.contains(&node.ax_id))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    #[ignore = "operator benchmark: set DOM_SNAPSHOT to a local captureSnapshot result"]
    fn time_snapshot_decode() {
        use std::hash::{DefaultHasher, Hash, Hasher};
        use std::time::Instant;

        let bytes = std::fs::read(std::env::var_os("DOM_SNAPSHOT").expect("DOM_SNAPSHOT"))
            .expect("read snapshot");
        let snapshot: Value = serde_json::from_slice(&bytes).expect("snapshot JSON");
        let styles = ["display".to_owned(), "visibility".to_owned()];
        let parse = || parse_snapshot(std::hint::black_box(&snapshot), &styles).expect("parse");
        let mut digest = DefaultHasher::new();
        format!("{:?}", parse()).hash(&mut digest);
        let mut samples = [0; 31];
        for sample in &mut samples {
            let start = Instant::now();
            drop(std::hint::black_box(parse()));
            *sample = start.elapsed().as_micros();
        }
        samples.sort_unstable();
        println!(
            "output={:016x} median_us={} p95_us={}",
            digest.finish(),
            samples[15],
            samples[29]
        );
    }

    #[test]
    fn repeated_layout_rows_update_only_present_columns() {
        let snapshot = json!({
            "strings": ["frame", "block", "hidden"],
            "documents": [{
                "frameId": 0,
                "nodes": {"backendNodeId": [10, 11, 12]},
                "layout": {
                    "nodeIndex": [-1, 2, 8, 2, 2, 1],
                    "bounds": [[], [1,2,3,4], [], [], [5,6,7,8]],
                    "styles": [[], [1], [], [2], null, []]
                }
            }]
        });
        let result = parse_snapshot(&snapshot, &["visibility".to_owned()]).unwrap();
        let nodes = &result[0].nodes;
        assert_eq!(nodes[2].layout.unwrap().width, 7.0);
        assert_eq!(nodes[2].computed_style["visibility"], "hidden");
        for node in &nodes[..2] {
            assert!(node.layout.is_none());
            assert!(node.computed_style.is_empty());
        }
    }

    #[test]
    fn parses_flat_snapshot_tables() {
        let value = json!({
            "strings": ["", "HTML", "BODY", "BUTTON", "aria-label", "Confirm", "fixture"],
            "documents": [{
                "frameId": 0,
                "documentURL": 6,
                "title": 6,
                "nodes": {
                    "parentIndex": [-1, 0, 1, 2],
                    "nodeType": [9, 1, 1, 1],
                    "nodeName": [0, 1, 2, 3],
                    "nodeValue": [-1, -1, -1, -1],
                    "backendNodeId": [10, 11, 12, 13],
                    "attributes": [[], [], [], [4, 5]],
                    "isClickable": {"index": [3]}
                },
                "layout": {
                    "nodeIndex": [3],
                    "styles": [[0]],
                    "bounds": [[10.0, 20.0, 30.0, 40.0]]
                }
            }]
        });

        let documents = parse_snapshot(&value, &["display".to_owned()]).expect("parse");
        assert_eq!(documents.len(), 1);
        let document = &documents[0];
        assert_eq!(document.title, "fixture");
        assert_eq!(document.nodes.len(), 4);
        assert_eq!(document.nodes[0].node_type, NodeType::Document);
        assert_eq!(document.nodes[3].node_name, "BUTTON");
        assert_eq!(document.nodes[3].click_listener, Some(true));
        assert_eq!(document.nodes[2].click_listener, Some(false));
        assert_eq!(
            document.nodes[3]
                .attributes
                .get("aria-label")
                .map(String::as_str),
            Some("Confirm")
        );
        assert_eq!(
            document.nodes[3].layout,
            Some(Rect {
                x: 10.0,
                y: 20.0,
                width: 30.0,
                height: 40.0
            })
        );
        assert_eq!(
            document.nodes[3]
                .computed_style
                .get("display")
                .map(String::as_str),
            Some("")
        );
    }

    #[test]
    fn rejects_snapshot_without_documents() {
        let error = parse_snapshot(&json!({"strings": []}), &[]).expect_err("must fail");
        assert!(error.contains("documents"));
    }

    #[test]
    fn selections_need_one_live_option_and_an_explicit_value() {
        let mut snapshot = json!({
            "strings":["frame","SELECT","OPTGROUP","OPTION","selected","value","A","B","multiple","autocomplete","cc-type"],
            "documents":[{"frameId":0,"nodes":{
                "nodeName":[1,2,3,3,3,1,3,1,3,1,3],
                "backendNodeId":[1,2,3,4,5,6,7,8,9,10,11],
                "parentIndex":[-1,0,1,1,1,-1,5,-1,7,-1,9],
                "attributes":[[],[],[4,-1,5,6],[5,7],[],[8,-1],[5,6],[9,10],[5,7],[],[5,-1]]
            }}]
        });
        for (indices, expected) in [
            (json!([]), None),
            (json!([3]), Some("B")),
            (json!([2, 3]), None),
            (json!([4]), None),
            (json!([3, 999]), None),
        ] {
            snapshot["documents"][0]["nodes"]["optionSelected"] = json!({"index":indices});
            let parsed = parse_snapshot(&snapshot, &[]).unwrap();
            assert_eq!(parsed[0].nodes[0].current_value.as_deref(), expected);
        }
        snapshot["documents"][0]["nodes"]["optionSelected"] = json!({"index":[6,8,10]});
        let parsed = parse_snapshot(&snapshot, &[]).unwrap();
        let nodes = &parsed[0].nodes;
        assert_eq!(nodes[5].current_value, None);
        assert_eq!(nodes[7].current_value, None);
        assert_eq!(nodes[9].current_value.as_deref(), Some(""));
    }

    #[test]
    fn sparse_form_values_distinguish_empty_missing_and_withheld() {
        let value = json!({
            "strings": ["frame", "INPUT", "TEXTAREA", "type", "Password", "secret", "live", "autocomplete", "one-time-code"],
            "documents": [{"frameId":0,"nodes":{
                "nodeName":[1,1,1,1,2,1], "backendNodeId":[1,2,3,4,5,6],
                "attributes":[[],[],[3,4],[],[],[7,8]],
                "inputValue":{"index":[0,2,3,5],"value":[-1,5,999,5]},
                "textValue":{"index":[4],"value":[6]}
            }}]
        });
        let documents = parse_snapshot(&value, &[]).expect("parse");
        let values = documents[0]
            .nodes
            .iter()
            .map(|n| n.current_value.as_deref())
            .collect::<Vec<_>>();
        assert_eq!(values, [Some(""), None, None, None, Some("live"), None]);
    }

    #[test]
    fn parses_empty_attribute_values_encoded_as_minus_one() {
        let value = json!({
            "strings": ["", "HTML", "INPUT", "readonly", "disabled", "value", "old"],
            "documents": [{
                "frameId": 0,
                "documentURL": 0,
                "title": 0,
                "nodes": {
                    "parentIndex": [-1, 0],
                    "nodeType": [9, 1],
                    "nodeName": [0, 1],
                    "nodeValue": [-1, -1],
                    "backendNodeId": [10, 11],
                    "attributes": [[], [3, -1, 4, -1, 5, 6]]
                }
            }]
        });
        let documents = parse_snapshot(&value, &[]).expect("parse");
        let attributes = &documents[0].nodes[1].attributes;
        assert_eq!(documents[0].nodes[1].click_listener, None);
        assert_eq!(attributes.get("readonly").map(String::as_str), Some(""));
        assert_eq!(attributes.get("disabled").map(String::as_str), Some(""));
        assert_eq!(attributes.get("value").map(String::as_str), Some("old"));
    }

    #[test]
    fn parses_ax_nodes_and_ignores_empty_backend_ids() {
        let value = json!({
            "nodes": [
                {"nodeId": "1", "ignored": false, "role": {"type": "role", "value": "button"},
                 "name": {"type": "computedString", "value": "OK"}, "backendDOMNodeId": 13,
                 "properties": [{"name": "focusable", "value": {"type": "boolean", "value": true}}]},
                {"nodeId": "2", "ignored": true, "parentId": "1", "backendDOMNodeId": 0}
            ]
        });
        let nodes = parse_ax(&value, None).expect("parse");
        assert_eq!(nodes.len(), 2);
        assert_eq!(nodes[0].role.as_deref(), Some("button"));
        assert_eq!(nodes[0].name.as_deref(), Some("OK"));
        assert_eq!(nodes[0].backend_node_id, Some(13));
        assert_eq!(
            nodes[0].properties.get("focusable").map(String::as_str),
            Some("true")
        );
        assert_eq!(nodes[1].backend_node_id, None);
        assert_eq!(nodes[1].parent_id.as_deref(), Some("1"));
    }

    #[test]
    fn drops_repeated_ax_ids_and_keeps_the_first_backend_node() {
        let value = json!({
            "nodes": [
                {"nodeId": "1", "ignored": false,
                 "name": {"type": "computedString", "value": "First"},
                 "backendDOMNodeId": 13},
                {"nodeId": "1", "ignored": false,
                 "name": {"type": "computedString", "value": "Second"},
                 "backendDOMNodeId": 14}
            ]
        });
        let nodes = parse_ax(&value, None).expect("parse");
        let (nodes, dropped) = dedup_ax(nodes);
        assert_eq!(dropped, 1);
        assert_eq!(nodes.len(), 1);
        assert_eq!(nodes[0].name.as_deref(), Some("First"));
        // The action layer addresses the kept backend node (13), not the
        // dropped duplicate (14). This is the documented first-occurrence rule.
        assert_eq!(nodes[0].backend_node_id, Some(13));
    }

    #[test]
    fn trims_ax_depth_and_reports_missing_parents() {
        let value = json!({
            "nodes": [
                {"nodeId": "1", "ignored": false},
                {"nodeId": "2", "ignored": false, "parentId": "1"},
                {"nodeId": "3", "ignored": false, "parentId": "2"},
                {"nodeId": "4", "ignored": false, "parentId": "missing"}
            ]
        });
        let nodes = parse_ax(&value, Some(1)).expect("parse");
        assert_eq!(nodes.len(), 3);
        assert_eq!(missing_ax_parents(&nodes), 1);
    }
}
