//! Deterministic semantic projection.
//!
//! Regions group functionally related elements, entities bind observed facts to
//! actions, and every captured node stays reachable through a region or the
//! residual area. The projection depends only on the state and algorithm
//! version, never on the topology backend.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use serde::{Deserialize, Serialize};

use crate::capture::NodeType;
use crate::ids::{NodeRef, StateId};
use crate::state::{CanonicalState, DocumentState, DomNode};
use crate::tree::{BpTree, NodeIndex, Topology};

macro_rules! projection_id {
    ($name:ident) => {
        #[derive(
            Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug, Serialize, Deserialize,
        )]
        pub struct $name(u32);

        impl $name {
            /// Wraps a projection-local id.
            #[must_use]
            pub const fn new(value: u32) -> Self {
                Self(value)
            }

            /// Raw id.
            #[must_use]
            pub const fn get(self) -> u32 {
                self.0
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(f, "{}", self.0)
            }
        }
    };
}

projection_id!(RegionId);
projection_id!(EntityId);
projection_id!(ActionId);

/// Which topology backend produced the projection.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum TopologyBackend {
    /// Flat preorder baseline.
    #[default]
    Flat,
    /// Balanced-parentheses backend.
    Bp,
}

/// A functional region.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct Region {
    /// Projection-local id.
    pub id: RegionId,
    /// Region kind.
    pub kind: RegionKind,
    /// Name from a heading, label, caption, or ARIA attribute.
    pub name: Option<String>,
    /// Runtime root of the region.
    pub node_ref: NodeRef,
    /// Entities in business order.
    pub entities: Vec<EntityId>,
}

/// The kind of a region.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RegionKind {
    /// A dialog.
    Dialog,
    /// A form.
    Form,
    /// A landmark or named section.
    Landmark,
    /// A table.
    Table,
    /// A list.
    List,
    /// A group or fieldset.
    Group,
    /// Unclassified captured content.
    Residual,
}

/// A semantic entity with facts and actions.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct Entity {
    /// Projection-local id.
    pub id: EntityId,
    /// Owning region.
    pub region: RegionId,
    /// Runtime root.
    pub node_ref: NodeRef,
    /// Computed label.
    pub label: Option<String>,
    /// Observed facts, keyed by stable names.
    pub facts: BTreeMap<String, Fact>,
    /// Actions attached to this entity.
    pub actions: Vec<ActionId>,
}

/// A fact value. Unknown is explicit.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(tag = "kind", content = "value", rename_all = "snake_case")]
pub enum FactValue {
    /// Text.
    Text(String),
    /// Boolean.
    Bool(bool),
    /// Integer.
    Number(i64),
    /// Not observed.
    Unknown,
}

/// Where a fact came from.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(tag = "kind", content = "value", rename_all = "snake_case")]
pub enum Provenance {
    /// DOM attribute.
    Attribute(String),
    /// Captured text content.
    Text,
    /// Accessibility node and field.
    Accessibility {
        /// AX node id.
        ax_id: String,
        /// AX field.
        field: String,
    },
    /// Deterministic projection rule.
    Rule(String),
}

/// A fact and its provenance.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct Fact {
    /// Value.
    pub value: FactValue,
    /// Where it came from.
    pub provenance: Provenance,
}

/// The kind of an offered action.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProjectionActionKind {
    /// Click the node.
    Click,
    /// Fill a text field.
    Fill,
    /// Select an option.
    Select,
    /// Press a key.
    Press,
}

/// An action candidate attached to an entity.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct ProjectedAction {
    /// Projection-local action id.
    pub id: ActionId,
    /// Owning entity.
    pub entity: EntityId,
    /// Runtime target.
    pub node_ref: NodeRef,
    /// Action kind.
    pub kind: ProjectionActionKind,
    /// Accessible role.
    pub role: String,
    /// Accessible name.
    pub name: String,
}

/// The complete deterministic projection for one state.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct Projection {
    /// Projection algorithm version.
    pub algorithm: String,
    /// Source state.
    pub state_id: StateId,
    /// Regions in document order.
    pub regions: Vec<Region>,
    /// Entities in business order.
    pub entities: Vec<Entity>,
    /// Actions in entity order.
    pub actions: Vec<ProjectedAction>,
    /// Nodes not covered by a named region.
    pub residual: Vec<NodeRef>,
    /// All nodes accounted for by the projection.
    nodes: BTreeSet<NodeRef>,
}

impl Projection {
    /// A region by id.
    #[must_use]
    pub fn region(&self, id: RegionId) -> Option<&Region> {
        self.regions.iter().find(|region| region.id == id)
    }

    /// An entity by id.
    #[must_use]
    pub fn entity(&self, id: EntityId) -> Option<&Entity> {
        self.entities.iter().find(|entity| entity.id == id)
    }

    /// An action by id.
    #[must_use]
    pub fn action(&self, id: ActionId) -> Option<&ProjectedAction> {
        self.actions.iter().find(|action| action.id == id)
    }

    /// Every captured node is accounted for.
    #[must_use]
    pub fn is_reachable(&self, node: NodeRef) -> bool {
        self.nodes.contains(&node)
    }

    /// Number of accounted nodes.
    #[must_use]
    pub fn node_count(&self) -> usize {
        self.nodes.len()
    }
}

/// Builds projections from canonical states.
pub struct SemanticProjector;

impl SemanticProjector {
    /// The algorithm version recorded in every projection.
    pub const ALGORITHM: &'static str = "v0.1";

    /// Projects a state using the selected topology backend.
    ///
    /// Results are identical for Flat and BP; only topology access changes.
    #[must_use]
    pub fn project(state: &CanonicalState, backend: TopologyBackend) -> Projection {
        let mut builder = Builder::new(state.id());
        for document in state.documents() {
            match backend {
                TopologyBackend::Flat => {
                    let topology = document.topology();
                    builder.add_document(document, &topology);
                }
                TopologyBackend::Bp => {
                    let topology = BpTree::from_parents(document.parents())
                        .expect("builder validated topology");
                    builder.add_document(document, &topology);
                }
            }
        }
        builder.finish()
    }

    /// Projects with the default Flat backend.
    #[must_use]
    pub fn flat(state: &CanonicalState) -> Projection {
        Self::project(state, TopologyBackend::Flat)
    }
}

struct Builder {
    state_id: StateId,
    regions: Vec<Region>,
    entities: Vec<Entity>,
    actions: Vec<ProjectedAction>,
    residual: Vec<NodeRef>,
    nodes: BTreeSet<NodeRef>,
    next_region: u32,
    next_entity: u32,
    next_action: u32,
}

impl Builder {
    fn new(state_id: StateId) -> Self {
        Self {
            state_id,
            regions: Vec::new(),
            entities: Vec::new(),
            actions: Vec::new(),
            residual: Vec::new(),
            nodes: BTreeSet::new(),
            next_region: 0,
            next_entity: 0,
            next_action: 0,
        }
    }

    fn add_document(&mut self, document: &DocumentState, topology: &dyn Topology) {
        for node in document.nodes() {
            self.nodes.insert(node.node_ref);
        }

        let mut covered = vec![false; document.nodes().len()];

        for index in 0..topology.len() {
            let index = u32::try_from(index).expect("node index fits u32");
            if covered[index as usize] {
                continue;
            }
            let Some(node) = document.node(index) else {
                continue;
            };
            let Some((kind, name)) = region_kind(document, topology, node, index) else {
                continue;
            };

            let range = topology.subtree_range(index);
            let region_id = self.region(
                kind,
                name,
                node.node_ref,
                range,
                &mut covered,
                document,
                topology,
            );
            let _ = region_id;
        }

        // Residual roots: top-level nodes not covered by a named region.
        let mut residual_roots = Vec::new();
        for index in 0..topology.len() {
            let index = u32::try_from(index).expect("node index fits u32");
            if covered[index as usize] {
                continue;
            }
            let Some(node) = document.node(index) else {
                continue;
            };
            if node.node_type == NodeType::Document {
                continue;
            }
            // A child of any non-document node is covered either by the named
            // region that owns its parent or by an earlier residual root.
            let is_nested = topology.parent(index).is_some_and(|parent| {
                document
                    .node(parent)
                    .is_none_or(|parent| parent.node_type != NodeType::Document)
            });
            if !is_nested {
                residual_roots.push((index, node.node_ref));
            }
        }
        for (index, node_ref) in residual_roots {
            let range = topology.subtree_range(index);
            self.residual.push(node_ref);
            let region_id = self.region(
                RegionKind::Residual,
                None,
                node_ref,
                range,
                &mut covered,
                document,
                topology,
            );
            let _ = region_id;
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn region(
        &mut self,
        kind: RegionKind,
        name: Option<String>,
        node_ref: NodeRef,
        range: std::ops::Range<NodeIndex>,
        covered: &mut [bool],
        document: &DocumentState,
        topology: &dyn Topology,
    ) -> RegionId {
        let region_id = RegionId::new(self.next_region);
        self.next_region += 1;

        let mut entity_ids = Vec::new();
        let mut entity_ranges: Vec<(NodeIndex, NodeIndex)> = Vec::new();
        for index in range.clone() {
            covered[index as usize] = true;
            if entity_ranges
                .iter()
                .any(|(start, end)| index >= *start && index < *end)
            {
                continue;
            }
            let Some(node) = document.node(index) else {
                continue;
            };
            if !is_entity_root(node) {
                continue;
            }
            let entity_range = topology.subtree_range(index);
            entity_ranges.push((entity_range.start, entity_range.end));
            let entity_id = self.entity(region_id, document, topology, index, entity_range);
            entity_ids.push(entity_id);
        }

        // The residual area still needs an addressable entity for its root,
        // otherwise unclassified content would be reachable as a node but not
        // usable as an entity.
        if entity_ids.is_empty()
            && kind == RegionKind::Residual
            && document.node(range.start).is_some()
        {
            let entity_range = topology.subtree_range(range.start);
            entity_ids.push(self.entity(region_id, document, topology, range.start, entity_range));
        }

        self.regions.push(Region {
            id: region_id,
            kind,
            name,
            node_ref,
            entities: entity_ids,
        });
        region_id
    }

    #[allow(clippy::too_many_lines)]
    fn entity(
        &mut self,
        region: RegionId,
        document: &DocumentState,
        topology: &dyn Topology,
        index: NodeIndex,
        range: std::ops::Range<NodeIndex>,
    ) -> EntityId {
        let node = document.node(index).expect("entity node exists");
        let entity_id = EntityId::new(self.next_entity);
        self.next_entity += 1;
        let label = computed_name(document, topology, node);
        let mut facts = BTreeMap::new();
        facts.insert(
            "label".to_owned(),
            Fact {
                value: label.clone().map_or(FactValue::Unknown, FactValue::Text),
                provenance: Provenance::Rule("computed-name".to_owned()),
            },
        );
        let text = text_content(document, topology, index);
        if !text.is_empty() {
            facts.insert(
                "text".to_owned(),
                Fact {
                    value: FactValue::Text(text),
                    provenance: Provenance::Text,
                },
            );
        }
        for attribute in [
            "value",
            "placeholder",
            "href",
            "role",
            "type",
            "name",
            "aria-busy",
            "aria-selected",
        ] {
            if let Some(value) = node.attributes.get(attribute) {
                facts.insert(
                    attribute.to_owned(),
                    Fact {
                        value: FactValue::Text(value.clone()),
                        provenance: Provenance::Attribute(attribute.to_owned()),
                    },
                );
            }
        }
        if let Some(value) = node.attributes.get("disabled") {
            facts.insert(
                "disabled".to_owned(),
                Fact {
                    value: FactValue::Bool(value != "false"),
                    provenance: Provenance::Attribute("disabled".to_owned()),
                },
            );
        }
        if let Some(value) = node.attributes.get("checked") {
            facts.insert(
                "checked".to_owned(),
                Fact {
                    value: FactValue::Bool(value != "false"),
                    provenance: Provenance::Attribute("checked".to_owned()),
                },
            );
        }

        if let Some(reason) = disabled_reason(document, topology, index) {
            facts.insert(
                "disabled".to_owned(),
                Fact {
                    value: FactValue::Bool(true),
                    provenance: Provenance::Attribute("disabled".to_owned()),
                },
            );
            facts.insert(
                "disabled_reason".to_owned(),
                Fact {
                    value: FactValue::Text(reason.to_owned()),
                    provenance: Provenance::Rule("disabled-ancestor".to_owned()),
                },
            );
        }

        let mut action_ids = Vec::new();
        for action_index in range {
            let Some(action_node) = document.node(action_index) else {
                continue;
            };
            if disabled_reason(document, topology, action_index).is_some() {
                continue;
            }
            let Some(kind) = action_kind(action_node) else {
                continue;
            };
            let action_id = ActionId::new(self.next_action);
            self.next_action += 1;
            let name = computed_name(document, topology, action_node).unwrap_or_default();
            let role = role_of(action_node);
            self.actions.push(ProjectedAction {
                id: action_id,
                entity: entity_id,
                node_ref: action_node.node_ref,
                kind,
                role,
                name,
            });
            action_ids.push(action_id);
        }

        let entity = Entity {
            id: entity_id,
            region,
            node_ref: node.node_ref,
            label,
            facts,
            actions: action_ids,
        };
        self.entities.push(entity);
        entity_id
    }

    fn finish(self) -> Projection {
        Projection {
            algorithm: SemanticProjector::ALGORITHM.to_owned(),
            state_id: self.state_id,
            regions: self.regions,
            entities: self.entities,
            actions: self.actions,
            residual: self.residual,
            nodes: self.nodes,
        }
    }
}

fn region_kind(
    document: &DocumentState,
    topology: &dyn Topology,
    node: &DomNode,
    index: NodeIndex,
) -> Option<(RegionKind, Option<String>)> {
    let tag = node.node_name.to_ascii_lowercase();
    let role = node.attributes.get("role").map(String::as_str);
    let kind = match (tag.as_str(), role) {
        ("dialog", _) | (_, Some("dialog" | "alertdialog")) => RegionKind::Dialog,
        ("form", _) => RegionKind::Form,
        ("table", _) | (_, Some("table" | "grid")) => RegionKind::Table,
        ("ul" | "ol", _) | (_, Some("list")) => RegionKind::List,
        ("fieldset", _) | (_, Some("group")) => RegionKind::Group,
        ("main" | "nav" | "header" | "footer" | "aside" | "section", _) => RegionKind::Landmark,
        _ => return None,
    };
    Some((kind, region_name(document, topology, node, index, &tag)))
}

fn region_name(
    document: &DocumentState,
    topology: &dyn Topology,
    node: &DomNode,
    _index: NodeIndex,
    tag: &str,
) -> Option<String> {
    node.attributes
        .get("aria-label")
        .cloned()
        .or_else(|| aria_labelledby(document, node))
        .or_else(|| {
            if tag != "table" {
                return None;
            }
            let range = topology.subtree_range(node_index(document, node));
            range
                .filter_map(|index| document.node(index))
                .find(|candidate| candidate.node_name.eq_ignore_ascii_case("CAPTION"))
                .and_then(|caption| {
                    let text = text_content(document, topology, node_index(document, caption));
                    (!text.is_empty()).then_some(text)
                })
        })
        .or_else(|| {
            let range = topology.subtree_range(node_index(document, node));
            range
                .filter_map(|index| document.node(index))
                .find(|candidate| {
                    candidate
                        .attributes
                        .get("role")
                        .is_some_and(|role| role == "heading")
                        || matches!(
                            candidate.node_name.to_ascii_lowercase().as_str(),
                            "h1" | "h2" | "h3" | "legend"
                        )
                })
                .and_then(|heading| {
                    let text = text_content(document, topology, node_index(document, heading));
                    (!text.is_empty()).then_some(text)
                })
        })
}

fn node_index(document: &DocumentState, node: &DomNode) -> NodeIndex {
    document
        .nodes()
        .iter()
        .position(|candidate| candidate.node_ref == node.node_ref)
        .and_then(|index| u32::try_from(index).ok())
        .expect("node belongs to document")
}

fn aria_labelledby(document: &DocumentState, node: &DomNode) -> Option<String> {
    let ids = node.attributes.get("aria-labelledby")?;
    let mut parts = Vec::new();
    for id in ids.split_whitespace() {
        let Some(found) = document.nodes().iter().find(|candidate| {
            candidate
                .attributes
                .get("id")
                .is_some_and(|candidate_id| candidate_id == id)
        }) else {
            continue;
        };
        if let Some(text) = &found.node_value
            && !text.trim().is_empty()
        {
            parts.push(text.trim().to_owned());
        }
    }
    (!parts.is_empty()).then(|| parts.join(" "))
}

fn is_entity_root(node: &DomNode) -> bool {
    let tag = node.node_name.to_ascii_lowercase();
    matches!(
        tag.as_str(),
        "tr" | "li" | "input" | "select" | "textarea" | "button" | "a"
    ) || node.attributes.get("role").is_some_and(|role| {
        matches!(
            role.as_str(),
            "row" | "listitem" | "button" | "link" | "checkbox" | "textbox"
        )
    })
}

fn disabled_reason(
    document: &DocumentState,
    topology: &dyn Topology,
    index: NodeIndex,
) -> Option<&'static str> {
    let node = document.node(index)?;
    if node
        .attributes
        .get("disabled")
        .is_some_and(|value| value != "false")
    {
        return Some("disabled attribute");
    }
    if node
        .attributes
        .get("aria-disabled")
        .is_some_and(|value| value == "true")
    {
        return Some("aria-disabled");
    }
    let mut current = index;
    while let Some(parent) = topology.parent(current) {
        current = parent;
        let ancestor = document.node(current)?;
        if ancestor.node_name.eq_ignore_ascii_case("FIELDSET")
            && ancestor
                .attributes
                .get("disabled")
                .is_some_and(|value| value != "false")
        {
            return Some("disabled ancestor fieldset");
        }
    }
    None
}

fn action_kind(node: &DomNode) -> Option<ProjectionActionKind> {
    let tag = node.node_name.to_ascii_lowercase();
    match tag.as_str() {
        "button" => Some(ProjectionActionKind::Click),
        "a" if node.attributes.contains_key("href") => Some(ProjectionActionKind::Click),
        "input" => match node.attributes.get("type").map(String::as_str) {
            Some("submit" | "button" | "reset" | "checkbox" | "radio") => {
                Some(ProjectionActionKind::Click)
            }
            Some("text" | "search" | "email" | "password" | "number" | "tel" | "url") | None => {
                Some(ProjectionActionKind::Fill)
            }
            _ => Some(ProjectionActionKind::Fill),
        },
        "textarea" => Some(ProjectionActionKind::Fill),
        "select" => Some(ProjectionActionKind::Select),
        _ => node
            .attributes
            .get("role")
            .and_then(|role| match role.as_str() {
                "button" | "link" | "checkbox" | "tab" | "option" => {
                    Some(ProjectionActionKind::Click)
                }
                "textbox" | "searchbox" | "combobox" => Some(ProjectionActionKind::Fill),
                _ => None,
            }),
    }
}

fn role_of(node: &DomNode) -> String {
    node.attributes.get("role").cloned().unwrap_or_else(|| {
        match node.node_name.to_ascii_lowercase().as_str() {
            "button" => "button",
            "a" => "link",
            "input" | "textarea" => "textbox",
            "select" => "combobox",
            "tr" => "row",
            "li" => "listitem",
            _ => "generic",
        }
        .to_owned()
    })
}

fn computed_name(
    document: &DocumentState,
    topology: &dyn Topology,
    node: &DomNode,
) -> Option<String> {
    node.attributes
        .get("aria-label")
        .cloned()
        .or_else(|| aria_labelledby(document, node))
        .or_else(|| {
            let id = node.attributes.get("id")?;
            document.nodes().iter().find_map(|candidate| {
                if candidate.node_name.eq_ignore_ascii_case("LABEL")
                    && candidate
                        .attributes
                        .get("for")
                        .is_some_and(|target| target == id)
                {
                    let text = text_content(document, topology, node_index(document, candidate));
                    (!text.is_empty()).then_some(text)
                } else {
                    None
                }
            })
        })
        .or_else(|| {
            let mut current = node_index(document, node);
            while let Some(parent) = topology.parent(current) {
                current = parent;
                let ancestor = document.node(current)?;
                if ancestor.node_name.eq_ignore_ascii_case("LABEL") {
                    let text = text_content(document, topology, current);
                    if !text.is_empty() {
                        return Some(text);
                    }
                }
            }
            None
        })
        .or_else(|| {
            let text = text_content(document, topology, node_index(document, node));
            (!text.is_empty()).then_some(text)
        })
}

fn text_content(document: &DocumentState, topology: &dyn Topology, index: NodeIndex) -> String {
    let mut parts = Vec::new();
    for node_index in topology.subtree_range(index) {
        if let Some(node) = document.node(node_index)
            && let Some(value) = &node.node_value
        {
            let value = normalize(value);
            if !value.is_empty() {
                parts.push(value);
            }
        }
    }
    parts.join(" ")
}

fn normalize(value: &str) -> String {
    value.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;
    use crate::builder::{CaptureEnvelope, StateBuilder};
    use crate::capture::{
        AxNodeCapture, DocumentCapture, DomNodeCapture, NodeType, PageCapture, Rect,
    };
    use crate::coverage::{Consistency, Coverage, ScopeId, Timestamp};
    use crate::ids::{ConnectionEpoch, DocumentEpoch, FrameId, TargetId};

    fn node(
        backend: u64,
        parent: Option<NodeIndex>,
        node_type: NodeType,
        name: &str,
        attrs: &[(&str, &str)],
    ) -> DomNodeCapture {
        DomNodeCapture {
            backend_node_id: backend,
            parent,
            node_type,
            node_name: name.to_owned(),
            node_value: (node_type == NodeType::Text).then(|| name.to_owned()),
            attributes: attrs
                .iter()
                .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
                .collect(),
            ax_node_id: None,
            layout: Some(Rect {
                x: 0.0,
                y: 0.0,
                width: 100.0,
                height: 20.0,
            }),
            computed_style: BTreeMap::new(),
        }
    }

    fn fixture() -> CanonicalState {
        let nodes = vec![
            node(1, None, NodeType::Document, "#document", &[]),
            node(
                2,
                Some(0),
                NodeType::Element,
                "FORM",
                &[("aria-label", "Order")],
            ),
            node(3, Some(1), NodeType::Element, "LABEL", &[("for", "status")]),
            node(4, Some(2), NodeType::Text, "Status", &[]),
            node(
                5,
                Some(1),
                NodeType::Element,
                "INPUT",
                &[("id", "status"), ("name", "status"), ("value", "new")],
            ),
            node(6, Some(1), NodeType::Element, "SPAN", &[("role", "alert")]),
            node(7, Some(5), NodeType::Text, "Required", &[]),
            node(
                8,
                Some(1),
                NodeType::Element,
                "BUTTON",
                &[("disabled", "true")],
            ),
            node(9, Some(7), NodeType::Text, "Submit", &[]),
            node(
                10,
                Some(0),
                NodeType::Element,
                "DIV",
                &[("class", "unclassified")],
            ),
            node(11, Some(9), NodeType::Text, "Loose text", &[]),
        ];
        let capture = PageCapture {
            captured_from: Timestamp::from_millis(1),
            captured_to: Timestamp::from_millis(2),
            consistency: Consistency::BestEffort,
            documents: vec![DocumentCapture {
                target: TargetId::new(1),
                frame: FrameId::new(1),
                document_epoch: DocumentEpoch::new(1),
                url: "https://example.test/".to_owned(),
                title: "Projection".to_owned(),
                nodes,
            }],
            ax_nodes: vec![AxNodeCapture {
                ax_id: "ax-button".to_owned(),
                parent_id: None,
                ignored: false,
                role: Some("button".to_owned()),
                name: Some("Submit".to_owned()),
                description: None,
                backend_node_id: Some(8),
                properties: BTreeMap::new(),
            }],
            scopes: [(ScopeId::from("page"), Coverage::CompleteInScope)]
                .into_iter()
                .collect(),
            issues: Vec::new(),
        };
        StateBuilder::new(ConnectionEpoch::new(1))
            .accept(&CaptureEnvelope {
                generation: 1,
                capture,
            })
            .expect("state")
            .state
    }

    #[test]
    fn groups_form_and_residual_and_keeps_facts() {
        let state = fixture();
        let projection = SemanticProjector::flat(&state);
        assert_eq!(projection.regions.len(), 2);
        assert_eq!(projection.regions[0].kind, RegionKind::Form);
        assert_eq!(projection.regions[0].name.as_deref(), Some("Order"));
        assert_eq!(projection.regions[1].kind, RegionKind::Residual);

        let input = projection
            .entities
            .iter()
            .find(|entity| entity.node_ref.backend_node_id() == 5)
            .expect("input entity");
        assert_eq!(input.label.as_deref(), Some("Status"));
        assert_eq!(
            input.facts["value"].value,
            FactValue::Text("new".to_owned())
        );

        let button = projection
            .entities
            .iter()
            .find(|entity| entity.node_ref.backend_node_id() == 8)
            .expect("button entity");
        assert_eq!(button.facts["disabled"].value, FactValue::Bool(true));
        assert!(
            projection
                .actions
                .iter()
                .any(|action| action.node_ref.backend_node_id() == 5
                    && action.kind == ProjectionActionKind::Fill)
        );
        assert!(
            projection
                .actions
                .iter()
                .all(|action| action.node_ref.backend_node_id() != 8),
            "a disabled control must not receive a click action"
        );
        assert_eq!(
            button.facts["disabled_reason"].value,
            FactValue::Text("disabled attribute".to_owned())
        );

        assert!(projection.regions.iter().any(|region| {
            region.kind == RegionKind::Residual
                && projection
                    .entities
                    .iter()
                    .any(|entity| entity.region == region.id)
        }));
        for document in state.documents() {
            for node in document.nodes() {
                assert!(projection.is_reachable(node.node_ref));
            }
        }
    }

    #[test]
    fn projection_is_identical_for_flat_and_bp() {
        let state = fixture();
        let flat = SemanticProjector::project(&state, TopologyBackend::Flat);
        let bp = SemanticProjector::project(&state, TopologyBackend::Bp);
        assert_eq!(flat, bp);
    }

    #[test]
    fn projection_is_deterministic() {
        let state = fixture();
        assert_eq!(
            SemanticProjector::flat(&state),
            SemanticProjector::flat(&state)
        );
    }
}
