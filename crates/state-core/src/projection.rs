//! Deterministic semantic projection.
//!
//! Regions group functionally related elements, entities bind observed facts to
//! actions, and every captured node stays reachable through a region or the
//! residual area. The projection depends only on the state and algorithm
//! version, never on the topology backend.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use serde::{Deserialize, Serialize};

use crate::capture::{CaptureIssueKind, NodeType};
use crate::coverage::{AxParticipation, Count, Freshness, ScopeId};
use crate::ids::{NodeRef, StateId};
use crate::state::{CanonicalState, DocumentState, DomNode};
use crate::tree::{BpTree, NodeIndex, Topology};

mod action_context;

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
    /// Region-level facts that are not attached to one entity.
    pub facts: BTreeMap<String, Fact>,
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

impl RegionKind {
    /// Stable display name used by every delivery surface.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Dialog => "dialog",
            Self::Form => "form",
            Self::Landmark => "landmark",
            Self::Table => "table",
            Self::List => "list",
            Self::Group => "group",
            Self::Residual => "residual",
        }
    }
}

impl fmt::Display for RegionKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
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
    /// Accessible role, derived from the captured node.
    pub role: String,
    /// Observed facts, keyed by stable names.
    pub facts: BTreeMap<String, Fact>,
    /// Actions attached to this entity.
    pub actions: Vec<ActionId>,
}

const CURRENT_VALUE: &str = "current-control-value";

/// Direct property evidence for the control itself, even inside a composite entity.
#[must_use]
pub fn live_control_value(node: &DomNode) -> Option<(&str, Provenance)> {
    if !node.has_live_value() {
        return None;
    }
    Some((
        node.current_value.as_deref()?,
        Provenance::Rule(CURRENT_VALUE.to_owned()),
    ))
}

impl Entity {
    /// Only a live property is evidence of current form contents.
    #[must_use]
    pub fn current_value(&self) -> Option<(&str, &Provenance)> {
        let fact = self.facts.get("value")?;
        match (&fact.value, &fact.provenance) {
            (FactValue::Text(text), Provenance::Rule(rule)) if rule == CURRENT_VALUE => {
                Some((text, &fact.provenance))
            }
            _ => None,
        }
    }

    /// Whether a non-empty `label` fact names this entity.
    #[must_use]
    pub fn has_label(&self) -> bool {
        self.facts
            .get("label")
            .is_some_and(|fact| match &fact.value {
                FactValue::Text(text) => !text.trim().is_empty(),
                _ => false,
            })
    }
}

/// One option observed inside a native select.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct SelectOption {
    /// Submitted value.
    pub value: String,
    /// Visible label.
    pub label: String,
    /// Whether the option is disabled.
    pub disabled: bool,
    /// Whether the option is selected in the capture.
    pub selected: bool,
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
    /// A count whose precision is part of the value.
    Count(Count),
    /// A native select's observed domain.
    Options(Vec<SelectOption>),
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

/// Entity facts the decision set keeps when they have a printable value.
///
/// Capture-health facts (`ax`, `attached`, `detached`, `viewport`) are not
/// here; they name how the capture ran, not what the page offers.
pub const DECISION_FACTS: [&str; 19] = [
    "label",
    "value",
    "price",
    "prices",
    "labels",
    "text",
    "context",
    "definition",
    "signature",
    "key",
    "cells",
    "checked",
    "selected",
    "expanded",
    "pressed",
    "aria-expanded",
    "aria-current",
    "disabled",
    "options",
];

/// How much of the observed fact set an observation carries.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FactSet {
    /// Every captured fact with a printable value, including capture-health
    /// diagnostics. A false boolean, empty text, or a `prices` equal to
    /// `price` is still an explicit delivery omission.
    #[default]
    Full,
    /// Only facts a decision can use, from [`DECISION_FACTS`]; `ax`,
    /// `attached`, `detached`, and `viewport` are provenance, not inputs.
    Decision,
}

impl FactSet {
    /// Whether this set keeps a named fact without looking at its value.
    #[must_use]
    pub fn keeps(self, name: &str) -> bool {
        match self {
            Self::Full => true,
            Self::Decision => !matches!(name, "ax" | "attached" | "detached" | "viewport"),
        }
    }

    /// Whether this set keeps one entity fact.
    ///
    /// `text` is the normalized subtree text. When the entity already has a
    /// non-empty `label`, the label is the decision-bearing name and `text`
    /// only duplicates it; a card keeps its structured `price`, `prices`, and
    /// `labels` facts as well. Without a label the text is the only way to
    /// identify the entity, so it stays.
    #[must_use]
    pub fn keeps_entity_fact(self, name: &str, has_label: bool) -> bool {
        match self {
            Self::Full => true,
            Self::Decision => DECISION_FACTS.contains(&name) && !(name == "text" && has_label),
        }
    }
}

/// How an observation presents the same facts.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ObservationForm {
    /// Regions, entities, and opaque action ids.
    #[default]
    Entities,
    /// Flat node rows: no region grouping and no entity identity.
    Facts,
}

/// A fact and its provenance.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct Fact {
    /// Value.
    pub value: FactValue,
    /// Where it came from.
    pub provenance: Provenance,
}

/// A non-tree dependency that shapes a computed fact or action.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Debug, Serialize, Deserialize)]
pub struct Dependency {
    /// Dependent node.
    pub node: NodeRef,
    /// Node the fact depends on.
    pub depends_on: NodeRef,
    /// Kind of relation.
    pub kind: DependencyKind,
}

/// The external relations tracked separately from the DOM tree.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DependencyKind {
    /// `aria-labelledby`.
    LabelledBy,
    /// `aria-describedby`.
    DescribedBy,
    /// `aria-controls`.
    Controls,
    /// `aria-errormessage`.
    ErrorMessage,
    /// `<label for=...>`.
    LabelFor,
    /// An ancestor `<label>`.
    AncestorLabel,
    /// `form=...` ownership.
    FormOwner,
}

/// The kind of an offered action.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProjectionActionKind {
    /// Pointer-only endpoint, with no implicit click.
    Pointer,
    /// File input requiring explicit file binding, never text insertion.
    Upload,
    /// Click the node.
    Click,
    /// Fill a text field.
    Fill,
    /// Select an option.
    Select,
    /// Press a key.
    Press,
}

impl ProjectionActionKind {
    /// Argument for the default operation in both compact and typed views.
    #[must_use]
    pub const fn required_input(self) -> Option<&'static str> {
        match self {
            Self::Click => None,
            Self::Pointer => Some("operation"),
            Self::Upload => Some("file"),
            Self::Fill | Self::Select => Some("value"),
            Self::Press => Some("key"),
        }
    }

    /// Stable display name used by every delivery surface.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Click => "click",
            Self::Pointer => "pointer",
            Self::Upload => "upload",
            Self::Fill => "fill",
            Self::Select => "select",
            Self::Press => "press",
        }
    }
}

impl fmt::Display for ProjectionActionKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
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
    /// Display name. Empty can mean no computed name evidence, not a known
    /// empty material value; see `name_provenance`.
    pub name: String,
    /// Evidence for a computed name, including an explicitly observed empty
    /// attribute. Missing evidence must not fabricate an empty-name constraint.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name_provenance: Option<Provenance>,
    /// Nearby structural heading for a repeated action, never part of its name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub heading: Option<String>,
    /// Observed option domain for a select action. Kept on the action so a
    /// merged entity cannot hide the domain that validation needs.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<SelectOption>,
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
    /// External label/description/control/form dependencies.
    pub dependencies: Vec<Dependency>,
    /// All nodes accounted for by the projection.
    nodes: BTreeSet<NodeRef>,
    /// Known page-wide signals that are not tied to one expanded region.
    pub global: Vec<GlobalChange>,
    /// Layout box bits keyed by node. Geometry is derived, not identity.
    pub layout: BTreeMap<String, [u64; 4]>,
    /// Facts dropped by the selected `FactSet`, keyed by owner and fact name.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub fact_omissions: BTreeMap<String, String>,
}

/// A page-wide signal reported in the overview.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct GlobalChange {
    /// Signal kind.
    pub kind: GlobalChangeKind,
    /// Scope the signal applies to, when known.
    pub scope: Option<ScopeId>,
    /// Stable human-readable detail.
    pub detail: String,
}

/// Kinds of page-wide signals. Unknown is not the same as absent: an
/// `UnknownScope` says the engine cannot rule the signal out.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GlobalChangeKind {
    /// A captured document and its page identity.
    Page,
    /// A blocking dialog.
    Dialog,
    /// A frame was detached or could not be captured.
    FrameLost,
    /// Capture reported an error.
    Error,
    /// A scope whose current values cannot be trusted.
    UnknownScope,
}

impl Projection {
    /// A region by id.
    #[must_use]
    pub fn region(&self, id: RegionId) -> Option<&Region> {
        self.regions.iter().find(|region| region.id == id)
    }

    /// Drops facts that the selected set does not keep.
    ///
    /// Reduction changes the delivered facts only: regions, entities, actions,
    /// reachability, and ids stay identical, so a decision can be compared on
    /// one axis.
    #[must_use]
    pub fn with_fact_set(mut self, fact_set: FactSet) -> Self {
        if fact_set == FactSet::Full {
            return self;
        }
        let mut omitted = Vec::new();
        for region in &mut self.regions {
            let names = region
                .facts
                .keys()
                .filter(|name| !fact_set.keeps(name))
                .cloned()
                .collect::<Vec<_>>();
            for name in names {
                region.facts.remove(&name);
                omitted.push((
                    format!("region:{}:{name}", region.id.get()),
                    "omitted by the selected fact set".to_owned(),
                ));
            }
        }
        for entity in &mut self.entities {
            let has_label = entity.has_label();
            let names = entity
                .facts
                .keys()
                .filter(|name| !fact_set.keeps_entity_fact(name, has_label))
                .cloned()
                .collect::<Vec<_>>();
            for name in names {
                entity.facts.remove(&name);
                omitted.push((
                    format!("entity:{}:{name}", entity.id.get()),
                    "omitted by the selected fact set".to_owned(),
                ));
            }
        }
        for (key, reason) in omitted {
            self.fact_omissions.insert(key, reason);
        }
        self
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

/// Describes a changed stateful control fact between two projections.
///
/// Changes are observations, not proof of a requested postcondition. The entity
/// is matched by `node_ref`, so projection-local action and entity ids may
/// shift between captures.
#[must_use]
pub fn control_delta(
    before: &Projection,
    after: &Projection,
    action_id: ActionId,
) -> Option<String> {
    let action = before.action(action_id)?;
    let before_entity = before.entity(action.entity)?;
    if before_entity.node_ref != action.node_ref {
        return None;
    }
    let after_entity = after
        .entities
        .iter()
        .find(|entity| entity.node_ref == before_entity.node_ref)?;
    let mut changes = Vec::new();
    for name in ["checked", "selected", "expanded", "value"] {
        let old = before_entity.facts.get(name).map(|fact| &fact.value);
        let new = after_entity.facts.get(name).map(|fact| &fact.value);
        if name == "value"
            && !matches!(
                (old, new),
                (Some(FactValue::Text(_)), Some(FactValue::Text(_)))
            )
        {
            continue;
        }
        if name == "value" && old != new {
            changes.push("value changed".to_owned());
        } else if old != new {
            changes.push(format!("{name} {} -> {}", fact_text(old), fact_text(new)));
        }
    }
    (!changes.is_empty()).then(|| changes.join("; "))
}

fn fact_text(value: Option<&FactValue>) -> String {
    match value {
        Some(FactValue::Text(text)) => text.clone(),
        Some(FactValue::Bool(value)) => value.to_string(),
        Some(FactValue::Number(number)) => number.to_string(),
        Some(FactValue::Count(count)) => count.to_string(),
        Some(FactValue::Options(options)) => format!("{} options", options.len()),
        Some(FactValue::Unknown) | None => "unknown".to_owned(),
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
                    builder.add_document(document, &topology, state.ax());
                }
                TopologyBackend::Bp => {
                    let topology = BpTree::from_parents(document.parents())
                        .expect("builder validated topology");
                    builder.add_document(document, &topology, state.ax());
                }
            }
        }
        builder.finish(state)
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
    dependencies: BTreeSet<Dependency>,
    nodes: BTreeSet<NodeRef>,
    ax_participation: BTreeMap<NodeRef, AxParticipation>,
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
            dependencies: BTreeSet::new(),
            nodes: BTreeSet::new(),
            ax_participation: BTreeMap::new(),
            next_region: 0,
            next_entity: 0,
            next_action: 0,
        }
    }

    #[allow(
        clippy::too_many_lines,
        reason = "region, card, and residual discovery share one covered map"
    )]
    fn add_document(
        &mut self,
        document: &DocumentState,
        topology: &dyn Topology,
        ax: &crate::state::AxForest,
    ) {
        let first_action = self.actions.len();
        for node in document.nodes() {
            self.nodes.insert(node.node_ref);
            let participation =
                node.ax_node_id
                    .as_ref()
                    .map_or(AxParticipation::Unobserved, |ax_id| {
                        match ax.by_id_in(document.target(), document.frame(), ax_id) {
                            Some(ax_node)
                                if ax_node.backend_node_id
                                    != Some(node.node_ref.backend_node_id()) =>
                            {
                                AxParticipation::Mismatched
                            }
                            Some(ax_node) if ax_node.ignored => AxParticipation::Ignored,
                            Some(_) => AxParticipation::Included,
                            None => match ax.by_id(ax_id) {
                                Some(ax_node)
                                    if ax_node.backend_node_id
                                        != Some(node.node_ref.backend_node_id()) =>
                                {
                                    AxParticipation::Mismatched
                                }
                                _ => AxParticipation::Unobserved,
                            },
                        }
                    });
            self.ax_participation.insert(node.node_ref, participation);
        }
        for index in 0..topology.len() {
            let index = u32::try_from(index).expect("node index fits u32");
            if let Some(node) = document.node(index) {
                self.dependencies
                    .extend(node_dependencies(document, topology, node, index));
            }
        }

        let sections = SectionText::build(document, topology);

        let mut covered = vec![false; document.nodes().len()];

        // A blocking dialog takes precedence over any landmark or form that
        // encloses it. Without the first pass an ancestor region marks the
        // dialog subtree covered, so an open consent sheet or promo has no
        // region and its dismiss control is not addressable.
        for dialogs_only in [true, false] {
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
                if (kind == RegionKind::Dialog) != dialogs_only {
                    continue;
                }

                let range = topology.subtree_range(index);
                let region_id = self.region(
                    kind,
                    name,
                    node.node_ref,
                    range,
                    &mut covered,
                    document,
                    topology,
                    &sections,
                    ax,
                );
                let _ = region_id;
            }
        }

        // Result grids are often wrapped in anonymous containers around
        // per-card groups. Those wrappers are not named regions, so without
        // this pass the cards would stay reachable as nodes but not as
        // entities. Group uncovered cards by parent and give each group a
        // list region; the scan skips nodes already covered above.
        let cards = card_roots(
            document,
            topology,
            0..u32::try_from(topology.len()).expect("node count fits u32"),
        );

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
            let mut has_region = false;
            let mut has_uncovered_entity = false;
            for candidate in topology.subtree_range(index) {
                if covered[candidate as usize] {
                    has_region = true;
                    continue;
                }
                let Some(candidate_node) = document.node(candidate) else {
                    continue;
                };
                if is_entity_root(candidate_node) || cards.contains(&candidate) {
                    has_uncovered_entity = true;
                }
            }
            if has_region && !has_uncovered_entity {
                // A structural wrapper around a named region must not become a
                // second residual region; that would duplicate entities and
                // actions. It still becomes one when it holds an entity that no
                // region covers, or the control would be reachable as a node
                // but not as an entity.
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
                &sections,
                ax,
            );
            let _ = region_id;
        }
        action_context::annotate(document, topology, &mut self.actions[first_action..]);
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
        sections: &SectionText,
        ax: &crate::state::AxForest,
    ) -> RegionId {
        let region_id = RegionId::new(self.next_region);
        self.next_region += 1;

        let mut entity_ids = Vec::new();
        let mut entity_ranges: Vec<(NodeIndex, NodeIndex)> = Vec::new();
        let cards = card_roots(document, topology, range.clone());
        for index in range.clone() {
            if covered[index as usize] {
                continue;
            }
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
            let card = cards.contains(&index);
            if !card && !is_entity_root(node) {
                continue;
            }
            let entity_range = topology.subtree_range(index);
            entity_ranges.push((entity_range.start, entity_range.end));
            let entity_id = self.entity(
                region_id,
                document,
                topology,
                sections,
                ax,
                index,
                entity_range,
                card,
            );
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
            entity_ids.push(self.entity(
                region_id,
                document,
                topology,
                sections,
                ax,
                range.start,
                entity_range,
                false,
            ));
        }

        let facts = region_facts(document, topology, range.start, kind);
        self.regions.push(Region {
            id: region_id,
            kind,
            name,
            node_ref,
            entities: entity_ids,
            facts,
        });
        region_id
    }

    #[allow(clippy::too_many_lines, clippy::too_many_arguments)]
    fn entity(
        &mut self,
        region: RegionId,
        document: &DocumentState,
        topology: &dyn Topology,
        sections: &SectionText,
        ax: &crate::state::AxForest,
        index: NodeIndex,
        range: std::ops::Range<NodeIndex>,
        card: bool,
    ) -> EntityId {
        let node = document.node(index).expect("entity node exists");
        let entity_id = EntityId::new(self.next_entity);
        self.next_entity += 1;
        let named = computed_name(document, topology, node);
        let mut label = named.as_ref().map(|(text, _)| text.clone());
        let mut label_provenance = named.as_ref().map_or_else(
            || Provenance::Rule("computed-name-missing".to_owned()),
            |(_, provenance)| provenance.clone(),
        );
        if card && let Some(card_label) = card_label(document, topology, index) {
            label = Some(card_label);
            label_provenance = Provenance::Rule("card-heading-or-first-text".to_owned());
        }
        let mut facts = BTreeMap::new();
        facts.insert(
            "label".to_owned(),
            Fact {
                value: label.clone().map_or(FactValue::Unknown, FactValue::Text),
                provenance: label_provenance,
            },
        );
        let mut text = text_content(document, topology, index);
        facts.insert(
            "text".to_owned(),
            Fact {
                value: if text.is_empty() {
                    FactValue::Unknown
                } else {
                    FactValue::Text(text.clone())
                },
                provenance: Provenance::Text,
            },
        );
        if node.node_name.eq_ignore_ascii_case("DT") {
            let signature = text.clone();
            if let Some((name, _)) = signature.split_once('(') {
                let name = name.trim();
                if !name.is_empty() && name.chars().count() <= 120 {
                    let name = name.to_owned();
                    text.clone_from(&name);
                    label = Some(name.clone());
                    label_provenance = Provenance::Rule("definition-term-name".to_owned());
                    facts.insert(
                        "label".to_owned(),
                        Fact {
                            value: FactValue::Text(name.clone()),
                            provenance: label_provenance.clone(),
                        },
                    );
                    facts.insert(
                        "text".to_owned(),
                        Fact {
                            value: FactValue::Text(name),
                            provenance: label_provenance.clone(),
                        },
                    );
                    facts.insert(
                        "signature".to_owned(),
                        Fact {
                            value: FactValue::Text(signature),
                            provenance: Provenance::Rule("definition-term-signature".to_owned()),
                        },
                    );
                }
            }
        }
        if label.as_deref() == Some(text.as_str())
            && text.chars().count() <= 120
            && let Some(context) = sections.context(index)
        {
            facts.insert(
                "context".to_owned(),
                Fact {
                    value: FactValue::Text(context.to_owned()),
                    provenance: Provenance::Rule("section-context".to_owned()),
                },
            );
        }
        if node.node_name.eq_ignore_ascii_case("DT")
            && let Some(parent) = topology.parent(index)
        {
            let siblings = topology.children(parent);
            if let Some(position) = siblings.iter().position(|sibling| *sibling == index) {
                for sibling in &siblings[position + 1..] {
                    let Some(candidate) = document.node(*sibling) else {
                        continue;
                    };
                    if candidate.node_name.eq_ignore_ascii_case("DT") {
                        break;
                    }
                    if candidate.node_name.eq_ignore_ascii_case("DD") {
                        let definition = text_content_limited(document, topology, *sibling, 400);
                        if !definition.is_empty() {
                            facts.insert(
                                "definition".to_owned(),
                                Fact {
                                    value: FactValue::Text(definition),
                                    provenance: Provenance::Rule("definition-list".to_owned()),
                                },
                            );
                        }
                        break;
                    }
                }
            }
        }
        if node.node_name.eq_ignore_ascii_case("SELECT") {
            facts.insert(
                "options".to_owned(),
                Fact {
                    value: FactValue::Options(select_options(document, topology, index)),
                    provenance: Provenance::Rule("select-options".to_owned()),
                },
            );
        }
        if card {
            facts.insert(
                "card".to_owned(),
                Fact {
                    value: FactValue::Bool(true),
                    provenance: Provenance::Rule("repeated-sibling".to_owned()),
                },
            );
            let amounts = prices_in_text(&text);
            let price = if amounts.len() == 1 {
                FactValue::Text(amounts[0].clone())
            } else {
                FactValue::Unknown
            };
            facts.insert(
                "price".to_owned(),
                Fact {
                    value: price,
                    provenance: Provenance::Rule("currency-text".to_owned()),
                },
            );
            if !amounts.is_empty() {
                facts.insert(
                    "prices".to_owned(),
                    Fact {
                        value: FactValue::Text(amounts.join(" | ")),
                        provenance: Provenance::Rule("currency-text".to_owned()),
                    },
                );
            }
            if let Some(labels) = short_labels(document, topology, index, label.as_deref()) {
                facts.insert(
                    "labels".to_owned(),
                    Fact {
                        value: FactValue::Text(labels),
                        provenance: Provenance::Text,
                    },
                );
            }
        }
        for attribute in [
            "value",
            "placeholder",
            "href",
            "role",
            "type",
            "name",
            "readonly",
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
        if let Some(ax_id) = &node.ax_node_id
            && let Some(ax_node) = ax
                .by_id_in(document.target(), document.frame(), ax_id)
                .or_else(|| ax.by_id(ax_id))
        {
            for (property, name) in [
                ("checked", "checked"),
                ("selected", "selected"),
                ("expanded", "expanded"),
                ("pressed", "pressed"),
                ("value", "value"),
            ] {
                if let Some(value) = ax_node.properties.get(property)
                    && let Some(value) = ax_fact(property, value)
                {
                    facts.insert(
                        name.to_owned(),
                        Fact {
                            value,
                            provenance: Provenance::Rule("accessibility-property".to_owned()),
                        },
                    );
                }
            }
        }
        if node.has_live_value() {
            facts.remove("value");
            if let Some((value, provenance)) = live_control_value(node) {
                facts.insert(
                    "value".to_owned(),
                    Fact {
                        value: FactValue::Text(value.to_owned()),
                        provenance,
                    },
                );
            }
        }
        let disabled = disabled_reason(document, topology, index).is_some()
            || node
                .attributes
                .get("disabled")
                .is_some_and(|value| value != "false")
            || node
                .attributes
                .get("aria-disabled")
                .is_some_and(|value| value == "true");
        let disabled_fact = if disabled {
            FactValue::Bool(true)
        } else if is_form_control(node) || node.attributes.contains_key("aria-disabled") {
            FactValue::Bool(false)
        } else {
            FactValue::Unknown
        };
        facts.insert(
            "disabled".to_owned(),
            Fact {
                value: disabled_fact,
                provenance: Provenance::Attribute("disabled".to_owned()),
            },
        );
        let (visibility, visibility_provenance) = visibility_fact(node);
        facts.insert(
            "click_listener".to_owned(),
            Fact {
                value: node
                    .click_listener
                    .map_or(FactValue::Unknown, FactValue::Bool),
                provenance: Provenance::Rule("adapter-observed-click-listener".to_owned()),
            },
        );
        facts.insert(
            "visibility".to_owned(),
            Fact {
                value: visibility,
                provenance: visibility_provenance,
            },
        );
        facts.insert(
            "viewport".to_owned(),
            Fact {
                value: FactValue::Unknown,
                provenance: Provenance::Rule("viewport-not-captured".to_owned()),
            },
        );
        let ax = self
            .ax_participation
            .get(&node.node_ref)
            .copied()
            .unwrap_or(AxParticipation::Unobserved);
        facts.insert(
            "ax".to_owned(),
            Fact {
                value: FactValue::Text(
                    match ax {
                        AxParticipation::Included => "included",
                        AxParticipation::Ignored => "ignored",
                        AxParticipation::Mismatched => "mismatched",
                        AxParticipation::Unobserved => "unobserved",
                    }
                    .to_owned(),
                ),
                provenance: Provenance::Rule("accessibility".to_owned()),
            },
        );
        facts.insert(
            "attached".to_owned(),
            Fact {
                value: FactValue::Bool(true),
                provenance: Provenance::Rule("captured-tree".to_owned()),
            },
        );
        facts.insert(
            "detached".to_owned(),
            Fact {
                value: FactValue::Bool(false),
                provenance: Provenance::Rule("captured-tree".to_owned()),
            },
        );
        if let Some(value) = node.attributes.get("checked") {
            facts.insert(
                "checked".to_owned(),
                Fact {
                    value: FactValue::Bool(value != "false"),
                    provenance: Provenance::Attribute("checked".to_owned()),
                },
            );
        }
        for attribute in [
            "required",
            "min",
            "max",
            "minlength",
            "maxlength",
            "pattern",
            "step",
            "aria-expanded",
            "aria-pressed",
            "aria-checked",
            "aria-current",
            "aria-live",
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
        if let Some(value) = node.attributes.get("aria-busy") {
            facts.insert(
                "busy".to_owned(),
                Fact {
                    value: FactValue::Bool(value == "true"),
                    provenance: Provenance::Attribute("aria-busy".to_owned()),
                },
            );
        }
        if let Some(value) = node.attributes.get("aria-invalid") {
            facts.insert(
                "invalid".to_owned(),
                Fact {
                    value: FactValue::Bool(value == "true"),
                    provenance: Provenance::Attribute("aria-invalid".to_owned()),
                },
            );
        }
        if let Some(value) = node
            .attributes
            .get("selected")
            .or_else(|| node.attributes.get("aria-selected"))
        {
            facts.insert(
                "selected".to_owned(),
                Fact {
                    value: FactValue::Bool(value != "false"),
                    provenance: Provenance::Attribute("selected".to_owned()),
                },
            );
        }
        if let Some(error) = error_text(document, topology, node) {
            facts.insert(
                "error".to_owned(),
                Fact {
                    value: FactValue::Text(truncate(error, 2000)),
                    provenance: Provenance::Rule("error-message".to_owned()),
                },
            );
        }
        if node.node_name.eq_ignore_ascii_case("TR") {
            let key = node
                .attributes
                .get("data-key")
                .cloned()
                .or_else(|| {
                    range
                        .clone()
                        .filter_map(|index| document.node(index))
                        .find(|candidate| {
                            candidate.node_name.eq_ignore_ascii_case("TD")
                                || candidate.node_name.eq_ignore_ascii_case("TH")
                        })
                        .map(|cell| text_content(document, topology, node_index(document, cell)))
                })
                .filter(|key| !key.is_empty());
            facts.insert(
                "key".to_owned(),
                Fact {
                    value: key.map_or(FactValue::Unknown, FactValue::Text),
                    provenance: Provenance::Rule("row-key".to_owned()),
                },
            );
            let cells = topology
                .children(index)
                .into_iter()
                .filter_map(|child| document.node(child))
                .filter(|cell| {
                    cell.node_name.eq_ignore_ascii_case("TD")
                        || cell.node_name.eq_ignore_ascii_case("TH")
                })
                .map(|cell| text_content(document, topology, node_index(document, cell)))
                .filter(|text| !text.trim().is_empty())
                .collect::<Vec<_>>();
            if !cells.is_empty() {
                facts.insert(
                    "cells".to_owned(),
                    Fact {
                        value: FactValue::Text(truncate(cells.join(" | "), 2000)),
                        provenance: Provenance::Rule("table-cells".to_owned()),
                    },
                );
                if !row_is_header(document, topology, index) {
                    if let Some(headers) = table_headers(document, topology, index, cells.len()) {
                        if headers.iter().collect::<BTreeSet<_>>().len() == headers.len() {
                            let fields = headers
                                .iter()
                                .zip(cells.iter())
                                .map(|(header, value)| format!("{header}={value}"))
                                .collect::<Vec<_>>()
                                .join(" | ");
                            facts.insert(
                                "fields".to_owned(),
                                Fact {
                                    value: FactValue::Text(truncate(fields, 2000)),
                                    provenance: Provenance::Rule("table-fields".to_owned()),
                                },
                            );
                        }
                    }
                }
            }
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
            if action_node.layout.is_none()
                || hidden_by_self_or_ancestor(document, topology, action_index)
            {
                continue;
            }
            if disabled_reason(document, topology, action_index).is_some() {
                continue;
            }
            let Some(kind) = action_kind(action_node) else {
                continue;
            };
            let action_id = ActionId::new(self.next_action);
            self.next_action += 1;
            let (name, name_provenance) = computed_name(document, topology, action_node)
                .map_or_else(
                    || (String::new(), None),
                    |(text, source)| (text, Some(source)),
                );
            let role = role_of(action_node);
            let options = if action_node.node_name.eq_ignore_ascii_case("SELECT") {
                select_options(document, topology, action_index)
            } else {
                Vec::new()
            };
            self.actions.push(ProjectedAction {
                id: action_id,
                entity: entity_id,
                node_ref: action_node.node_ref,
                kind,
                role,
                name,
                name_provenance,
                heading: None,
                options,
            });
            action_ids.push(action_id);
        }

        let entity = Entity {
            id: entity_id,
            region,
            node_ref: node.node_ref,
            label,
            role: role_of(node),
            facts,
            actions: action_ids,
        };
        self.entities.push(entity);
        entity_id
    }

    fn finish(self, state: &CanonicalState) -> Projection {
        let mut global = Vec::new();
        for document in state.documents() {
            global.push(GlobalChange {
                kind: GlobalChangeKind::Page,
                scope: None,
                detail: format!(
                    "target {} frame {} {} ({})",
                    document.target(),
                    document.frame(),
                    document.title(),
                    document.url()
                ),
            });
        }
        for region in &self.regions {
            if region.kind == RegionKind::Dialog {
                global.push(GlobalChange {
                    kind: GlobalChangeKind::Dialog,
                    scope: None,
                    detail: region
                        .name
                        .clone()
                        .unwrap_or_else(|| format!("dialog region {}", region.id)),
                });
            }
        }
        for issue in state.issues() {
            global.push(GlobalChange {
                kind: match issue.kind {
                    CaptureIssueKind::FrameDetached | CaptureIssueKind::UnsupportedFrame => {
                        GlobalChangeKind::FrameLost
                    }
                    _ => GlobalChangeKind::Error,
                },
                scope: issue.scope.clone(),
                detail: issue.reason.clone(),
            });
        }
        for (scope, status) in state.scopes() {
            if !matches!(status.freshness(), Freshness::Observed { .. }) {
                global.push(GlobalChange {
                    kind: GlobalChangeKind::UnknownScope,
                    scope: Some(scope.clone()),
                    detail: format!(
                        "coverage {:?}, freshness {:?}",
                        status.coverage(),
                        status.freshness()
                    ),
                });
            }
        }
        let mut layout = BTreeMap::new();
        for document in state.documents() {
            for node in document.nodes() {
                if let Some(rect) = node.layout {
                    layout.insert(
                        node.node_ref.to_string(),
                        [
                            rect.x.to_bits(),
                            rect.y.to_bits(),
                            rect.width.to_bits(),
                            rect.height.to_bits(),
                        ],
                    );
                }
            }
        }
        Projection {
            algorithm: SemanticProjector::ALGORITHM.to_owned(),
            state_id: self.state_id,
            regions: self.regions,
            entities: self.entities,
            actions: self.actions,
            residual: self.residual,
            dependencies: self.dependencies.into_iter().collect(),
            nodes: self.nodes,
            global,
            layout,
            fact_omissions: BTreeMap::new(),
        }
    }
}

fn node_dependencies(
    document: &DocumentState,
    topology: &dyn Topology,
    node: &DomNode,
    index: NodeIndex,
) -> Vec<Dependency> {
    let mut dependencies = Vec::new();
    for (attribute, kind) in [
        ("aria-labelledby", DependencyKind::LabelledBy),
        ("aria-describedby", DependencyKind::DescribedBy),
        ("aria-controls", DependencyKind::Controls),
        ("aria-errormessage", DependencyKind::ErrorMessage),
    ] {
        let Some(ids) = node.attributes.get(attribute) else {
            continue;
        };
        for id in ids.split_whitespace() {
            if let Some(target) = by_id(document, id) {
                dependencies.push(Dependency {
                    node: node.node_ref,
                    depends_on: target.node_ref,
                    kind,
                });
            }
        }
    }

    if node.node_name.eq_ignore_ascii_case("LABEL")
        && let Some(target_id) = node.attributes.get("for")
        && let Some(target) = by_id(document, target_id)
    {
        dependencies.push(Dependency {
            node: target.node_ref,
            depends_on: node.node_ref,
            kind: DependencyKind::LabelFor,
        });
    }

    if let Some(form_id) = node.attributes.get("form")
        && let Some(form) = by_id(document, form_id)
    {
        dependencies.push(Dependency {
            node: node.node_ref,
            depends_on: form.node_ref,
            kind: DependencyKind::FormOwner,
        });
    }

    if is_labelable(node) {
        let mut current = index;
        while let Some(parent) = topology.parent(current) {
            current = parent;
            let Some(ancestor) = document.node(current) else {
                break;
            };
            if ancestor.node_name.eq_ignore_ascii_case("LABEL") {
                dependencies.push(Dependency {
                    node: node.node_ref,
                    depends_on: ancestor.node_ref,
                    kind: DependencyKind::AncestorLabel,
                });
                break;
            }
        }
    }

    dependencies
}

fn by_id<'a>(document: &'a DocumentState, id: &str) -> Option<&'a DomNode> {
    document
        .index_of_id(id)
        .and_then(|index| document.node(index))
}

fn is_labelable(node: &DomNode) -> bool {
    matches!(
        node.node_name.to_ascii_lowercase().as_str(),
        "input" | "select" | "textarea" | "button" | "meter" | "output" | "progress"
    )
}

fn declared_rows(root: &DomNode) -> (FactValue, Provenance) {
    if let Some(value) = root
        .attributes
        .get("aria-rowcount")
        .and_then(|value| value.parse::<u64>().ok())
    {
        return (
            FactValue::Count(Count::Exact(value)),
            Provenance::Attribute("aria-rowcount".to_owned()),
        );
    }
    if let Some(value) = root
        .attributes
        .get("aria-setsize")
        .and_then(|value| value.parse::<u64>().ok())
    {
        return (
            FactValue::Count(Count::LowerBound(value)),
            Provenance::Attribute("aria-setsize".to_owned()),
        );
    }
    if let Some(value) = root
        .attributes
        .get("data-row-count")
        .and_then(|value| value.parse::<u64>().ok())
    {
        return (
            FactValue::Count(Count::Estimated(value)),
            Provenance::Attribute("data-row-count".to_owned()),
        );
    }
    (
        FactValue::Unknown,
        Provenance::Rule("row-count-missing".to_owned()),
    )
}

#[allow(clippy::too_many_lines)]
fn region_facts(
    document: &DocumentState,
    topology: &dyn Topology,
    index: NodeIndex,
    kind: RegionKind,
) -> BTreeMap<String, Fact> {
    let mut facts = BTreeMap::new();
    let Some(root) = document.node(index) else {
        return facts;
    };
    let range = topology.subtree_range(index);
    let descendants = || range.clone().filter_map(|index| document.node(index));

    match kind {
        RegionKind::Table => {
            let rows = descendants()
                .filter(|node| {
                    node.node_name.eq_ignore_ascii_case("TR")
                        || node
                            .attributes
                            .get("role")
                            .is_some_and(|role| role == "row")
                })
                .count();
            facts.insert(
                "rows_captured".to_owned(),
                Fact {
                    value: FactValue::Count(Count::Exact(u64::try_from(rows).unwrap_or(u64::MAX))),
                    provenance: Provenance::Rule("table-rows".to_owned()),
                },
            );
            let (declared, declared_provenance) = declared_rows(root);
            facts.insert(
                "rows_declared".to_owned(),
                Fact {
                    value: declared,
                    provenance: declared_provenance,
                },
            );
            let pagination = descendants()
                .filter_map(|node| {
                    node.attributes
                        .get("rel")
                        .filter(|rel| rel.contains("next") || rel.contains("prev"))
                        .cloned()
                        .or_else(|| {
                            node.attributes.get("aria-label").and_then(|label| {
                                let lower = label.to_ascii_lowercase();
                                (lower.contains("next")
                                    || lower.contains("previous")
                                    || lower.contains("page"))
                                .then(|| label.clone())
                            })
                        })
                })
                .collect::<Vec<_>>();
            if !pagination.is_empty() {
                facts.insert(
                    "pagination".to_owned(),
                    Fact {
                        value: FactValue::Text(pagination.join(" | ")),
                        provenance: Provenance::Rule("pagination-links".to_owned()),
                    },
                );
            }
        }
        RegionKind::Dialog => {
            let text = text_content(document, topology, index);
            if !text.is_empty() {
                facts.insert(
                    "text".to_owned(),
                    Fact {
                        value: FactValue::Text(truncate(text, 4000)),
                        provenance: Provenance::Text,
                    },
                );
            }
            if let Some(modal) = root.attributes.get("aria-modal") {
                facts.insert(
                    "modal".to_owned(),
                    Fact {
                        value: FactValue::Bool(modal == "true"),
                        provenance: Provenance::Attribute("aria-modal".to_owned()),
                    },
                );
            }
        }
        RegionKind::Form => {
            let invalid = descendants()
                .filter(|node| {
                    node.attributes
                        .get("aria-invalid")
                        .is_some_and(|value| value == "true")
                })
                .count();
            facts.insert(
                "invalid_fields".to_owned(),
                Fact {
                    value: FactValue::Number(i64::try_from(invalid).unwrap_or(i64::MAX)),
                    provenance: Provenance::Rule("form-invalid-fields".to_owned()),
                },
            );
            let errors = descendants()
                .filter(|node| {
                    node.attributes
                        .get("role")
                        .is_some_and(|role| role == "alert")
                        || node.attributes.get("class").is_some_and(|class| {
                            let class = class.to_ascii_lowercase();
                            class.contains("error") || class.contains("invalid")
                        })
                        || node.attributes.get("id").is_some_and(|id| {
                            let id = id.to_ascii_lowercase();
                            id.contains("error") || id.contains("invalid")
                        })
                })
                .map(|node| {
                    node.attributes
                        .get("aria-label")
                        .cloned()
                        .unwrap_or_else(|| {
                            text_content(document, topology, node_index(document, node))
                        })
                })
                .filter(|text| !text.is_empty())
                .collect::<Vec<_>>();
            if !errors.is_empty() {
                facts.insert(
                    "errors".to_owned(),
                    Fact {
                        value: FactValue::Text(truncate(errors.join(" | "), 4000)),
                        provenance: Provenance::Rule("form-errors".to_owned()),
                    },
                );
            }
        }
        RegionKind::List => {
            let items = descendants()
                .filter(|node| {
                    node.node_name.eq_ignore_ascii_case("LI")
                        || node
                            .attributes
                            .get("role")
                            .is_some_and(|role| role == "listitem")
                })
                .count();
            facts.insert(
                "items_captured".to_owned(),
                Fact {
                    value: FactValue::Number(i64::try_from(items).unwrap_or(i64::MAX)),
                    provenance: Provenance::Rule("list-items".to_owned()),
                },
            );
        }
        RegionKind::Landmark | RegionKind::Group | RegionKind::Residual => {}
    }
    facts
}

fn truncate(mut text: String, limit: usize) -> String {
    if text.chars().count() <= limit {
        return text;
    }
    text = text.chars().take(limit).collect();
    text.push('…');
    text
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
        .or_else(|| aria_labelledby(document, topology, node))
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

/// Interprets one accessibility property as a decision fact.
fn ax_fact(property: &str, value: &str) -> Option<FactValue> {
    match property {
        "value" => (!value.is_empty()).then(|| FactValue::Text(value.to_owned())),
        _ => match value {
            "true" => Some(FactValue::Bool(true)),
            "false" => Some(FactValue::Bool(false)),
            "mixed" => Some(FactValue::Text("mixed".to_owned())),
            _ => None,
        },
    }
}

fn node_index(document: &DocumentState, node: &DomNode) -> NodeIndex {
    document
        .index_of(node.node_ref)
        .expect("node belongs to document")
}

fn aria_labelledby(
    document: &DocumentState,
    topology: &dyn Topology,
    node: &DomNode,
) -> Option<String> {
    let ids = node.attributes.get("aria-labelledby")?;
    let mut parts = Vec::new();
    for id in ids.split_whitespace() {
        let Some(index) = document.index_of_id(id) else {
            continue;
        };
        let text = text_content(document, topology, index);
        if !text.trim().is_empty() {
            parts.push(text.trim().to_owned());
        }
    }
    (!parts.is_empty()).then(|| parts.join(" "))
}

fn row_is_header(document: &DocumentState, topology: &dyn Topology, index: NodeIndex) -> bool {
    let cells = topology
        .children(index)
        .into_iter()
        .filter_map(|child| document.node(child))
        .filter(|cell| {
            cell.node_name.eq_ignore_ascii_case("TD") || cell.node_name.eq_ignore_ascii_case("TH")
        })
        .collect::<Vec<_>>();
    if !cells.is_empty()
        && cells
            .iter()
            .all(|cell| cell.node_name.eq_ignore_ascii_case("TH"))
    {
        return true;
    }
    let mut current = topology.parent(index);
    while let Some(node_index) = current {
        let Some(node) = document.node(node_index) else {
            break;
        };
        if node.node_name.eq_ignore_ascii_case("THEAD") {
            return true;
        }
        if node.node_name.eq_ignore_ascii_case("TABLE") {
            break;
        }
        current = topology.parent(node_index);
    }
    false
}

fn header_text(document: &DocumentState, topology: &dyn Topology, index: NodeIndex) -> String {
    for candidate in topology.subtree_range(index) {
        let Some(node) = document.node(candidate) else {
            continue;
        };
        if let Some(value) = text_value(node) {
            let text = value.trim();
            if !text.is_empty() {
                return text.to_owned();
            }
        }
    }
    text_content(document, topology, index)
}

#[allow(
    clippy::too_many_lines,
    reason = "multi-row table header normalization keeps the width and group rules together"
)]
fn table_headers(
    document: &DocumentState,
    topology: &dyn Topology,
    index: NodeIndex,
    width: usize,
) -> Option<Vec<String>> {
    let mut current = topology.parent(index);
    let table = loop {
        let node_index = current?;
        let node = document.node(node_index)?;
        if node.node_name.eq_ignore_ascii_case("TABLE") {
            break node_index;
        }
        current = topology.parent(node_index);
    };
    let current_cells = topology
        .children(index)
        .into_iter()
        .filter_map(|child| document.node(child))
        .filter(|cell| {
            cell.node_name.eq_ignore_ascii_case("TD") || cell.node_name.eq_ignore_ascii_case("TH")
        })
        .collect::<Vec<_>>();
    let has_row_header = current_cells.first().is_some_and(|cell| {
        cell.node_name.eq_ignore_ascii_case("TH")
            && current_cells
                .iter()
                .skip(1)
                .any(|cell| cell.node_name.eq_ignore_ascii_case("TD"))
    });
    let range = topology.subtree_range(table);
    let mut header_rows: Vec<Vec<(String, usize)>> = Vec::new();
    for candidate in range {
        if candidate >= index {
            break;
        }
        let Some(row) = document.node(candidate) else {
            continue;
        };
        if !row.node_name.eq_ignore_ascii_case("TR")
            || !row_is_header(document, topology, candidate)
        {
            continue;
        }
        let cells = topology
            .children(candidate)
            .into_iter()
            .filter_map(|child| document.node(child))
            .filter(|cell| {
                cell.node_name.eq_ignore_ascii_case("TD")
                    || cell.node_name.eq_ignore_ascii_case("TH")
            })
            .collect::<Vec<_>>();
        let entries = cells
            .iter()
            .map(|cell| {
                let span = cell
                    .attributes
                    .get("colspan")
                    .and_then(|value| value.parse::<usize>().ok())
                    .unwrap_or(1)
                    .max(1);
                (
                    header_text(document, topology, node_index(document, cell)),
                    span,
                )
            })
            .collect::<Vec<_>>();
        header_rows.push(entries);
    }
    let target = if has_row_header {
        width.saturating_sub(1)
    } else {
        width
    };
    let sub_pos = header_rows
        .iter()
        .rposition(|row| row.len() == target)
        .or_else(|| header_rows.iter().rposition(|row| row.len() == width))?;
    let sub = &header_rows[sub_pos];
    let mut names = sub.iter().map(|(text, _)| text.clone()).collect::<Vec<_>>();
    let mut leading = None;
    if sub_pos > 0 {
        let group = &header_rows[sub_pos - 1];
        let mut expanded = Vec::new();
        for (text, span) in group {
            for _ in 0..*span {
                expanded.push(text.clone());
            }
        }
        if expanded.len() == names.len() + 1 && has_row_header {
            leading = expanded.first().cloned();
            expanded.remove(0);
        }
        if expanded.len() == names.len() {
            for (name, group) in names.iter_mut().zip(expanded.iter()) {
                if !group.trim().is_empty() && group != name {
                    *name = format!("{group} {name}");
                }
            }
        }
    }
    if has_row_header {
        if leading.is_none() {
            leading = header_rows
                .first()
                .and_then(|row| row.first().map(|(text, _)| text.clone()));
        }
        if let Some(leading) = leading {
            names.insert(0, leading);
        }
    }
    (names.len() == width).then_some(names)
}

fn is_entity_root(node: &DomNode) -> bool {
    let tag = node.node_name.to_ascii_lowercase();
    matches!(
        tag.as_str(),
        "tr" | "li" | "dt" | "option" | "input" | "select" | "textarea" | "button" | "a"
    ) || action_kind(node).is_some()
        || node.attributes.get("role").is_some_and(|role| {
            matches!(
                role.as_str(),
                "row" | "listitem" | "button" | "link" | "checkbox" | "textbox" | "combobox"
            )
        })
}

/// Card roots in document order.
///
/// Sites build result grids in many ways, so the rule is structural: at least
/// three siblings with the same tag and class, each a block container with
/// media and enough text to carry a record. Nothing here knows a site, a
/// selector, or a class value.
fn card_roots(
    document: &DocumentState,
    topology: &dyn Topology,
    range: std::ops::Range<NodeIndex>,
) -> BTreeSet<NodeIndex> {
    let mut roots = BTreeSet::new();
    for parent in range {
        let children = topology.children(parent);
        if children.len() < 3 || children.len() > 200 {
            continue;
        }
        let mut groups: BTreeMap<(String, String), Vec<NodeIndex>> = BTreeMap::new();
        for child in children {
            let Some(node) = document.node(child) else {
                continue;
            };
            if !is_card_container(node) {
                continue;
            }
            let Some(class) = node.attributes.get("class") else {
                continue;
            };
            if class.trim().is_empty() {
                continue;
            }
            groups
                .entry((node.node_name.to_ascii_lowercase(), class.clone()))
                .or_default()
                .push(child);
        }
        for members in groups.into_values() {
            if members.len() >= 3
                && members
                    .iter()
                    .all(|index| is_card_member(document, topology, *index))
            {
                roots.extend(members);
            }
        }
    }
    roots
}

fn is_card_container(node: &DomNode) -> bool {
    node.node_type == NodeType::Element
        && matches!(
            node.node_name.to_ascii_lowercase().as_str(),
            "div" | "section" | "article"
        )
        && !node.attributes.contains_key("aria-hidden")
}

fn is_card_member(document: &DocumentState, topology: &dyn Topology, index: NodeIndex) -> bool {
    let mut has_media = false;
    let mut text_len = 0_usize;
    for candidate in topology.subtree_range(index) {
        let Some(node) = document.node(candidate) else {
            continue;
        };
        if node.node_type == NodeType::Element {
            let tag = node.node_name.to_ascii_lowercase();
            has_media |= tag == "img"
                || tag == "picture"
                || tag == "video"
                || tag == "button"
                || (tag == "a" && node.attributes.contains_key("href"));
        }
        if let Some(value) = text_value(node) {
            text_len = text_len.saturating_add(normalize(value).chars().count());
        }
    }
    has_media && text_len >= 40
}

fn card_label(
    document: &DocumentState,
    topology: &dyn Topology,
    index: NodeIndex,
) -> Option<String> {
    let mut heading = None;
    for candidate in topology.subtree_range(index) {
        let Some(node) = document.node(candidate) else {
            continue;
        };
        if is_heading(node) {
            let text = text_content(document, topology, candidate);
            if !text.is_empty() {
                heading = Some(text);
                break;
            }
        }
    }
    heading.or_else(|| first_leaf_text(document, topology, index))
}

pub(crate) fn is_heading(node: &DomNode) -> bool {
    node.node_type == NodeType::Element
        && (matches!(
            node.node_name.to_ascii_lowercase().as_str(),
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6"
        ) || node
            .attributes
            .get("role")
            .is_some_and(|role| role == "heading"))
}

fn first_leaf_text(
    document: &DocumentState,
    topology: &dyn Topology,
    index: NodeIndex,
) -> Option<String> {
    for candidate in topology.subtree_range(index) {
        if !is_text_leaf(document, topology, candidate) {
            continue;
        }
        let text = text_content(document, topology, candidate);
        if text.chars().count() >= 2 {
            return Some(truncate(text, 120));
        }
    }
    None
}

fn is_text_leaf(document: &DocumentState, topology: &dyn Topology, index: NodeIndex) -> bool {
    let Some(node) = document.node(index) else {
        return false;
    };
    if node.node_type != NodeType::Element {
        return false;
    }
    if matches!(
        node.node_name.to_ascii_lowercase().as_str(),
        "style" | "script" | "noscript" | "template"
    ) {
        return false;
    }
    !topology.children(index).iter().any(|child| {
        document
            .node(*child)
            .is_some_and(|child| child.node_type == NodeType::Element)
    })
}

/// Short leaf texts in a card, in document order.
///
/// These are observed labels such as a cancellation note or a meal plan. The
/// projection does not claim to understand them; it keeps them so a decision
/// can read them without a raw page-text fallback.
fn short_labels(
    document: &DocumentState,
    topology: &dyn Topology,
    index: NodeIndex,
    label: Option<&str>,
) -> Option<String> {
    let mut labels: Vec<String> = Vec::new();
    for candidate in topology.subtree_range(index) {
        if !is_text_leaf(document, topology, candidate) {
            continue;
        }
        let text = text_content(document, topology, candidate);
        let length = text.chars().count();
        if !(2..=60).contains(&length) || !prices_in_text(&text).is_empty() {
            continue;
        }
        if label.is_some_and(|label| label == text) {
            continue;
        }
        if !labels.contains(&text) {
            labels.push(text);
        }
        if labels.len() == 10 {
            break;
        }
    }
    (!labels.is_empty()).then(|| truncate(labels.join(" | "), 400))
}

/// Currency amounts in observed text, in document order.
///
/// Only a decimal amount next to a currency symbol or ISO code is accepted. A
/// single amount becomes `price`; several stay in `prices` and `price` stays
/// unknown rather than picking one of them.
fn prices_in_text(text: &str) -> Vec<String> {
    const SYMBOLS: [char; 7] = ['€', '£', '$', '¥', '₩', '₹', '₽'];
    const CODES: [&str; 10] = [
        "usd", "eur", "jpy", "gbp", "aud", "cad", "cny", "krw", "inr", "rub",
    ];
    let chars: Vec<char> = text.chars().collect();
    let mut found: Vec<String> = Vec::new();
    for (start, character) in chars.iter().enumerate() {
        if !SYMBOLS.contains(character) {
            continue;
        }
        let mut cursor = start + 1;
        while chars.get(cursor).is_some_and(|next| next.is_whitespace()) {
            cursor += 1;
        }
        if !chars.get(cursor).is_some_and(char::is_ascii_digit) {
            continue;
        }
        let end = amount_end(&chars, cursor);
        let amount: String = chars[cursor..end].iter().collect();
        let value = format!("{character}{amount}");
        if !found.contains(&value) {
            found.push(value);
        }
        if found.len() == 5 {
            return found;
        }
    }
    let tokens: Vec<&str> = text.split_whitespace().collect();
    for (position, token) in tokens.iter().enumerate() {
        if !CODES.contains(&token.to_ascii_lowercase().as_str()) || position == 0 {
            continue;
        }
        let amount = tokens[position - 1]
            .trim_matches(|value: char| !value.is_ascii_digit() && value != '.' && value != ',');
        if amount.is_empty() || !amount.chars().any(|value| value.is_ascii_digit()) {
            continue;
        }
        let value = format!("{amount} {token}");
        if !found.contains(&value) {
            found.push(value);
        }
        if found.len() == 5 {
            break;
        }
    }
    found
}

fn amount_end(chars: &[char], start: usize) -> usize {
    let mut end = start;
    while let Some(value) = chars.get(end) {
        if value.is_ascii_digit() || matches!(value, ',' | '.' | '\'') {
            end += 1;
        } else {
            break;
        }
    }
    while end > start && matches!(chars.get(end - 1), Some(',' | '.' | '\'')) {
        end -= 1;
    }
    end
}

fn error_text(document: &DocumentState, topology: &dyn Topology, node: &DomNode) -> Option<String> {
    for attribute in ["aria-errormessage", "aria-describedby"] {
        let Some(ids) = node.attributes.get(attribute) else {
            continue;
        };
        for id in ids.split_whitespace() {
            let Some(target) = by_id(document, id) else {
                continue;
            };
            let looks_like_error = target
                .attributes
                .get("role")
                .is_some_and(|role| role == "alert")
                || target.attributes.get("class").is_some_and(|class| {
                    let class = class.to_ascii_lowercase();
                    class.contains("error") || class.contains("invalid")
                })
                || target.attributes.get("id").is_some_and(|id| {
                    let id = id.to_ascii_lowercase();
                    id.contains("error") || id.contains("invalid")
                });
            if !looks_like_error {
                continue;
            }
            let text = text_content(document, topology, node_index(document, target));
            if !text.is_empty() {
                return Some(text);
            }
        }
    }
    None
}

fn hidden_by_self_or_ancestor(
    document: &DocumentState,
    topology: &dyn Topology,
    index: NodeIndex,
) -> bool {
    let mut current = Some(index);
    while let Some(node_index) = current {
        let Some(node) = document.node(node_index) else {
            return false;
        };
        if matches!(visibility_fact(node).0, FactValue::Text(value) if value == "hidden") {
            return true;
        }
        current = topology.parent(node_index);
    }
    false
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

/// A pointer address within a listener, not a new action capability.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChildAddress {
    /// Projected listener.
    pub action: ActionId,
    /// Original listener node.
    pub parent: NodeRef,
    /// Physical hit target.
    pub child: NodeRef,
    /// Exact declared label or the unique trimmed text of a plain list item.
    pub label: String,
    /// Text addresses require absence of an explicit label at every sample.
    pub by_text: bool,
    /// Direct text content, also checked on the live node.
    pub text: String,
    /// Current-item declaration, if present.
    pub current: Option<String>,
}

// Count hidden and nested lookalikes before checking leaf eligibility.
// Unlike display text, DOM textContent does not insert spaces between nodes.
fn unique_list_item(
    doc: &DocumentState,
    tree: &dyn Topology,
    children: &[NodeIndex],
    label: &str,
) -> Option<NodeIndex> {
    let mut found = None;
    for &i in children {
        let n = doc.node(i)?;
        if n.node_type != NodeType::Element {
            continue;
        }
        if n.attributes
            .get("aria-label")
            .is_some_and(|s| s.trim() == label)
        {
            return None;
        }
        let text = tree
            .subtree_range(i)
            .filter_map(|j| doc.node(j))
            .filter(|n| n.node_type == NodeType::Text)
            .filter_map(|n| n.node_value.as_deref())
            .collect::<String>();
        if text.trim() == label {
            if found.is_some()
                || !n.node_name.eq_ignore_ascii_case("li")
                || ["role", "aria-labelledby", "tabindex", "aria-label"]
                    .iter()
                    .any(|k| n.attributes.contains_key(*k))
            {
                return None;
            }
            found = Some(i);
        }
    }
    found
}

/// Search only on request. Count duplicates before eligibility filtering.
#[must_use]
pub fn child_addresses(
    state: &CanonicalState,
    projection: &Projection,
    label: &str,
) -> Vec<ChildAddress> {
    let mut result = Vec::new();
    if state.id() != projection.state_id || label.trim().is_empty() || label.len() > 400 {
        return result;
    }
    for doc in state.documents() {
        let tree = doc.topology();
        for action in &projection.actions {
            let Some(parent) = doc.index_of(action.node_ref) else {
                continue;
            };
            let Some(owner) = doc.node(parent) else {
                continue;
            };
            if action.kind != ProjectionActionKind::Click
                || owner.click_listener != Some(true)
                || action.role != "generic"
                || owner.attributes.contains_key("href")
            {
                continue;
            }
            let children = tree.children(parent);
            let mut labels = std::collections::BTreeMap::new();
            let plain = match owner.node_name.to_ascii_lowercase().as_str() {
                "ul" | "ol" => unique_list_item(doc, &tree, &children, label),
                _ => None,
            };
            for &i in &children {
                if let Some(name) = doc.node(i).and_then(|n| n.attributes.get("aria-label")) {
                    *labels.entry(name).or_insert(0usize) += 1;
                }
            }
            for i in children {
                let Some(n) = doc.node(i) else { continue };
                let declared = n.attributes.get("aria-label");
                let name = match declared {
                    Some(name)
                        if labels.get(name) == Some(&1)
                            && n.attributes
                                .get("tabindex")
                                .is_some_and(|s| s.parse::<u16>().is_ok()) =>
                    {
                        name.as_str()
                    }
                    None if plain == Some(i) => label,
                    _ => continue,
                };
                if name.trim().is_empty()
                    || name.len() > 400
                    || action_kind(n).is_some()
                    || !n.layout.is_some_and(|r| r.width > 0. && r.height > 0.)
                    || hidden_by_self_or_ancestor(doc, &tree, i)
                    || disabled_reason(doc, &tree, i).is_some()
                    || std::iter::successors(Some(i), |&j| tree.parent(j)).any(|j| {
                        doc.node(j).is_some_and(|a| {
                            ["inert", "disabled", "href", "contenteditable"]
                                .iter()
                                .any(|k| a.attributes.contains_key(*k))
                                || a.attributes
                                    .get("aria-disabled")
                                    .is_some_and(|v| v.eq_ignore_ascii_case("true"))
                        })
                    })
                {
                    continue;
                }
                let Some(text) = leaf_content(doc, &tree, i) else {
                    continue;
                };
                if (declared.is_none() || label != name) && text.trim() != label {
                    continue;
                }
                result.push(ChildAddress {
                    action: action.id,
                    parent: owner.node_ref,
                    child: n.node_ref,
                    label: name.to_owned(),
                    by_text: declared.is_none(),
                    text,
                    current: n.attributes.get("aria-current").cloned(),
                });
            }
        }
    }
    result
}

fn leaf_content(doc: &DocumentState, tree: &dyn Topology, index: NodeIndex) -> Option<String> {
    let mut text = String::new();
    for i in tree.children(index) {
        let n = doc.node(i)?;
        match n.node_type {
            NodeType::Element => return None,
            NodeType::Text => text.push_str(n.node_value.as_deref()?),
            _ => {}
        }
        if text.len() > 400 {
            return None;
        }
    }
    Some(text)
}

fn action_kind(node: &DomNode) -> Option<ProjectionActionKind> {
    let tag = node.node_name.to_ascii_lowercase();
    let kind = match tag.as_str() {
        "button" => Some(ProjectionActionKind::Click),
        "a" if node.attributes.contains_key("href") => Some(ProjectionActionKind::Click),
        "input" => match node.attributes.get("type").map(String::as_str) {
            Some(ty) if ty.eq_ignore_ascii_case("file") => Some(ProjectionActionKind::Upload),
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
                "combobox" if matches!(tag.as_str(), "input" | "textarea") => {
                    Some(ProjectionActionKind::Fill)
                }
                "combobox" | "menuitem" | "switch" => Some(ProjectionActionKind::Click),
                "textbox" | "searchbox" => Some(ProjectionActionKind::Fill),
                _ => None,
            }),
    };
    // A readonly text entry cannot take typed input; the only action a user
    // has is to click it, which is how a date or autocomplete picker opens.
    if kind == Some(ProjectionActionKind::Fill)
        && matches!(tag.as_str(), "input" | "textarea")
        && node.attributes.contains_key("readonly")
    {
        return Some(ProjectionActionKind::Click);
    }
    kind.or_else(|| {
        (node.node_type == NodeType::Element && node.click_listener == Some(true))
            .then_some(ProjectionActionKind::Click)
    })
    .or_else(|| {
        (node.node_type == NodeType::Element
            && (node
                .attributes
                .get("draggable")
                .is_some_and(|s| s.eq_ignore_ascii_case("true"))
                || [
                    "ondrop",
                    "ondragover",
                    "onmouseenter",
                    "onmouseover",
                    "onpointerenter",
                    "onpointerover",
                ]
                .iter()
                .any(|key| node.attributes.contains_key(*key))))
        .then_some(ProjectionActionKind::Pointer)
    })
}

fn is_form_control(node: &DomNode) -> bool {
    matches!(
        node.node_name.to_ascii_lowercase().as_str(),
        "button" | "input" | "select" | "textarea" | "option" | "optgroup" | "fieldset"
    )
}

fn visibility_fact(node: &DomNode) -> (FactValue, Provenance) {
    let display = node
        .computed_style
        .get("display")
        .map(|value| value.to_ascii_lowercase());
    let visibility = node
        .computed_style
        .get("visibility")
        .map(|value| value.to_ascii_lowercase());
    let aria_hidden = node.attributes.get("aria-hidden").map(String::as_str);
    let hidden = node.attributes.contains_key("hidden")
        || aria_hidden == Some("true")
        || display.as_deref() == Some("none")
        || matches!(visibility.as_deref(), Some("hidden" | "collapse"));
    if hidden {
        (
            FactValue::Text("hidden".to_owned()),
            Provenance::Rule("visibility".to_owned()),
        )
    } else if display.is_some() || visibility.is_some() || aria_hidden == Some("false") {
        (
            FactValue::Text("visible".to_owned()),
            Provenance::Rule("visibility".to_owned()),
        )
    } else {
        (
            FactValue::Unknown,
            Provenance::Rule("visibility-not-captured".to_owned()),
        )
    }
}

fn role_of(node: &DomNode) -> String {
    role_from_parts_with_type(
        node.node_name.as_str(),
        node.attributes.get("role").map(String::as_str),
        node.attributes.get("type").map(String::as_str),
    )
}

/// The material role used by both projection and dispatch validation.
///
/// An explicit `role` attribute wins; otherwise a small tag table maps the
/// common controls. Keeping this in one place stops a live `<button>` from
/// being projected as `button` and validated as `none` because its
/// accessibility role differs.
#[must_use]
pub fn role_from_parts(tag: &str, role_attribute: Option<&str>) -> String {
    role_from_parts_with_type(tag, role_attribute, None)
}

/// Role mapping that also understands the input type.
///
/// `<input type=submit>` is a button, not a textbox; without the type the
/// projection and dispatch validation disagree on the same node.
#[must_use]
pub fn role_from_parts_with_type(
    tag: &str,
    role_attribute: Option<&str>,
    input_type: Option<&str>,
) -> String {
    if let Some(role) = role_attribute {
        return role.to_owned();
    }
    match tag.to_ascii_lowercase().as_str() {
        "button" => "button",
        "a" => "link",
        "input" => match input_type.map(str::to_ascii_lowercase).as_deref() {
            Some("submit" | "button" | "reset" | "image") => "button",
            Some("checkbox") => "checkbox",
            Some("radio") => "radio",
            _ => "textbox",
        },
        "textarea" => "textbox",
        "select" => "combobox",
        "tr" => "row",
        "li" => "listitem",
        _ => "generic",
    }
    .to_owned()
}

/// Longest computed name kept in the projection.
///
/// A container with a click listener can otherwise borrow the text of its
/// entire subtree as its name, so one page-level control would carry the whole
/// document. The clip is explicit: the name ends with `…`.
pub const MAX_COMPUTED_NAME_CHARS: usize = 200;

pub fn computed_name(
    document: &DocumentState,
    topology: &dyn Topology,
    node: &DomNode,
) -> Option<(String, Provenance)> {
    computed_name_from_candidates(&material_candidates(document, topology, node))
        .map(|(text, provenance)| (truncate(text, MAX_COMPUTED_NAME_CHARS), provenance))
}

/// Raw name sources gathered from one node.
///
/// The projection fills this from the captured document; the live adapter fills
/// the same shape from the page. One cascade decides the name, so the two sides
/// cannot drift into different orderings.
#[derive(Clone, PartialEq, Eq, Debug, Default, Deserialize)]
#[serde(default)]
pub struct MaterialCandidates {
    /// Lowercase tag name.
    pub tag: String,
    /// `type` attribute, when present.
    pub input_type: Option<String>,
    /// `aria-label` value.
    pub aria_label: Option<String>,
    /// Joined text of `aria-labelledby` targets.
    pub labelledby_text: Option<String>,
    /// Text of the `label[for=id]` target.
    pub label_for_text: Option<String>,
    /// Nearest wrapping `<label>` text.
    pub ancestor_label_text: Option<String>,
    /// Adjacent or previous-column label text for a form field.
    pub previous_label_text: Option<String>,
    /// `value` of a submit/button/reset/image input.
    pub submit_value: Option<String>,
    /// Placeholder of a text entry.
    pub placeholder: Option<String>,
    /// Text content of the node itself.
    pub subtree_text: Option<String>,
}

/// The single accessible-name cascade.
///
/// Order: explicit ARIA, explicit label association, wrapping label, adjacent
/// label, submit value, placeholder, subtree text. Sources are normalized here,
/// not by callers.
#[must_use]
pub fn computed_name_from_candidates(
    candidates: &MaterialCandidates,
) -> Option<(String, Provenance)> {
    let tag = candidates.tag.to_ascii_lowercase();
    let is_field = matches!(tag.as_str(), "input" | "textarea" | "select");
    let is_text_entry = matches!(tag.as_str(), "input" | "textarea");
    let is_submit = tag == "input"
        && candidates.input_type.as_deref().is_some_and(|kind| {
            matches!(
                kind.to_ascii_lowercase().as_str(),
                "submit" | "button" | "reset" | "image"
            )
        });

    if let Some(label) = candidates.aria_label.as_deref() {
        // An explicitly empty aria-label is evidence, not absence. Whitespace
        // only is not evidence; it falls through like an empty source.
        if label.is_empty() {
            return Some((
                String::new(),
                Provenance::Attribute("aria-label".to_owned()),
            ));
        }
        if let Some(text) = normalized(Some(label)) {
            return Some((text, Provenance::Attribute("aria-label".to_owned())));
        }
    }
    if let Some(text) = normalized(candidates.labelledby_text.as_deref()) {
        return Some((text, Provenance::Rule("aria-labelledby".to_owned())));
    }
    if let Some(text) = normalized(candidates.label_for_text.as_deref()) {
        return Some((text, Provenance::Rule("label-for".to_owned())));
    }
    if let Some(text) = normalized(candidates.ancestor_label_text.as_deref()) {
        return Some((text, Provenance::Rule("label-ancestor".to_owned())));
    }
    if is_field && let Some(text) = normalized(candidates.previous_label_text.as_deref()) {
        return Some((text, Provenance::Rule("label-sibling".to_owned())));
    }
    if is_submit && let Some(text) = normalized(candidates.submit_value.as_deref()) {
        return Some((text, Provenance::Attribute("value".to_owned())));
    }
    if is_text_entry && let Some(text) = normalized(candidates.placeholder.as_deref()) {
        return Some((text, Provenance::Attribute("placeholder".to_owned())));
    }
    normalized(candidates.subtree_text.as_deref()).map(|text| (text, Provenance::Text))
}

fn normalized(value: Option<&str>) -> Option<String> {
    let value = normalize(value?);
    (!value.is_empty()).then_some(value)
}

fn material_candidates(
    document: &DocumentState,
    topology: &dyn Topology,
    node: &DomNode,
) -> MaterialCandidates {
    let tag = node.node_name.to_ascii_lowercase();
    let input_type = node.attributes.get("type").cloned();
    let is_field = matches!(tag.as_str(), "input" | "textarea" | "select");
    let is_submit = tag == "input"
        && input_type.as_deref().is_some_and(|kind| {
            matches!(
                kind.to_ascii_lowercase().as_str(),
                "submit" | "button" | "reset" | "image"
            )
        });
    let label_for_text = node
        .attributes
        .get("id")
        .and_then(|id| document.label_for(id))
        .map(|index| text_content(document, topology, index))
        .filter(|text| !text.is_empty());
    let ancestor_label_text = ancestor_label_text(document, topology, node);
    let previous_label_text = if is_field {
        previous_label_text(document, topology, node)
    } else {
        None
    };
    let subtree_text = text_content(document, topology, node_index(document, node));
    MaterialCandidates {
        tag,
        input_type,
        aria_label: node.attributes.get("aria-label").cloned(),
        labelledby_text: aria_labelledby(document, topology, node),
        label_for_text,
        ancestor_label_text,
        previous_label_text,
        submit_value: is_submit
            .then(|| node.attributes.get("value").cloned())
            .flatten(),
        placeholder: node.attributes.get("placeholder").cloned(),
        subtree_text: (!subtree_text.is_empty()).then_some(subtree_text),
    }
}

fn ancestor_label_text(
    document: &DocumentState,
    topology: &dyn Topology,
    node: &DomNode,
) -> Option<String> {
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
}

fn previous_label_text(
    document: &DocumentState,
    topology: &dyn Topology,
    node: &DomNode,
) -> Option<String> {
    let index = node_index(document, node);
    let parent = topology.parent(index)?;
    if let Some(text) = sibling_label_text(document, topology, parent, index) {
        return Some(text);
    }
    let grandparent = topology.parent(parent)?;
    sibling_label_text(document, topology, grandparent, parent)
}

/// A label can sit in the previous column of a form row, not only next to the
/// control. Check the nearest previous element sibling and its subtree; stop at
/// the first element so a distant label cannot name the wrong control.
fn sibling_label_text(
    document: &DocumentState,
    topology: &dyn Topology,
    parent: NodeIndex,
    child: NodeIndex,
) -> Option<String> {
    let siblings = topology.children(parent);
    let position = siblings.iter().position(|sibling| *sibling == child)?;
    for sibling in siblings[..position].iter().rev() {
        let candidate = document.node(*sibling)?;
        if candidate.node_type != NodeType::Element {
            continue;
        }
        if candidate.node_name.eq_ignore_ascii_case("LABEL")
            && !candidate.attributes.contains_key("for")
        {
            let text = text_content(document, topology, *sibling);
            return (!text.is_empty()).then_some(text);
        }
        for descendant in topology.subtree_range(*sibling) {
            let Some(node) = document.node(descendant) else {
                continue;
            };
            if node.node_name.eq_ignore_ascii_case("LABEL") && !node.attributes.contains_key("for")
            {
                let text = text_content(document, topology, descendant);
                if !text.is_empty() {
                    return Some(text);
                }
            }
        }
        return None;
    }
    None
}

// Comments retain nodeValue in the snapshot but contribute no descendant
// text to an element. Never strip punctuation from actual text nodes.
fn text_value(node: &DomNode) -> Option<&str> {
    node.node_value
        .as_deref()
        .filter(|_| node.node_type != NodeType::Comment)
}

fn text_content(document: &DocumentState, topology: &dyn Topology, index: NodeIndex) -> String {
    let mut parts = Vec::new();
    for node_index in topology.subtree_range(index) {
        if let Some(node) = document.node(node_index)
            && let Some(value) = text_value(node)
        {
            let value = normalize(value);
            if !value.is_empty() {
                parts.push(value);
            }
        }
    }
    parts.join(" ")
}

/// Longest section digest attached to a term entity.
const SECTION_CONTEXT_CHARS: usize = 400;

struct SectionText {
    of: Vec<Option<NodeIndex>>,
    text: BTreeMap<NodeIndex, String>,
}

impl SectionText {
    fn build(document: &DocumentState, topology: &dyn Topology) -> Self {
        let mut of = vec![None; topology.len()];
        for index in 0..topology.len() {
            let index = u32::try_from(index).expect("node index fits u32");
            let Some(node) = document.node(index) else {
                continue;
            };
            of[index as usize] = if is_section_root(node) {
                Some(index)
            } else {
                topology
                    .parent(index)
                    .and_then(|parent| of[parent as usize])
            };
        }
        let roots = of
            .iter()
            .flatten()
            .copied()
            .collect::<BTreeSet<NodeIndex>>();
        let mut text = BTreeMap::new();
        for root in roots {
            let digest = text_content_limited(document, topology, root, SECTION_CONTEXT_CHARS);
            if !digest.is_empty() {
                text.insert(root, digest);
            }
        }
        Self { of, text }
    }

    fn context(&self, index: NodeIndex) -> Option<&str> {
        let root = self.of.get(index as usize).copied().flatten()?;
        self.text.get(&root).map(String::as_str)
    }
}

fn is_section_root(node: &DomNode) -> bool {
    let tag = node.node_name.to_ascii_lowercase();
    matches!(tag.as_str(), "section" | "article" | "details")
        || node
            .attributes
            .get("role")
            .is_some_and(|role| matches!(role.as_str(), "region" | "article"))
}

fn text_content_limited(
    document: &DocumentState,
    topology: &dyn Topology,
    index: NodeIndex,
    limit: usize,
) -> String {
    let mut parts = Vec::new();
    let mut chars = 0;
    for node_index in topology.subtree_range(index) {
        if let Some(node) = document.node(node_index)
            && let Some(value) = text_value(node)
        {
            let value = normalize(value);
            if value.is_empty() {
                continue;
            }
            chars += value.chars().count() + 1;
            parts.push(value);
            if chars >= limit {
                break;
            }
        }
    }
    truncate(parts.join(" "), limit)
}

const OPTION_LIMIT: usize = 128;

impl ProjectedAction {
    /// Require the live option identity, not a matching scalar or markup
    /// default. A selected option outside the projected domain has no label.
    #[must_use]
    pub fn selected_label(&self, target: &DomNode) -> Option<&str> {
        target.selected_option?;
        if self.node_ref != target.node_ref {
            return None;
        }
        let value = target.current_value.as_deref()?;
        let mut matches = self
            .options
            .iter()
            .filter(|o| o.selected && o.value == value);
        let label = &matches.next()?.label;
        (!label.is_empty() && matches.next().is_none()).then_some(label)
    }
}

fn select_options(
    document: &DocumentState,
    topology: &dyn Topology,
    index: NodeIndex,
) -> Vec<SelectOption> {
    let mut options = Vec::new();
    for descendant in topology.descendants(index) {
        let Some(node) = document.node(descendant) else {
            continue;
        };
        if !node.node_name.eq_ignore_ascii_case("OPTION") {
            continue;
        }
        let text = normalize(&text_content(document, topology, descendant));
        let value = node
            .attributes
            .get("value")
            .cloned()
            .unwrap_or_else(|| text.clone());
        let label = node
            .attributes
            .get("label")
            .filter(|s| !s.is_empty())
            .cloned()
            .unwrap_or(text);
        let disabled = node
            .attributes
            .get("disabled")
            .is_some_and(|value| value != "false")
            || node
                .attributes
                .get("aria-disabled")
                .is_some_and(|value| value == "true");
        let selected = match document.node(index).and_then(|n| n.selected_option) {
            Some(id) => node.node_ref.backend_node_id() == id,
            None => {
                node.attributes
                    .get("selected")
                    .is_some_and(|value| value != "false")
                    || node
                        .attributes
                        .get("aria-selected")
                        .is_some_and(|value| value == "true")
            }
        };
        options.push(SelectOption {
            value,
            label,
            disabled,
            selected,
        });
        if options.len() >= OPTION_LIMIT {
            break;
        }
    }
    options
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
            current_value: None,
            selected_option: None,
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
            click_listener: None,
        }
    }

    fn state_from(nodes: Vec<DomNodeCapture>, ax_nodes: Vec<AxNodeCapture>) -> CanonicalState {
        let capture = PageCapture {
            connection_epoch: ConnectionEpoch::new(1),
            captured_from: Timestamp::from_millis(1),
            captured_to: Timestamp::from_millis(2),
            consistency: Consistency::BestEffort,
            documents: vec![DocumentCapture {
                base_url: None,
                target: TargetId::new(1),
                frame: FrameId::new(1),
                document_epoch: DocumentEpoch::new(1),
                url: "https://example.test/".to_owned(),
                title: "Projection".to_owned(),
                nodes,
            }],
            ax_nodes,
            scopes: [(ScopeId::from("page"), Coverage::CompleteInScope)]
                .into_iter()
                .collect(),
            evidence: BTreeMap::default(),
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

    fn fixture() -> CanonicalState {
        let mut nodes = vec![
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
        nodes[4].current_value = Some("new".to_owned());
        state_from(
            nodes,
            vec![AxNodeCapture {
                target: None,
                frame: None,
                ax_id: "ax-button".to_owned(),
                parent_id: None,
                ignored: false,
                role: Some("button".to_owned()),
                name: Some("Submit".to_owned()),
                description: None,
                backend_node_id: Some(8),
                properties: BTreeMap::new(),
            }],
        )
    }

    fn rich_fixture(label: &str) -> CanonicalState {
        let nodes = vec![
            node(1, None, NodeType::Document, "#document", &[]),
            node(2, Some(0), NodeType::Element, "LABEL", &[("for", "email")]),
            node(3, Some(1), NodeType::Text, label, &[]),
            node(
                4,
                Some(0),
                NodeType::Element,
                "FORM",
                &[("aria-label", "Checkout")],
            ),
            node(
                5,
                Some(3),
                NodeType::Element,
                "INPUT",
                &[
                    ("id", "email"),
                    ("value", ""),
                    ("aria-invalid", "true"),
                    ("aria-describedby", "email-error"),
                ],
            ),
            node(
                6,
                Some(3),
                NodeType::Element,
                "SPAN",
                &[("id", "email-error"), ("role", "alert"), ("class", "error")],
            ),
            node(7, Some(5), NodeType::Text, "Enter an email", &[]),
            node(
                8,
                Some(0),
                NodeType::Element,
                "TABLE",
                &[("aria-label", "Orders"), ("aria-rowcount", "500")],
            ),
            node(9, Some(7), NodeType::Element, "TR", &[("data-key", "1042")]),
            node(10, Some(8), NodeType::Element, "TD", &[]),
            node(11, Some(9), NodeType::Text, "1042", &[]),
            node(
                12,
                Some(7),
                NodeType::Element,
                "A",
                &[("href", "/next"), ("rel", "next")],
            ),
            node(13, Some(11), NodeType::Text, "Next", &[]),
            node(
                14,
                Some(0),
                NodeType::Element,
                "DIALOG",
                &[("aria-modal", "true")],
            ),
            node(15, Some(13), NodeType::Text, "Confirm order?", &[]),
            node(16, Some(0), NodeType::Element, "DIV", &[("class", "loose")]),
            node(17, Some(15), NodeType::Text, "Loose content", &[]),
        ];
        let capture = PageCapture {
            connection_epoch: ConnectionEpoch::new(1),
            captured_from: Timestamp::from_millis(1),
            captured_to: Timestamp::from_millis(2),
            consistency: Consistency::BestEffort,
            documents: vec![DocumentCapture {
                base_url: None,
                target: TargetId::new(1),
                frame: FrameId::new(1),
                document_epoch: DocumentEpoch::new(1),
                url: "https://example.test/checkout".to_owned(),
                title: "Checkout".to_owned(),
                nodes,
            }],
            ax_nodes: Vec::new(),
            scopes: [(ScopeId::from("page"), Coverage::CompleteInScope)]
                .into_iter()
                .collect(),
            evidence: BTreeMap::default(),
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
    fn tracks_external_labels_and_form_errors() {
        let state = rich_fixture("Email");
        let projection = SemanticProjector::flat(&state);

        let input = projection
            .entities
            .iter()
            .find(|entity| entity.node_ref.backend_node_id() == 5)
            .expect("input entity");
        assert_eq!(input.label.as_deref(), Some("Email"));
        assert_eq!(
            input.facts["label"].provenance,
            Provenance::Rule("label-for".to_owned())
        );
        assert_eq!(input.facts["invalid"].value, FactValue::Bool(true));
        assert_eq!(
            input.facts["error"].value,
            FactValue::Text("Enter an email".to_owned())
        );
        assert!(
            projection
                .actions
                .iter()
                .any(|action| action.node_ref.backend_node_id() == 5
                    && action.name == "Email"
                    && action.kind == ProjectionActionKind::Fill)
        );

        let label = projection
            .entities
            .iter()
            .find(|entity| entity.node_ref.backend_node_id() == 2)
            .expect("label entity");
        assert!(projection.dependencies.iter().any(|dependency| {
            dependency.node == input.node_ref
                && dependency.depends_on == label.node_ref
                && dependency.kind == DependencyKind::LabelFor
        }));
        assert!(projection.dependencies.iter().any(|dependency| {
            dependency.node == input.node_ref
                && dependency.depends_on.backend_node_id() == 6
                && dependency.kind == DependencyKind::DescribedBy
        }));
    }

    #[test]
    fn external_label_change_changes_the_computed_name() {
        let first = SemanticProjector::flat(&rich_fixture("Email"));
        let second = SemanticProjector::flat(&rich_fixture("Work email"));
        let label = |projection: &Projection| {
            projection
                .entities
                .iter()
                .find(|entity| entity.node_ref.backend_node_id() == 5)
                .and_then(|entity| entity.label.clone())
        };
        assert_eq!(label(&first).as_deref(), Some("Email"));
        assert_eq!(label(&second).as_deref(), Some("Work email"));
        let action = |projection: &Projection| {
            projection
                .actions
                .iter()
                .find(|action| action.node_ref.backend_node_id() == 5)
                .map(|action| action.name.clone())
        };
        assert_eq!(action(&first).as_deref(), Some("Email"));
        assert_eq!(action(&second).as_deref(), Some("Work email"));
    }

    fn named(projection: &Projection, backend: u64) -> (Option<String>, Option<String>) {
        let label = projection
            .entities
            .iter()
            .find(|entity| entity.node_ref.backend_node_id() == backend)
            .and_then(|entity| entity.label.clone());
        let action = projection
            .actions
            .iter()
            .find(|action| action.node_ref.backend_node_id() == backend)
            .map(|action| action.name.clone());
        (label, action)
    }

    #[test]
    fn placeholder_names_a_field_without_another_label() {
        let projection = SemanticProjector::flat(&state_from(
            vec![
                node(1, None, NodeType::Document, "#document", &[]),
                node(
                    2,
                    Some(0),
                    NodeType::Element,
                    "INPUT",
                    &[
                        ("type", "text"),
                        ("placeholder", "  Where   to? "),
                        ("value", ""),
                    ],
                ),
            ],
            Vec::new(),
        ));
        let (label, action) = named(&projection, 2);
        assert_eq!(label.as_deref(), Some("Where to?"));
        assert_eq!(action.as_deref(), Some("Where to?"));
        let entity = projection
            .entities
            .iter()
            .find(|entity| entity.node_ref.backend_node_id() == 2)
            .expect("input entity");
        let label_fact = entity.facts.get("label").expect("label fact");
        assert_eq!(
            label_fact.provenance,
            Provenance::Attribute("placeholder".to_owned())
        );
    }

    #[test]
    fn aria_label_wins_over_the_placeholder() {
        let projection = SemanticProjector::flat(&state_from(
            vec![
                node(1, None, NodeType::Document, "#document", &[]),
                node(
                    2,
                    Some(0),
                    NodeType::Element,
                    "INPUT",
                    &[("aria-label", "Destination"), ("placeholder", "Where to?")],
                ),
            ],
            Vec::new(),
        ));
        let (label, action) = named(&projection, 2);
        assert_eq!(label.as_deref(), Some("Destination"));
        assert_eq!(action.as_deref(), Some("Destination"));
    }

    #[test]
    fn an_external_label_wins_over_the_placeholder() {
        let projection = SemanticProjector::flat(&state_from(
            vec![
                node(1, None, NodeType::Document, "#document", &[]),
                node(2, Some(0), NodeType::Element, "LABEL", &[("for", "dest")]),
                node(3, Some(1), NodeType::Text, "Destination", &[]),
                node(
                    4,
                    Some(0),
                    NodeType::Element,
                    "INPUT",
                    &[("id", "dest"), ("placeholder", "Where to?")],
                ),
            ],
            Vec::new(),
        ));
        let (label, action) = named(&projection, 4);
        assert_eq!(label.as_deref(), Some("Destination"));
        assert_eq!(action.as_deref(), Some("Destination"));
    }

    #[test]
    fn a_blank_placeholder_names_nothing() {
        let projection = SemanticProjector::flat(&state_from(
            vec![
                node(1, None, NodeType::Document, "#document", &[]),
                node(
                    2,
                    Some(0),
                    NodeType::Element,
                    "INPUT",
                    &[("type", "text"), ("placeholder", "   ")],
                ),
            ],
            Vec::new(),
        ));
        let (label, action) = named(&projection, 2);
        assert_eq!(label, None);
        assert_eq!(action.as_deref(), Some(""));
    }

    #[test]
    fn a_placeholder_on_a_non_field_is_not_a_name() {
        let projection = SemanticProjector::flat(&state_from(
            vec![
                node(1, None, NodeType::Document, "#document", &[]),
                node(
                    2,
                    Some(0),
                    NodeType::Element,
                    "SPAN",
                    &[("placeholder", "Not a field")],
                ),
                node(3, Some(1), NodeType::Text, "Visible", &[]),
            ],
            Vec::new(),
        ));
        let (label, _) = named(&projection, 2);
        assert_eq!(label.as_deref(), Some("Visible"));
    }

    #[test]
    fn action_name_evidence_distinguishes_unknown_and_explicit_empty() {
        let state = state_from(
            vec![
                node(1, None, NodeType::Document, "#document", &[]),
                node(2, Some(0), NodeType::Element, "BUTTON", &[]),
                node(
                    3,
                    Some(0),
                    NodeType::Element,
                    "BUTTON",
                    &[("aria-label", "")],
                ),
                node(
                    4,
                    Some(0),
                    NodeType::Element,
                    "BUTTON",
                    &[("aria-label", "Known")],
                ),
            ],
            Vec::new(),
        );
        let flat = SemanticProjector::flat(&state);
        assert_eq!(
            flat,
            SemanticProjector::project(&state, TopologyBackend::Bp)
        );
        assert_eq!(flat.actions[0].name, "");
        assert_eq!(flat.actions[0].name_provenance, None);
        assert_eq!(flat.actions[1].name, "");
        assert_eq!(
            flat.actions[1].name_provenance,
            Some(Provenance::Attribute("aria-label".to_owned()))
        );
        assert_eq!(flat.actions[2].name, "Known");
        let mut legacy = serde_json::to_value(&flat.actions[2]).expect("serialize action");
        legacy
            .as_object_mut()
            .expect("object")
            .remove("name_provenance");
        let decoded: ProjectedAction =
            serde_json::from_value(legacy).expect("old action remains readable");
        assert_eq!(decoded.name, "Known");
        assert_eq!(decoded.name_provenance, None);
    }

    #[test]
    fn observed_click_listeners_are_candidates_not_invented_semantics() {
        let mut nodes = vec![
            node(1, None, NodeType::Document, "#document", &[]),
            node(
                2,
                Some(0),
                NodeType::Element,
                "DIV",
                &[("aria-label", "Expand details")],
            ),
            node(
                3,
                Some(0),
                NodeType::Element,
                "SPAN",
                &[("aria-label", "Choose swatch")],
            ),
            node(4, Some(0), NodeType::Element, "DIV", &[("tabindex", "0")]),
            node(5, Some(0), NodeType::Element, "DIV", &[]),
            node(
                6,
                Some(0),
                NodeType::Element,
                "DIV",
                &[("aria-disabled", "true")],
            ),
            node(7, Some(0), NodeType::Element, "DIV", &[("hidden", "")]),
            node(8, Some(0), NodeType::Element, "DIV", &[]),
            node(9, Some(0), NodeType::Element, "DIV", &[]),
        ];
        for index in [1, 2, 5, 6, 7, 8] {
            nodes[index].click_listener = Some(true);
        }
        nodes[4].click_listener = Some(false);
        nodes[4]
            .computed_style
            .insert("cursor".to_owned(), "pointer".to_owned());
        nodes[7].layout = None;
        let state = state_from(nodes, Vec::new());
        let flat = SemanticProjector::flat(&state);
        assert_eq!(
            flat,
            SemanticProjector::project(&state, TopologyBackend::Bp)
        );
        let actions = flat
            .actions
            .iter()
            .map(|action| {
                assert_eq!(action.kind, ProjectionActionKind::Click);
                assert_eq!(action.role, "generic");
                (action.node_ref.backend_node_id(), action.name.as_str())
            })
            .collect::<Vec<_>>();
        assert_eq!(
            actions,
            vec![(2, "Expand details"), (3, "Choose swatch"), (9, "")]
        );
        let entity = flat
            .entities
            .iter()
            .find(|entity| entity.node_ref.backend_node_id() == 2)
            .expect("click entity");
        assert_eq!(entity.facts["click_listener"].value, FactValue::Bool(true));
        assert_eq!(
            entity.facts["click_listener"].provenance,
            Provenance::Rule("adapter-observed-click-listener".to_owned())
        );
    }

    #[test]
    fn a_term_entity_carries_its_section_digest() {
        let nodes = vec![
            node(1, None, NodeType::Document, "#document", &[]),
            node(2, Some(0), NodeType::Element, "SECTION", &[]),
            node(3, Some(1), NodeType::Element, "UL", &[]),
            node(4, Some(2), NodeType::Element, "LI", &[]),
            node(5, Some(3), NodeType::Text, "push", &[]),
            node(6, Some(1), NodeType::Element, "P", &[]),
            node(
                7,
                Some(5),
                NodeType::Text,
                "Appends an element to the back of a collection.",
                &[],
            ),
        ];
        let state = state_from(nodes, Vec::new());
        let flat = SemanticProjector::flat(&state);
        assert_eq!(
            flat,
            SemanticProjector::project(&state, TopologyBackend::Bp)
        );
        let entity = flat
            .entities
            .iter()
            .find(|entity| entity.label.as_deref() == Some("push"))
            .expect("term entity");
        let context = match &entity.facts["context"].value {
            FactValue::Text(context) => context,
            other => panic!("unexpected context {other:?}"),
        };
        assert!(
            context.contains("Appends an element to the back of a collection."),
            "{context}"
        );
        assert_eq!(
            entity.facts["context"].provenance,
            Provenance::Rule("section-context".to_owned())
        );
    }

    #[test]
    fn accessibility_properties_supply_live_control_state() {
        let mut checkbox = node(
            2,
            Some(0),
            NodeType::Element,
            "INPUT",
            &[("type", "checkbox")],
        );
        checkbox.ax_node_id = Some("ax-box".to_owned());
        let capture = PageCapture {
            connection_epoch: ConnectionEpoch::new(1),
            captured_from: Timestamp::from_millis(1),
            captured_to: Timestamp::from_millis(2),
            consistency: Consistency::BestEffort,
            documents: vec![DocumentCapture {
                base_url: None,
                target: TargetId::new(1),
                frame: FrameId::new(1),
                document_epoch: DocumentEpoch::new(1),
                url: "https://example.test/".to_owned(),
                title: "Live".to_owned(),
                nodes: vec![
                    node(1, None, NodeType::Document, "#document", &[]),
                    checkbox,
                ],
            }],
            ax_nodes: vec![AxNodeCapture {
                target: None,
                frame: None,
                ax_id: "ax-box".to_owned(),
                parent_id: None,
                ignored: false,
                role: Some("checkbox".to_owned()),
                name: Some("Choice".to_owned()),
                description: None,
                backend_node_id: Some(2),
                properties: BTreeMap::from([
                    ("checked".to_owned(), "false".to_owned()),
                    ("value".to_owned(), "on".to_owned()),
                ]),
            }],
            scopes: [(ScopeId::from("page"), Coverage::CompleteInScope)]
                .into_iter()
                .collect(),
            evidence: BTreeMap::default(),
            issues: Vec::new(),
        };
        let state = StateBuilder::new(ConnectionEpoch::new(1))
            .accept(&CaptureEnvelope {
                generation: 1,
                capture,
            })
            .expect("state")
            .state;
        let projection = SemanticProjector::flat(&state);
        let entity = projection
            .entities
            .iter()
            .find(|entity| entity.node_ref.backend_node_id() == 2)
            .expect("checkbox entity");
        assert_eq!(entity.facts["checked"].value, FactValue::Bool(false));
        assert_eq!(
            entity.facts["checked"].provenance,
            Provenance::Rule("accessibility-property".to_owned())
        );
        assert_eq!(
            entity.facts["value"].value,
            FactValue::Text("on".to_owned())
        );
    }

    #[test]
    fn control_delta_reports_a_changed_checkbox() {
        let build = |checked: bool| {
            let mut input = node(
                2,
                Some(0),
                NodeType::Element,
                "INPUT",
                &[("type", "checkbox")],
            );
            input.ax_node_id = Some("ax-box".to_owned());
            state_from(
                vec![node(1, None, NodeType::Document, "#document", &[]), input],
                vec![AxNodeCapture {
                    target: None,
                    frame: None,
                    ax_id: "ax-box".to_owned(),
                    parent_id: None,
                    ignored: false,
                    role: Some("checkbox".to_owned()),
                    name: Some("Choice".to_owned()),
                    description: None,
                    backend_node_id: Some(2),
                    properties: BTreeMap::from([("checked".to_owned(), checked.to_string())]),
                }],
            )
        };
        let before = SemanticProjector::flat(&build(false));
        let after = SemanticProjector::flat(&build(true));
        let action = before
            .actions
            .iter()
            .find(|action| action.node_ref.backend_node_id() == 2)
            .expect("checkbox action");
        let delta = control_delta(&before, &after, action.id).expect("changed state");
        assert!(delta.contains("checked false -> true"), "{delta}");
        assert_eq!(control_delta(&before, &before, action.id), None);
    }

    #[test]
    fn a_definition_term_carries_its_definition() {
        let nodes = vec![
            node(1, None, NodeType::Document, "#document", &[]),
            node(2, Some(0), NodeType::Element, "DL", &[]),
            node(3, Some(1), NodeType::Element, "DT", &[]),
            node(
                4,
                Some(2),
                NodeType::Text,
                "tomllib.load(fp, /, *, parse_float=float)",
                &[],
            ),
            node(5, Some(1), NodeType::Element, "DD", &[]),
            node(6, Some(4), NodeType::Text, "Parse TOML from a file.", &[]),
        ];
        let state = state_from(nodes, Vec::new());
        let flat = SemanticProjector::flat(&state);
        assert_eq!(
            flat,
            SemanticProjector::project(&state, TopologyBackend::Bp)
        );
        let entity = flat
            .entities
            .iter()
            .find(|entity| entity.label.as_deref() == Some("tomllib.load"))
            .expect("term entity");
        let definition = match &entity.facts["definition"].value {
            FactValue::Text(definition) => definition,
            other => panic!("unexpected definition {other:?}"),
        };
        assert!(
            definition.contains("Parse TOML from a file."),
            "{definition}"
        );
        assert_eq!(
            entity.facts["definition"].provenance,
            Provenance::Rule("definition-list".to_owned())
        );
        assert_eq!(
            entity.facts["label"].provenance,
            Provenance::Rule("definition-term-name".to_owned())
        );
        assert_eq!(
            entity.facts["text"].value,
            FactValue::Text("tomllib.load".to_owned())
        );
        assert!(matches!(
            &entity.facts["signature"].value,
            FactValue::Text(signature) if signature.contains("(fp")
        ));
        assert_eq!(
            entity.facts["signature"].provenance,
            Provenance::Rule("definition-term-signature".to_owned())
        );
    }

    #[test]
    fn a_container_click_name_is_clipped_to_the_name_limit() {
        let text = "pop ".repeat(120);
        let mut nodes = vec![
            node(1, None, NodeType::Document, "#document", &[]),
            node(2, Some(0), NodeType::Element, "DIV", &[]),
            node(3, Some(1), NodeType::Text, &text, &[]),
        ];
        nodes[1].click_listener = Some(true);
        let state = state_from(nodes, Vec::new());
        let flat = SemanticProjector::flat(&state);
        assert_eq!(
            flat,
            SemanticProjector::project(&state, TopologyBackend::Bp)
        );
        let action = flat
            .actions
            .iter()
            .find(|action| action.node_ref.backend_node_id() == 2)
            .expect("container action");
        assert_eq!(
            action.name.chars().count(),
            MAX_COMPUTED_NAME_CHARS + 1,
            "{}",
            action.name
        );
        assert!(action.name.ends_with('…'), "{}", action.name);
        let entity = flat
            .entities
            .iter()
            .find(|entity| entity.node_ref.backend_node_id() == 2)
            .expect("container entity");
        assert!(
            entity
                .label
                .as_deref()
                .is_some_and(|label| label.ends_with('…')),
            "{:?}",
            entity.label
        );
    }

    #[test]
    fn a_checkbox_inside_a_table_row_keeps_its_click_action() {
        let projection = SemanticProjector::flat(&state_from(
            vec![
                node(1, None, NodeType::Document, "#document", &[]),
                node(
                    2,
                    Some(0),
                    NodeType::Element,
                    "TABLE",
                    &[("role", "grid"), ("aria-label", "December 2026")],
                ),
                node(3, Some(1), NodeType::Element, "TBODY", &[]),
                node(4, Some(2), NodeType::Element, "TR", &[("role", "row")]),
                node(
                    5,
                    Some(3),
                    NodeType::Element,
                    "TD",
                    &[("role", "gridcell"), ("aria-disabled", "false")],
                ),
                node(
                    6,
                    Some(4),
                    NodeType::Element,
                    "DIV",
                    &[
                        ("role", "checkbox"),
                        ("aria-label", "Monday, December 7, 2026"),
                    ],
                ),
                node(7, Some(5), NodeType::Text, "7", &[]),
            ],
            Vec::new(),
        ));
        let click = projection
            .actions
            .iter()
            .find(|action| action.node_ref.backend_node_id() == 6);
        assert!(
            click.is_some_and(|action| action.kind == ProjectionActionKind::Click),
            "calendar day must stay clickable: {:?}",
            projection.actions
        );
    }

    #[test]
    fn a_readonly_text_entry_is_clicked_not_filled() {
        let projection = SemanticProjector::flat(&state_from(
            vec![
                node(1, None, NodeType::Document, "#document", &[]),
                node(
                    2,
                    Some(0),
                    NodeType::Element,
                    "INPUT",
                    &[
                        ("type", "text"),
                        ("placeholder", "Select date"),
                        ("readonly", ""),
                    ],
                ),
                node(
                    3,
                    Some(0),
                    NodeType::Element,
                    "INPUT",
                    &[("type", "text"), ("placeholder", "Where to?")],
                ),
            ],
            Vec::new(),
        ));
        let kind = |backend: u64| {
            projection
                .actions
                .iter()
                .find(|action| action.node_ref.backend_node_id() == backend)
                .map(|action| action.kind)
        };
        assert_eq!(kind(2), Some(ProjectionActionKind::Click));
        assert_eq!(kind(3), Some(ProjectionActionKind::Fill));
    }

    #[test]
    fn an_empty_disabled_attribute_still_removes_the_action() {
        let projection = SemanticProjector::flat(&state_from(
            vec![
                node(1, None, NodeType::Document, "#document", &[]),
                node(2, Some(0), NodeType::Element, "BUTTON", &[("disabled", "")]),
                node(3, Some(1), NodeType::Text, "Pay", &[]),
            ],
            Vec::new(),
        ));
        assert!(
            projection
                .actions
                .iter()
                .all(|action| action.node_ref.backend_node_id() != 2),
            "disabled control must not get an action: {:?}",
            projection.actions
        );
        let entity = projection
            .entities
            .iter()
            .find(|entity| entity.node_ref.backend_node_id() == 2)
            .expect("button entity");
        assert_eq!(
            entity.facts.get("disabled").map(|fact| &fact.value),
            Some(&FactValue::Bool(true))
        );
    }

    #[test]
    fn a_nested_dialog_is_not_swallowed_by_an_enclosing_landmark() {
        let nodes = vec![
            node(1, None, NodeType::Document, "#document", &[]),
            node(
                2,
                Some(0),
                NodeType::Element,
                "SECTION",
                &[("aria-label", "Site")],
            ),
            node(3, Some(1), NodeType::Element, "DIV", &[("class", "trap")]),
            node(
                4,
                Some(2),
                NodeType::Element,
                "DIV",
                &[
                    ("role", "dialog"),
                    ("aria-label", "Consent"),
                    ("aria-modal", "true"),
                ],
            ),
            node(
                5,
                Some(3),
                NodeType::Element,
                "BUTTON",
                &[("aria-label", "Accept all")],
            ),
            node(
                6,
                Some(1),
                NodeType::Element,
                "BUTTON",
                &[("aria-label", "Search")],
            ),
        ];
        let capture = PageCapture {
            connection_epoch: ConnectionEpoch::new(1),
            captured_from: Timestamp::from_millis(1),
            captured_to: Timestamp::from_millis(2),
            consistency: Consistency::BestEffort,
            documents: vec![DocumentCapture {
                base_url: None,
                target: TargetId::new(1),
                frame: FrameId::new(1),
                document_epoch: DocumentEpoch::new(1),
                url: "https://example.test/".to_owned(),
                title: "Home".to_owned(),
                nodes,
            }],
            ax_nodes: Vec::new(),
            scopes: [(ScopeId::from("page"), Coverage::CompleteInScope)]
                .into_iter()
                .collect(),
            evidence: BTreeMap::default(),
            issues: Vec::new(),
        };
        let state = StateBuilder::new(ConnectionEpoch::new(1))
            .accept(&CaptureEnvelope {
                generation: 1,
                capture,
            })
            .expect("state")
            .state;
        let projection = SemanticProjector::flat(&state);

        let dialog = projection
            .regions
            .iter()
            .find(|region| region.kind == RegionKind::Dialog)
            .expect("dialog region");
        assert_eq!(dialog.name.as_deref(), Some("Consent"));
        assert!(
            projection
                .actions
                .iter()
                .any(|action| action.name == "Accept all"),
            "the dismiss control is addressable inside the dialog"
        );
        let landmark = projection
            .regions
            .iter()
            .find(|region| region.kind == RegionKind::Landmark)
            .expect("landmark region");
        assert!(
            !landmark.entities.contains(&projection.entities[0].id),
            "the dialog entity belongs to the dialog, not the enclosing landmark"
        );
        assert!(
            projection
                .actions
                .iter()
                .any(|action| action.name == "Search"),
            "the enclosing landmark keeps its own controls"
        );
    }

    #[test]
    fn table_declares_unknown_rows_and_pagination() {
        let state = rich_fixture("Email");
        let projection = SemanticProjector::flat(&state);
        assert!(
            projection
                .regions
                .iter()
                .any(|region| region.kind == RegionKind::Form)
        );
        assert!(projection.regions.iter().any(|region| {
            region.kind == RegionKind::Dialog
                && region
                    .facts
                    .get("text")
                    .is_some_and(|fact| fact.value == FactValue::Text("Confirm order?".to_owned()))
        }));

        let table = projection
            .regions
            .iter()
            .find(|region| region.kind == RegionKind::Table)
            .expect("table region");
        assert_eq!(
            table.facts["rows_captured"].value,
            FactValue::Count(Count::Exact(1))
        );
        assert_eq!(
            table.facts["rows_declared"].value,
            FactValue::Count(Count::Exact(500))
        );
        assert!(table.facts.contains_key("pagination"));

        let row = projection
            .entities
            .iter()
            .find(|entity| entity.node_ref.backend_node_id() == 9)
            .expect("row entity");
        assert_eq!(row.facts["key"].value, FactValue::Text("1042".to_owned()));
        assert_eq!(row.facts["cells"].value, FactValue::Text("1042".to_owned()));
    }

    #[test]
    fn decision_set_keeps_row_key_and_cells() {
        let state = rich_fixture("Email");
        let projection = SemanticProjector::flat(&state).with_fact_set(FactSet::Decision);
        let row = projection
            .entities
            .iter()
            .find(|entity| entity.node_ref.backend_node_id() == 9)
            .expect("row entity");
        assert_eq!(row.facts["key"].value, FactValue::Text("1042".to_owned()));
        assert_eq!(row.facts["cells"].value, FactValue::Text("1042".to_owned()));
    }

    #[test]
    fn fact_set_records_what_it_removed() {
        let projection = SemanticProjector::flat(&fixture()).with_fact_set(FactSet::Decision);
        assert!(
            projection
                .fact_omissions
                .iter()
                .any(|(key, reason)| key.ends_with(":ax") && reason.contains("selected fact set")),
            "omitted fact has no recorded reason: {:?}",
            projection.fact_omissions
        );
        assert!(
            projection
                .entities
                .iter()
                .all(|entity| !entity.facts.contains_key("ax"))
        );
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
    fn overview_globals_report_dialog_page_frame_loss_and_unknown_scope() {
        let state = rich_fixture("Email");
        let projection = SemanticProjector::flat(&state);
        assert!(
            projection
                .global
                .iter()
                .any(|change| change.kind == GlobalChangeKind::Dialog),
            "a captured dialog is a known global change"
        );
        assert!(
            projection
                .global
                .iter()
                .any(|change| change.kind == GlobalChangeKind::Page
                    && change.detail.contains("Checkout")),
            "the current page is reported"
        );
        assert_eq!(
            projection
                .global
                .iter()
                .filter(|change| change.kind == GlobalChangeKind::UnknownScope)
                .count(),
            0,
            "a complete observed scope is not marked unknown"
        );

        let capture = PageCapture {
            connection_epoch: ConnectionEpoch::new(1),
            captured_from: Timestamp::from_millis(1),
            captured_to: Timestamp::from_millis(2),
            consistency: Consistency::BestEffort,
            documents: vec![DocumentCapture {
                base_url: None,
                target: TargetId::new(1),
                frame: FrameId::new(1),
                document_epoch: DocumentEpoch::new(1),
                url: "https://example.test/".to_owned(),
                title: "Partial".to_owned(),
                nodes: vec![node(1, None, NodeType::Document, "#document", &[])],
            }],
            ax_nodes: Vec::new(),
            scopes: [
                (ScopeId::from("page"), Coverage::CompleteInScope),
                (ScopeId::from("frame-2"), Coverage::Unobserved),
            ]
            .into_iter()
            .collect(),
            evidence: BTreeMap::default(),
            issues: vec![crate::capture::CaptureIssue {
                scope: Some(ScopeId::from("frame-2")),
                kind: CaptureIssueKind::FrameDetached,
                reason: "frame detached during capture".to_owned(),
            }],
        };
        let state = StateBuilder::new(ConnectionEpoch::new(1))
            .accept(&CaptureEnvelope {
                generation: 1,
                capture,
            })
            .expect("state")
            .state;
        let projection = SemanticProjector::flat(&state);
        assert!(projection.global.iter().any(|change| {
            change.kind == GlobalChangeKind::FrameLost
                && change.scope.as_ref() == Some(&ScopeId::from("frame-2"))
        }));
        assert!(projection.global.iter().any(|change| {
            change.kind == GlobalChangeKind::UnknownScope
                && change.scope.as_ref() == Some(&ScopeId::from("frame-2"))
        }));
    }

    #[test]
    fn a_mismatched_ax_link_contributes_no_semantics() {
        let mut button = node(
            2,
            Some(0),
            NodeType::Element,
            "BUTTON",
            &[("aria-label", "Save")],
        );
        button.ax_node_id = Some("ax-save".to_owned());
        let capture = PageCapture {
            connection_epoch: ConnectionEpoch::new(1),
            captured_from: Timestamp::from_millis(1),
            captured_to: Timestamp::from_millis(2),
            consistency: Consistency::BestEffort,
            documents: vec![DocumentCapture {
                base_url: None,
                target: TargetId::new(1),
                frame: FrameId::new(1),
                document_epoch: DocumentEpoch::new(1),
                url: "https://example.test/".to_owned(),
                title: "Mismatch".to_owned(),
                nodes: vec![node(1, None, NodeType::Document, "#document", &[]), button],
            }],
            ax_nodes: vec![AxNodeCapture {
                target: None,
                frame: None,
                ax_id: "ax-save".to_owned(),
                parent_id: None,
                ignored: false,
                role: Some("button".to_owned()),
                name: Some("Wrong name".to_owned()),
                description: None,
                backend_node_id: Some(99),
                properties: BTreeMap::new(),
            }],
            scopes: [(ScopeId::from("page"), Coverage::CompleteInScope)]
                .into_iter()
                .collect(),
            evidence: BTreeMap::default(),
            issues: Vec::new(),
        };
        let state = StateBuilder::new(ConnectionEpoch::new(1))
            .accept(&CaptureEnvelope {
                generation: 1,
                capture,
            })
            .expect("state")
            .state;
        let projection = SemanticProjector::flat(&state);
        let entity = projection
            .entities
            .iter()
            .find(|entity| entity.facts.contains_key("ax"))
            .expect("entity with AX fact");
        assert_eq!(
            entity.facts["ax"].value,
            FactValue::Text("mismatched".to_owned())
        );
        assert_ne!(entity.label.as_deref(), Some("Wrong name"));
    }

    fn state_of(nodes: Vec<DomNodeCapture>) -> CanonicalState {
        let capture = PageCapture {
            connection_epoch: ConnectionEpoch::new(1),
            captured_from: Timestamp::from_millis(1),
            captured_to: Timestamp::from_millis(2),
            consistency: Consistency::BestEffort,
            documents: vec![DocumentCapture {
                base_url: None,
                target: TargetId::new(1),
                frame: FrameId::new(1),
                document_epoch: DocumentEpoch::new(1),
                url: "https://example.test/results".to_owned(),
                title: "Results".to_owned(),
                nodes,
            }],
            ax_nodes: Vec::new(),
            scopes: [(ScopeId::from("page"), Coverage::CompleteInScope)]
                .into_iter()
                .collect(),
            evidence: BTreeMap::default(),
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

    fn push(
        nodes: &mut Vec<DomNodeCapture>,
        parent: Option<u32>,
        node_type: NodeType,
        name: &str,
        attrs: &[(&str, &str)],
    ) -> u32 {
        let index = u32::try_from(nodes.len()).expect("fixture fits u32");
        nodes.push(node(u64::from(index) + 1, parent, node_type, name, attrs));
        index
    }

    fn push_result_row(
        nodes: &mut Vec<DomNodeCapture>,
        title: &str,
        price: Option<&str>,
        note: &str,
    ) {
        let row = push(
            nodes,
            Some(2),
            NodeType::Element,
            "DIV",
            &[("class", "row")],
        );
        push(
            nodes,
            Some(row),
            NodeType::Element,
            "IMG",
            &[("src", "photo.jpg")],
        );
        let heading = push(
            nodes,
            Some(row),
            NodeType::Element,
            "DIV",
            &[("class", "title")],
        );
        push(nodes, Some(heading), NodeType::Text, title, &[]);
        if let Some(price) = price {
            let price_row = push(
                nodes,
                Some(row),
                NodeType::Element,
                "DIV",
                &[("class", "price")],
            );
            push(nodes, Some(price_row), NodeType::Text, price, &[]);
        }
        let note_row = push(
            nodes,
            Some(row),
            NodeType::Element,
            "DIV",
            &[("class", "note")],
        );
        push(nodes, Some(note_row), NodeType::Text, note, &[]);
        let address_row = push(
            nodes,
            Some(row),
            NodeType::Element,
            "DIV",
            &[("class", "address")],
        );
        push(
            nodes,
            Some(address_row),
            NodeType::Text,
            "1 Test Street, Test City, near the station",
            &[],
        );
    }

    fn results_fixture(extra_rows: usize) -> CanonicalState {
        let mut nodes = vec![
            node(1, None, NodeType::Document, "#document", &[]),
            node(2, Some(0), NodeType::Element, "MAIN", &[]),
            node(
                3,
                Some(1),
                NodeType::Element,
                "DIV",
                &[("class", "results")],
            ),
        ];
        push_result_row(
            &mut nodes,
            "Alpha Inn",
            Some("€ 120.50"),
            "Free cancellation until the day before arrival",
        );
        push_result_row(
            &mut nodes,
            "Beta Inn",
            Some("$ 90 $ 80"),
            "No refunds after purchase",
        );
        for index in 0..extra_rows {
            push_result_row(
                &mut nodes,
                &format!("Row {index}"),
                None,
                "Breakfast included, pay at the property",
            );
        }
        push(
            &mut nodes,
            Some(2),
            NodeType::Element,
            "SPAN",
            &[
                ("role", "combobox"),
                ("aria-label", "Sort"),
                ("tabindex", "0"),
            ],
        );
        push(
            &mut nodes,
            Some(2),
            NodeType::Element,
            "INPUT",
            &[
                ("role", "combobox"),
                ("aria-label", "Destination"),
                ("type", "search"),
            ],
        );
        state_of(nodes)
    }

    #[test]
    fn repeated_siblings_become_cards_with_price_and_labels() {
        let state = results_fixture(1);
        let projection = SemanticProjector::flat(&state);
        let cards: Vec<_> = projection
            .entities
            .iter()
            .filter(|entity| {
                entity
                    .facts
                    .get("card")
                    .is_some_and(|fact| fact.value == FactValue::Bool(true))
            })
            .collect();
        assert_eq!(
            cards.len(),
            3,
            "{:?}",
            projection
                .entities
                .iter()
                .map(|entity| entity.label.clone())
                .collect::<Vec<_>>()
        );
        let alpha = cards
            .iter()
            .find(|entity| entity.label.as_deref() == Some("Alpha Inn"))
            .expect("alpha card");
        assert_eq!(
            alpha.facts["price"].value,
            FactValue::Text("€120.50".to_owned())
        );
        assert_eq!(
            alpha.facts["price"].provenance,
            Provenance::Rule("currency-text".to_owned())
        );
        assert_eq!(
            alpha.facts["labels"].value,
            FactValue::Text(
                "Free cancellation until the day before arrival | 1 Test Street, Test City, near the station"
                    .to_owned()
            )
        );
        assert_eq!(
            alpha.facts["prices"].value,
            FactValue::Text("€120.50".to_owned())
        );
        let beta = cards
            .iter()
            .find(|entity| entity.label.as_deref() == Some("Beta Inn"))
            .expect("beta card");
        assert_eq!(beta.facts["price"].value, FactValue::Unknown);
        assert_eq!(
            beta.facts["prices"].value,
            FactValue::Text("$90 | $80".to_owned())
        );
        let gamma = cards
            .iter()
            .find(|entity| entity.label.as_deref() == Some("Row 0"))
            .expect("third card");
        assert_eq!(gamma.facts["price"].value, FactValue::Unknown);
        assert!(!gamma.facts.contains_key("prices"));
    }

    #[test]
    fn two_siblings_are_not_a_card_group() {
        let projection = SemanticProjector::flat(&results_fixture(0));
        assert!(
            projection
                .entities
                .iter()
                .all(|entity| !entity.facts.contains_key("card"))
        );
        let pair_state = state_of(vec![
            node(1, None, NodeType::Document, "#document", &[]),
            node(2, Some(0), NodeType::Element, "MAIN", &[]),
            node(3, Some(1), NodeType::Element, "DIV", &[("class", "pair")]),
            node(4, Some(2), NodeType::Element, "IMG", &[("src", "one.jpg")]),
            node(
                5,
                Some(2),
                NodeType::Text,
                "First item with enough text to look like a record",
                &[],
            ),
            node(6, Some(1), NodeType::Element, "DIV", &[("class", "pair")]),
            node(7, Some(5), NodeType::Element, "IMG", &[("src", "two.jpg")]),
            node(
                8,
                Some(5),
                NodeType::Text,
                "Second item with enough text to look like a record",
                &[],
            ),
        ]);
        let projection = SemanticProjector::flat(&pair_state);
        assert!(
            projection
                .entities
                .iter()
                .all(|entity| !entity.facts.contains_key("card"))
        );
    }

    #[test]
    fn sort_and_filter_controls_are_addressable() {
        let state = results_fixture(1);
        let projection = SemanticProjector::flat(&state);
        let click = projection
            .actions
            .iter()
            .find(|action| action.name == "Sort")
            .expect("sort action");
        assert_eq!(click.kind, ProjectionActionKind::Click);
        assert!(
            projection
                .entities
                .iter()
                .any(|entity| entity.node_ref == click.node_ref)
        );
        let fill = projection
            .actions
            .iter()
            .find(|action| action.name == "Destination")
            .expect("destination action");
        assert_eq!(fill.kind, ProjectionActionKind::Fill);
    }

    #[test]
    fn material_role_uses_one_mapping_for_projection_and_dispatch() {
        assert_eq!(role_from_parts("BUTTON", None), "button");
        assert_eq!(role_from_parts("A", None), "link");
        assert_eq!(role_from_parts("INPUT", None), "textbox");
        assert_eq!(role_from_parts("SELECT", None), "combobox");
        assert_eq!(role_from_parts("TR", None), "row");
        assert_eq!(role_from_parts("LI", None), "listitem");
        assert_eq!(role_from_parts("DIV", None), "generic");
        assert_eq!(role_from_parts("SPAN", Some("combobox")), "combobox");
        assert_eq!(role_from_parts("BUTTON", Some("none")), "none");
        assert_eq!(
            role_from_parts_with_type("INPUT", None, Some("submit")),
            "button"
        );
        assert_eq!(
            role_from_parts_with_type("INPUT", None, Some("checkbox")),
            "checkbox"
        );
        assert_eq!(
            role_from_parts_with_type("INPUT", None, Some("radio")),
            "radio"
        );
        assert_eq!(
            role_from_parts_with_type("INPUT", None, Some("email")),
            "textbox"
        );
        assert_eq!(role_from_parts("INPUT", None), "textbox");
    }

    #[test]
    fn a_submit_input_is_a_button_named_from_its_value() {
        let state = state_from(
            vec![
                node(1, None, NodeType::Document, "#document", &[]),
                node(2, Some(0), NodeType::Element, "FORM", &[]),
                node(
                    3,
                    Some(1),
                    NodeType::Element,
                    "INPUT",
                    &[
                        ("type", "submit"),
                        ("value", "Login"),
                        ("name", "login-button"),
                    ],
                ),
            ],
            Vec::new(),
        );
        let projection = SemanticProjector::flat(&state);
        let input = projection
            .entities
            .iter()
            .find(|entity| entity.node_ref.backend_node_id() == 3)
            .expect("submit entity");
        assert_eq!(input.role, "button");
        assert_eq!(input.label.as_deref(), Some("Login"));
        let action = input
            .actions
            .iter()
            .map(|id| projection.action(*id).expect("action"))
            .find(|action| action.node_ref.backend_node_id() == 3)
            .expect("submit action");
        assert_eq!(action.kind, ProjectionActionKind::Click);
        assert_eq!(action.role, "button");
        assert_eq!(action.name, "Login");
    }

    #[test]
    fn an_adjacent_label_without_for_names_a_control() {
        let state = state_from(
            vec![
                node(1, None, NodeType::Document, "#document", &[]),
                node(2, Some(0), NodeType::Element, "FORM", &[]),
                node(3, Some(1), NodeType::Element, "LABEL", &[]),
                node(4, Some(2), NodeType::Text, "Email", &[]),
                node(
                    5,
                    Some(1),
                    NodeType::Element,
                    "INPUT",
                    &[
                        ("id", "userEmail"),
                        ("type", "email"),
                        ("placeholder", "name@example.com"),
                    ],
                ),
            ],
            Vec::new(),
        );
        let projection = SemanticProjector::flat(&state);
        let input = projection
            .entities
            .iter()
            .find(|entity| entity.node_ref.backend_node_id() == 5)
            .expect("email entity");
        assert_eq!(input.label.as_deref(), Some("Email"));
        let action = input
            .actions
            .iter()
            .map(|id| projection.action(*id).expect("action"))
            .find(|action| action.node_ref.backend_node_id() == 5)
            .expect("email action");
        assert_eq!(action.name, "Email");
    }

    #[test]
    fn a_label_in_the_previous_column_names_a_control() {
        let state = state_from(
            vec![
                node(1, None, NodeType::Document, "#document", &[]),
                node(2, Some(0), NodeType::Element, "FORM", &[]),
                node(
                    3,
                    Some(1),
                    NodeType::Element,
                    "DIV",
                    &[("class", "col-label")],
                ),
                node(4, Some(2), NodeType::Element, "LABEL", &[]),
                node(5, Some(3), NodeType::Text, "Permanent Address", &[]),
                node(
                    6,
                    Some(1),
                    NodeType::Element,
                    "DIV",
                    &[("class", "col-input")],
                ),
                node(
                    7,
                    Some(5),
                    NodeType::Element,
                    "TEXTAREA",
                    &[("id", "permanentAddress")],
                ),
            ],
            Vec::new(),
        );
        let projection = SemanticProjector::flat(&state);
        let input = projection
            .entities
            .iter()
            .find(|entity| entity.node_ref.backend_node_id() == 7)
            .expect("textarea entity");
        assert_eq!(input.label.as_deref(), Some("Permanent Address"));
    }

    #[test]
    fn a_select_carries_its_observed_option_domain() {
        let state = state_from(
            vec![
                node(1, None, NodeType::Document, "#document", &[]),
                node(
                    2,
                    Some(0),
                    NodeType::Element,
                    "SELECT",
                    &[("aria-label", "Choice")],
                ),
                node(3, Some(1), NodeType::Element, "OPTION", &[("value", "1")]),
                node(4, Some(2), NodeType::Text, "One", &[]),
                node(
                    5,
                    Some(1),
                    NodeType::Element,
                    "OPTION",
                    &[("value", "2"), ("disabled", "")],
                ),
                node(6, Some(4), NodeType::Text, "Two", &[]),
            ],
            Vec::new(),
        );
        let projection = SemanticProjector::flat(&state);
        let select = projection
            .entities
            .iter()
            .find(|entity| entity.node_ref.backend_node_id() == 2)
            .expect("select entity");
        let FactValue::Options(options) = &select.facts["options"].value else {
            panic!("select must carry an options fact: {:?}", select.facts);
        };
        assert_eq!(
            options,
            &vec![
                SelectOption {
                    value: "1".to_owned(),
                    label: "One".to_owned(),
                    disabled: false,
                    selected: false,
                },
                SelectOption {
                    value: "2".to_owned(),
                    label: "Two".to_owned(),
                    disabled: true,
                    selected: false,
                },
            ]
        );
        let action = projection
            .actions
            .iter()
            .find(|action| action.node_ref.backend_node_id() == 2)
            .expect("select action");
        assert_eq!(action.kind, ProjectionActionKind::Select);
        assert_eq!(action.options, *options);
    }

    #[test]
    fn the_shared_material_name_fixtures_pass() {
        #[derive(Deserialize)]
        struct Fixtures {
            cases: Vec<Case>,
        }
        #[derive(Deserialize)]
        struct Case {
            id: String,
            candidates: MaterialCandidates,
            expect: Expect,
        }
        #[derive(Deserialize)]
        struct Expect {
            name: Option<String>,
            source: Option<String>,
        }
        fn source(provenance: &Provenance) -> String {
            match provenance {
                Provenance::Attribute(name) => format!("attribute:{name}"),
                Provenance::Text => "text".to_owned(),
                Provenance::Rule(rule) => format!("rule:{rule}"),
                Provenance::Accessibility { .. } => "accessibility".to_owned(),
            }
        }
        let fixtures: Fixtures =
            serde_json::from_str(include_str!("../../../fixtures/material-names.json"))
                .expect("material name fixtures");
        for case in fixtures.cases {
            let got = computed_name_from_candidates(&case.candidates);
            match case.expect.name {
                None => assert!(got.is_none(), "{}: unexpected {got:?}", case.id),
                Some(name) => {
                    let (text, provenance) = got.unwrap_or_else(|| panic!("{}: no name", case.id));
                    assert_eq!(text, name, "{}: name", case.id);
                    assert_eq!(
                        Some(source(&provenance)),
                        case.expect.source,
                        "{}: source",
                        case.id
                    );
                }
            }
        }
    }

    #[test]
    fn an_ancestor_label_wins_over_a_previous_column_label() {
        let state = state_from(
            vec![
                node(1, None, NodeType::Document, "#document", &[]),
                node(2, Some(0), NodeType::Element, "FORM", &[]),
                node(3, Some(1), NodeType::Element, "LABEL", &[]),
                node(4, Some(2), NodeType::Text, "Column label", &[]),
                node(5, Some(1), NodeType::Element, "LABEL", &[]),
                node(6, Some(4), NodeType::Text, "Wrapped label", &[]),
                node(7, Some(5), NodeType::Element, "INPUT", &[("type", "text")]),
            ],
            Vec::new(),
        );
        let document = state.documents().first().expect("document");
        let topology = document.topology();
        let input = document
            .nodes()
            .iter()
            .find(|node| node.node_name.eq_ignore_ascii_case("INPUT"))
            .expect("input");
        let (name, provenance) = computed_name(document, &topology, input).expect("computed name");
        assert_eq!(name, "Wrapped label");
        assert_eq!(provenance, Provenance::Rule("label-ancestor".to_owned()));
    }

    #[test]
    fn prices_are_read_from_currency_text() {
        assert_eq!(
            prices_in_text("Price from € 193.69 1 night, 2 adults"),
            vec!["€193.69".to_owned()]
        );
        assert_eq!(
            prices_in_text("$171 $161 Total price: $709"),
            vec!["$171".to_owned(), "$161".to_owned(), "$709".to_owned()]
        );
        assert_eq!(prices_in_text("709 USD"), vec!["709 USD".to_owned()]);
        assert_eq!(prices_in_text("Room 10, 2 adults").len(), 0);
    }

    #[test]
    fn card_projection_is_identical_for_flat_and_bp() {
        let state = results_fixture(1);
        assert_eq!(
            SemanticProjector::project(&state, TopologyBackend::Flat),
            SemanticProjector::project(&state, TopologyBackend::Bp)
        );
    }

    #[test]
    fn repeated_action_context_is_bounded_and_stops_at_section_boundaries() {
        let long = "界".repeat(80);
        let same = &[("aria-label", "Edit")];
        let state = state_from(
            vec![
                node(1, None, NodeType::Document, "#document", &[]),
                node(2, Some(0), NodeType::Element, "MAIN", &[]),
                node(3, Some(1), NodeType::Element, "FIELDSET", &[]),
                node(4, Some(2), NodeType::Element, "LEGEND", &[]),
                node(5, Some(3), NodeType::Text, &long, &[]),
                node(6, Some(2), NodeType::Element, "BUTTON", same),
                node(7, Some(2), NodeType::Element, "SECTION", &[]),
                node(8, Some(6), NodeType::Element, "BUTTON", same),
                node(
                    9,
                    Some(2),
                    NodeType::Element,
                    "BUTTON",
                    &[("aria-label", "Unique")],
                ),
                node(10, Some(1), NodeType::Element, "H2", &[("hidden", "")]),
                node(11, Some(9), NodeType::Text, "Hidden", &[]),
                node(12, Some(1), NodeType::Element, "BUTTON", same),
            ],
            vec![],
        );
        let flat = SemanticProjector::flat(&state);
        assert_eq!(
            flat,
            SemanticProjector::project(&state, TopologyBackend::Bp)
        );
        let hints = flat
            .actions
            .iter()
            .map(|a| a.heading.clone())
            .collect::<Vec<_>>();
        assert_eq!(
            hints,
            vec![Some(format!("{}…", "界".repeat(64))), None, None, None]
        );
    }

    #[test]
    fn comment_markers_are_not_part_of_an_option_name() {
        let marker = |id, value: &str| DomNodeCapture {
            node_value: Some(value.to_owned()),
            ..node(id, Some(1), NodeType::Comment, "#comment", &[])
        };
        let state = state_from(
            vec![
                node(1, None, NodeType::Document, "#document", &[]),
                node(
                    2,
                    Some(0),
                    NodeType::Element,
                    "LI",
                    &[("role", "option"), ("tabindex", "0")],
                ),
                marker(3, "["),
                node(4, Some(1), NodeType::Text, "[North]", &[]),
                marker(5, "]"),
            ],
            vec![],
        );
        let flat = SemanticProjector::flat(&state);
        assert_eq!(
            flat,
            SemanticProjector::project(&state, TopologyBackend::Bp)
        );
        assert_eq!(flat.actions.first().expect("option").name, "[North]");
        assert_eq!(state.documents()[0].nodes().len(), 5);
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
