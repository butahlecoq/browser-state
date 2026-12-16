//! Action execution with material-context validation.
//!
//! A descriptor carries the context the agent saw. The executor re-checks that
//! context and the current target before sending input, then reports dispatch
//! and effect as independent axes.

use std::collections::BTreeMap;
use std::time::Duration;

use adapter_api::{
    AdapterError, BrowserAdapter, Capability, DispatchRequest, Input, LiveClickPoint, MouseButton,
    TargetValidation, WaitPredicate,
};
use state_core::ids::{ActionRef, ActionRevision, BindingRevision, EntityRef, NodeRef, StateId};
use state_core::option_scope::OptionScope;
use state_core::projection::{
    ActionId, FactValue, ProjectedAction, Projection, ProjectionActionKind, SelectOption,
};
use state_core::state::{CanonicalState, DomNode};
use thiserror::Error;

/// What the action does.
#[derive(Clone, PartialEq, Debug)]
pub enum ActionKind {
    /// Move to a validated live point.
    Hover,
    /// Drag to a second, independently validated target.
    Drag(Box<ActionDescriptor>),
    /// Set a host-approved file on a file input.
    Upload(String),
    /// Pointer click.
    Click {
        /// Click count.
        count: u8,
    },
    /// Replace the value of a text field.
    Fill {
        /// Text to enter.
        text: String,
    },
    /// Insert text at the current selection without replacing the whole value.
    Type {
        /// Text to insert; does not synthesize per-character key events.
        text: String,
    },
    /// Press a key.
    Press {
        /// Key value.
        key: String,
        /// Physical key code.
        code: String,
        /// CDP modifier bitmask.
        modifiers: u32,
    },
    /// Choose an option.
    Select {
        /// Option value.
        value: String,
        /// Requested exact label or value.
        requested: String,
    },
    /// Scroll the page.
    Scroll {
        /// Horizontal delta.
        delta_x: f64,
        /// Vertical delta.
        delta_y: f64,
    },
}

/// The context that must still hold before dispatch.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct MaterialContext {
    /// Accessible role, when known.
    pub role: Option<String>,
    /// Accessible name, when known.
    pub name: Option<String>,
    /// Semantic entity, when the action belongs to one.
    pub entity: Option<EntityRef>,
    /// Field name, when the action edits a field.
    pub field: Option<String>,
    /// Field value the agent observed.
    pub value: Option<String>,
}

/// A condition checked against the current node.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Precondition {
    /// The node still exists in the state.
    NodeExists,
    /// An attribute equals the observed value.
    AttributeEquals {
        /// Attribute name.
        name: String,
        /// Expected value.
        value: String,
    },
    /// Visible text contains a value.
    TextContains(String),
    /// The node has a usable layout box.
    HasLayout,
}

impl Precondition {
    fn describe(&self) -> String {
        match self {
            Self::NodeExists => "node exists".to_owned(),
            Self::AttributeEquals { name, value } => format!("@{name}={value}"),
            Self::TextContains(text) => format!("text contains {text:?}"),
            Self::HasLayout => "node has layout".to_owned(),
        }
    }

    fn check(&self, node: &DomNode) -> Result<(), String> {
        match self {
            Self::NodeExists => Ok(()),
            Self::AttributeEquals { name, value } => match node.attributes.get(name) {
                Some(actual) if actual == value => Ok(()),
                Some(actual) => Err(format!("attribute {name} is {actual:?}")),
                None => Err(format!("attribute {name} is missing")),
            },
            Self::TextContains(expected) => {
                let text = node
                    .node_value
                    .as_deref()
                    .or_else(|| node.attributes.get("aria-label").map(String::as_str))
                    .unwrap_or_default();
                if text.contains(expected) {
                    Ok(())
                } else {
                    Err(format!("text {text:?} does not contain {expected:?}"))
                }
            }
            Self::HasLayout => match node.layout {
                Some(rect) if rect.has_area() => Ok(()),
                _ => Err("node has no positive-area layout box".to_owned()),
            },
        }
    }
}

/// A postcondition evaluated after dispatch.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Postcondition {
    /// JavaScript expression evaluated in the target.
    pub expression: String,
    /// Expected string form, or truthiness when `None`.
    pub expected: Option<String>,
}

/// An action offered to an agent.
#[derive(Clone, PartialEq, Debug)]
pub struct ActionDescriptor {
    /// Action reference.
    pub action_ref: ActionRef,
    /// Material-context revision.
    pub action_revision: ActionRevision,
    /// Runtime node.
    pub node_ref: NodeRef,
    /// Semantic entity, when present.
    pub entity_ref: Option<EntityRef>,
    /// Entity/node binding revision.
    pub binding_revision: BindingRevision,
    /// Action kind and arguments.
    pub kind: ActionKind,
    /// Context observed by the agent.
    pub material: MaterialContext,
    /// Optional declared control context for an option click.
    pub option_scope: Option<OptionScope>,
    /// Optional physical address within a click listener.
    pub child: Option<state_core::projection::ChildAddress>,
    /// Additional preconditions.
    pub preconditions: Vec<Precondition>,
    /// Optional observable effect.
    pub postcondition: Option<Postcondition>,
}

/// Dispatch outcome, independent of whether the user goal was met.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum DispatchStatus {
    /// Validation failed; nothing was sent.
    NotSent,
    /// Input was sent, without protocol acknowledgement.
    Sent,
    /// The protocol acknowledged the input.
    Acknowledged,
    /// The response was lost; the action may have happened.
    Unknown,
}

/// Effect outcome, independent of dispatch.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum EffectStatus {
    /// The postcondition was observed.
    Satisfied,
    /// The postcondition was observed false.
    Unsatisfied,
    /// The bounded postcondition wait expired.
    Timeout,
    /// No postcondition or no reliable observation.
    Inconclusive,
}

/// The result of an execution attempt.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct ExecutionOutcome {
    /// Executed action.
    pub action_ref: ActionRef,
    /// Caller idempotency key.
    pub request_id: String,
    /// Dispatch axis.
    pub dispatch: DispatchStatus,
    /// Effect axis.
    pub effect: EffectStatus,
    /// State the action was validated against.
    pub observed_state: StateId,
    /// Extra detail, such as a lost-response reason.
    pub detail: Option<String>,
}

/// Why an action was rejected or could not be sent.
#[derive(Clone, Debug, Error)]
pub enum ActionError {
    /// A select value is not in the observed option domain.
    #[error(
        "option {value:?} is not in the observed domain for action {action_id}; options: {options:?}"
    )]
    UnknownOption {
        /// Projected action id.
        action_id: u32,
        /// Requested value.
        value: String,
        /// Observed options.
        options: Vec<SelectOption>,
    },
    /// Arguments conflict with the requested operation or target.
    #[error("invalid input for action {action_id}: {reason}")]
    InvalidInput {
        /// Projected action id.
        action_id: u32,
        /// Why preparation was rejected before dispatch.
        reason: String,
    },
    /// The target no longer exists in the observed route.
    #[error("stale target {node}: {reason}")]
    StaleTarget {
        /// Node reference.
        node: NodeRef,
        /// Why it is stale.
        reason: String,
    },
    /// Material context changed.
    #[error("binding changed for {node}: {field} expected {expected:?}, current {actual:?}")]
    BindingChanged {
        /// Node reference.
        node: NodeRef,
        /// Changed field.
        field: String,
        /// Expected value.
        expected: String,
        /// Current value.
        actual: Option<String>,
    },
    /// A declared precondition no longer holds.
    #[error("precondition changed for {node}: {condition}: {reason}")]
    PreconditionChanged {
        /// Node reference.
        node: NodeRef,
        /// Condition description.
        condition: String,
        /// Actual reason.
        reason: String,
    },
    /// The target cannot receive this input.
    #[error("target {node} is not actionable: {reason}")]
    NotActionable {
        /// Node reference.
        node: NodeRef,
        /// Why.
        reason: String,
    },
    /// Hit testing could not establish delivery to the intended node.
    #[error(
        "target {node} is not actionable: point is covered by a different node ({attempts} pre-dispatch preparation attempts)"
    )]
    Obstructed {
        /// Intended target.
        node: NodeRef,
        /// Final hit, not necessarily present in the pinned observation.
        hit: NodeRef,
        /// Preparation attempts, never input dispatches.
        attempts: usize,
    },
    /// The target is ambiguous.
    #[error("target {node} is ambiguous: {reason}")]
    AmbiguousTarget {
        /// Node reference.
        node: NodeRef,
        /// Why.
        reason: String,
    },
    /// More observation is needed.
    #[error("observation needed for {scope}: {reason}")]
    NeedsObservation {
        /// Scope or field set.
        scope: String,
        /// Why.
        reason: String,
    },
    /// The action kind is not supported in v0.1.
    #[error("unsupported action {kind}: {reason}")]
    UnsupportedAction {
        /// Action kind.
        kind: String,
        /// Why.
        reason: String,
    },
    /// The action needs an input argument before it can be prepared.
    #[error("action {action_id} of kind {kind} needs {argument}")]
    MissingInput {
        /// Projected action id.
        action_id: u32,
        /// Action kind.
        kind: ProjectionActionKind,
        /// Missing argument.
        argument: &'static str,
    },
    /// The projected action id is not in the current projection.
    #[error("projected action {action_id} is not in the current state")]
    UnknownProjectedAction {
        /// Projected action id.
        action_id: u32,
    },
    /// A prepared action was executed against a different captured state.
    #[error("prepared action belongs to state {expected:?}, not {actual:?}")]
    WrongState {
        /// State the action was prepared against.
        expected: StateId,
        /// State the caller tried to execute against.
        actual: StateId,
    },
    /// The action reference is not in the current catalog.
    #[error("unknown action {action_ref}")]
    UnknownAction {
        /// Offered action.
        action_ref: ActionRef,
    },
    /// The material revision of the action changed.
    #[error("action revision changed for {action_ref}: expected {expected}, current {current}")]
    ActionRevisionChanged {
        /// Offered action.
        action_ref: ActionRef,
        /// Descriptor revision.
        expected: ActionRevision,
        /// Current revision.
        current: ActionRevision,
    },
    /// The same request id was reused for a different action.
    #[error("request id {request_id} already belongs to action {existing}")]
    RequestIdReused {
        /// Caller request id.
        request_id: String,
        /// Action already journaled under it.
        existing: ActionRef,
    },
    /// The adapter failed before a reliable send.
    #[error(transparent)]
    Adapter(#[from] AdapterError),
}

/// How to use the target of an opaque projected action.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum ActionOperation {
    /// Execute the projected action kind.
    #[default]
    Default,
    /// Require the declared default capability; never change the action kind.
    Assert(ProjectionActionKind),
    /// Press a command key on the action's target.
    Press,
    /// Insert text on an editable action's target.
    Type,
}

impl ActionOperation {
    /// Check asserted default operations before dispatching any batch item.
    /// Explicit keyboard operations keep their separate preparation rules.
    pub fn check_assertion(
        self,
        action: &ProjectedAction,
        value: bool,
        keyboard: bool,
    ) -> Result<(), ActionError> {
        let Self::Assert(kind) = self else {
            return Ok(());
        };
        let needs_value = kind.required_input() == Some("value");
        if kind != action.kind
            || keyboard
            || value != needs_value
            || kind == ProjectionActionKind::Press
        {
            return Err(ActionError::InvalidInput {
                action_id: action.id.get(),
                reason: format!(
                    "operation={} conflicts with default {} or its arguments; omit operation and follow requires",
                    kind.as_str(),
                    action.kind.as_str()
                ),
            });
        }
        Ok(())
    }

    /// Assertions describe the same intent as the omitted default.
    #[must_use]
    pub const fn canonical(self) -> Self {
        match self {
            Self::Assert(_) => Self::Default,
            other => other,
        }
    }
}

/// Caller-supplied arguments for one projected action.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct ActionInput {
    /// Explicit operation; defaults to the projected action kind.
    pub operation: ActionOperation,
    /// Value for a fill or select.
    pub value: Option<String>,
    /// Key for a press.
    pub key: Option<String>,
    /// Physical key code for a press; defaults to the key.
    pub code: Option<String>,
}

/// A descriptor prepared from one projection and bound to its state.
#[derive(Clone, PartialEq, Debug)]
pub struct PreparedAction {
    state_id: StateId,
    descriptor: ActionDescriptor,
}

impl PreparedAction {
    /// Narrow a listener click to an independently pinned physical child.
    pub fn bind_child(
        &mut self,
        state: &CanonicalState,
        projection: &Projection,
        label: &str,
    ) -> Result<(), ActionError> {
        let parent = self.descriptor.node_ref;
        let invalid = || ActionError::NotActionable {
            node: parent,
            reason: "missing or ambiguous child address".into(),
        };
        if self.state_id != state.id()
            || !matches!(self.descriptor.kind, ActionKind::Click { .. })
            || self.descriptor.option_scope.is_some()
        {
            return Err(invalid());
        }
        let address = state_core::projection::child_addresses(state, projection, label)
            .into_iter()
            .find(|a| a.parent == parent && a.label == label)
            .ok_or_else(invalid)?;
        let child = state.node(address.child).ok_or_else(invalid)?;
        self.descriptor.material = current_material(state, child);
        self.descriptor.node_ref = address.child;
        self.descriptor.entity_ref = None;
        self.descriptor.child = Some(address);
        Ok(())
    }

    /// Require the declared relation during every live preparation sample.
    pub fn bind_option(
        &mut self,
        state: &CanonicalState,
        action: &ProjectedAction,
        scope: OptionScope,
    ) -> Result<(), ActionError> {
        if self.state_id != state.id()
            || self.descriptor.node_ref != action.node_ref
            || !matches!(self.descriptor.kind, ActionKind::Click { .. })
            || !scope.contains(state, action)
        {
            return Err(ActionError::InvalidInput {
                action_id: action.id.get(),
                reason: "click is not an option of the declared controller".into(),
            });
        }
        self.descriptor.option_scope = Some(scope);
        Ok(())
    }

    /// Action reference this preparation is bound to.
    #[must_use]
    pub fn action_ref(&self) -> ActionRef {
        self.descriptor.action_ref
    }

    /// The prepared descriptor.
    #[must_use]
    pub fn descriptor(&self) -> &ActionDescriptor {
        &self.descriptor
    }
}

/// Builds the descriptor for one projected action.
///
/// This is the only caller-facing way to turn an opaque projected action id
/// into `ActionRef`, `ActionRevision`, `BindingRevision`, and `EntityRef`. The
/// prepared descriptor is pinned to `projection.state_id`, so it cannot run
/// against a later capture.
pub fn prepare_action(
    projection: &Projection,
    action_id: u32,
    input: ActionInput,
) -> Result<PreparedAction, ActionError> {
    prepare_with_options(projection, action_id, input, None)
}

/// During execution only, allow a missing option to arrive on the pinned node.
pub fn prepare_live_action(
    projection: &Projection,
    action_id: u32,
    input: ActionInput,
    adapter: &mut dyn BrowserAdapter,
) -> Result<PreparedAction, ActionError> {
    prepare_with_options(projection, action_id, input, Some(adapter))
}

fn prepare_with_options(
    projection: &Projection,
    action_id: u32,
    input: ActionInput,
    adapter: Option<&mut dyn BrowserAdapter>,
) -> Result<PreparedAction, ActionError> {
    let action = projection
        .action(ActionId::new(action_id))
        .ok_or(ActionError::UnknownProjectedAction { action_id })?;
    let (mut kind, preconditions) = prepare_kind(action, input)?;
    if let ActionKind::Select { value, requested } = &mut kind {
        requested.clone_from(value);
        *value = canonical_select_value(projection, action, value, adapter)?;
    }
    Ok(bind_action(projection, action, kind, preconditions))
}

/// Additional operations which share the executor and its dispatch journal.
pub enum Interaction {
    /// Move to the action.
    Hover,
    /// Drag to the supplied projection-local action.
    Drag(u32),
    /// Bind one host-approved file.
    Upload(String),
}

/// Pin both endpoints before any input or scrolling.
pub fn prepare_interaction(
    projection: &Projection,
    action_id: u32,
    operation: Interaction,
) -> Result<PreparedAction, ActionError> {
    let lookup = |id| {
        projection
            .action(ActionId::new(id))
            .ok_or(ActionError::UnknownProjectedAction { action_id: id })
    };
    let action = lookup(action_id)?;
    let kind = match operation {
        Interaction::Hover => ActionKind::Hover,
        Interaction::Upload(path) => ActionKind::Upload(path),
        Interaction::Drag(id) => {
            let destination = lookup(id)?;
            if action.node_ref == destination.node_ref
                || action.node_ref.frame() != destination.node_ref.frame()
                || action.node_ref.target() != destination.node_ref.target()
            {
                return Err(ActionError::InvalidInput {
                    action_id,
                    reason: "drag requires distinct endpoints in one frame".into(),
                });
            }
            ActionKind::Drag(Box::new(
                bind_action(projection, destination, ActionKind::Hover, vec![]).descriptor,
            ))
        }
    };
    Ok(bind_action(projection, action, kind, vec![]))
}

fn bind_action(
    projection: &Projection,
    action: &ProjectedAction,
    kind: ActionKind,
    preconditions: Vec<Precondition>,
) -> PreparedAction {
    let current = current_action(action);
    let descriptor = ActionDescriptor {
        child: None,
        option_scope: None,
        action_ref: current.action_ref,
        action_revision: current.action_revision,
        node_ref: action.node_ref,
        entity_ref: current.entity_ref,
        binding_revision: current.binding_revision,
        kind,
        material: MaterialContext {
            role: Some(action.role.clone()),
            // An empty display fallback is not evidence that the name is
            // known empty. Preserve explicit-empty evidence and legacy
            // nonempty names without inventing unknown material.
            name: (!action.name.is_empty() || action.name_provenance.is_some())
                .then(|| action.name.clone()),
            ..MaterialContext::default()
        },
        preconditions,
        postcondition: None,
    };
    PreparedAction {
        state_id: projection.state_id,
        descriptor,
    }
}

fn canonical_select_value(
    projection: &Projection,
    action: &ProjectedAction,
    value: &str,
    adapter: Option<&mut dyn BrowserAdapter>,
) -> Result<String, ActionError> {
    let options = if action.options.is_empty() {
        projection
            .entity(action.entity)
            .and_then(|entity| match &entity.facts.get("options")?.value {
                FactValue::Options(options) => Some(options.clone()),
                _ => None,
            })
            .unwrap_or_default()
    } else {
        action.options.clone()
    };
    let mut matches = options
        .iter()
        .filter(|o| o.value == value || o.label == value);
    let first = matches.next();
    if matches.next().is_none() {
        if let Some(option) = first.filter(|o| !o.disabled) {
            if options.iter().filter(|o| o.value == option.value).count() == 1 {
                return Ok(option.value.clone());
            }
        } else if let Some(adapter) = adapter
            && let Some(live) = adapter.wait_option(action.node_ref, value)?
        {
            return Ok(live);
        }
    }
    Err(ActionError::UnknownOption {
        action_id: action.id.get(),
        value: value.to_owned(),
        options,
    })
}

fn prepare_kind(
    action: &ProjectedAction,
    input: ActionInput,
) -> Result<(ActionKind, Vec<Precondition>), ActionError> {
    input.operation.check_assertion(
        action,
        input.value.is_some(),
        input.key.is_some() || input.code.is_some(),
    )?;
    let invalid = |reason: &str| ActionError::InvalidInput {
        action_id: action.id.get(),
        reason: reason.to_owned(),
    };
    if matches!(
        action.kind,
        ProjectionActionKind::Pointer | ProjectionActionKind::Upload
    ) {
        return Err(invalid(
            "explicit interaction required for pointer or file targets",
        ));
    }
    if input.value.is_some() && (input.key.is_some() || input.code.is_some()) {
        return Err(invalid(
            "value cannot be combined with key/code; use separate actions",
        ));
    }
    if input.operation == ActionOperation::Press {
        if input.value.is_some() {
            return Err(invalid("press requires key, not value"));
        }
        let key = input.key.ok_or_else(|| missing_input(action, "key"))?;
        return Ok((
            press_kind(action, key, input.code)?,
            vec![Precondition::NodeExists],
        ));
    }
    if input.operation == ActionOperation::Type {
        if action.kind != ProjectionActionKind::Fill || input.key.is_some() || input.code.is_some()
        {
            return Err(invalid(
                "type requires an editable Fill action and value only",
            ));
        }
        return Ok((
            ActionKind::Type {
                text: input.value.ok_or_else(|| missing_input(action, "value"))?,
            },
            vec![Precondition::NodeExists],
        ));
    }
    if input.code.is_some() && input.key.is_none() && action.kind != ProjectionActionKind::Press {
        return Err(invalid("code requires key"));
    }
    if matches!(
        action.kind,
        ProjectionActionKind::Click | ProjectionActionKind::Select
    ) && (input.key.is_some()
        || input.code.is_some()
        || (action.kind == ProjectionActionKind::Click && input.value.is_some()))
    {
        return Err(invalid(
            "arguments do not match projected action; use operation=press for a key",
        ));
    }
    Ok(match action.kind {
        ProjectionActionKind::Pointer | ProjectionActionKind::Upload => {
            return Err(invalid("explicit interaction required"));
        }
        ProjectionActionKind::Click => (
            ActionKind::Click { count: 1 },
            vec![Precondition::NodeExists, Precondition::HasLayout],
        ),
        ProjectionActionKind::Select => (
            ActionKind::Select {
                value: input.value.ok_or_else(|| missing_input(action, "value"))?,
                requested: String::new(),
            },
            vec![Precondition::NodeExists],
        ),
        ProjectionActionKind::Press => {
            let key = input
                .key
                .or(input.value)
                .ok_or_else(|| missing_input(action, "key"))?;
            (
                press_kind(action, key, input.code)?,
                vec![Precondition::NodeExists],
            )
        }
        ProjectionActionKind::Fill => {
            let Some(value) = input.value else {
                let key = input.key.ok_or_else(|| missing_input(action, "value"))?;
                return Ok((
                    press_kind(action, key, input.code)?,
                    vec![Precondition::NodeExists],
                ));
            };
            (
                ActionKind::Fill { text: value },
                vec![Precondition::NodeExists],
            )
        }
    })
}

fn press_kind(
    action: &ProjectedAction,
    key: String,
    code: Option<String>,
) -> Result<ActionKind, ActionError> {
    if !matches!(
        key.as_str(),
        "Enter"
            | "Escape"
            | "Tab"
            | "Backspace"
            | "Delete"
            | "ArrowLeft"
            | "ArrowRight"
            | "ArrowUp"
            | "ArrowDown"
            | "Home"
            | "End"
            | "PageUp"
            | "PageDown"
            | "Space"
            | " "
    ) || code.as_ref().is_some_and(String::is_empty)
    {
        return Err(ActionError::InvalidInput {
            action_id: action.id.get(),
            reason: "unsupported command key or empty code; use type for text (modifier chords are not supported)".to_owned(),
        });
    }
    let default_code = if key == " " {
        "Space".to_owned()
    } else {
        key.clone()
    };
    Ok(ActionKind::Press {
        code: code.unwrap_or(default_code),
        key: if key == "Space" { " ".to_owned() } else { key },
        modifiers: 0,
    })
}

fn current_action(action: &ProjectedAction) -> CurrentAction {
    CurrentAction {
        action_ref: ActionRef::new(u64::from(action.id.get()) + 1),
        action_revision: ActionRevision::new(u64::from(action.id.get())),
        binding_revision: BindingRevision::new(u64::from(action.entity.get())),
        entity_ref: Some(EntityRef::new(u64::from(action.entity.get()))),
    }
}

fn missing_input(action: &ProjectedAction, argument: &'static str) -> ActionError {
    ActionError::MissingInput {
        action_id: action.id.get(),
        kind: action.kind,
        argument,
    }
}

/// One action currently offered by the projection.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) struct CurrentAction {
    /// Action reference.
    pub action_ref: ActionRef,
    /// Material revision.
    pub action_revision: ActionRevision,
    /// Entity/node binding revision.
    pub binding_revision: BindingRevision,
    /// Bound entity, when any.
    pub entity_ref: Option<EntityRef>,
}

/// The current action versions a descriptor must match.
#[cfg(test)]
#[derive(Clone, Debug, Default)]
pub(crate) struct ActionCatalog {
    actions: BTreeMap<ActionRef, CurrentAction>,
}

#[cfg(test)]
impl ActionCatalog {
    /// An empty catalog.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds or replaces one action.
    pub fn insert(&mut self, action: CurrentAction) {
        self.actions.insert(action.action_ref, action);
    }

    /// An action by reference.
    #[must_use]
    pub fn get(&self, action_ref: ActionRef) -> Option<&CurrentAction> {
        self.actions.get(&action_ref)
    }
}

#[derive(Clone, PartialEq, Eq, Debug)]
struct JournalEntry {
    node: NodeRef,
    action_ref: ActionRef,
    outcome: ExecutionOutcome,
}

/// Executes validated actions and deduplicates known request ids.
#[derive(Clone, Debug, Default)]
pub struct Executor {
    journal: BTreeMap<String, JournalEntry>,
}

impl Executor {
    /// Creates an empty executor with an empty request journal.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Executes one action against a pinned state.
    ///
    /// A repeated `request_id` returns the previous outcome without sending
    /// again. A lost response is reported as `Unknown`, never retried.
    #[cfg(test)]
    pub(crate) fn execute(
        &mut self,
        adapter: &mut dyn BrowserAdapter,
        state: &CanonicalState,
        catalog: &ActionCatalog,
        descriptor: &ActionDescriptor,
        request_id: &str,
    ) -> Result<ExecutionOutcome, ActionError> {
        if let Some(outcome) = self.journaled(descriptor, request_id)? {
            return Ok(outcome);
        }
        let current_action =
            catalog
                .get(descriptor.action_ref)
                .ok_or(ActionError::UnknownAction {
                    action_ref: descriptor.action_ref,
                })?;
        check_current(current_action, descriptor)?;
        self.execute_checked(adapter, state, descriptor, request_id)
    }

    /// Executes a prepared action against a pinned state.
    ///
    /// This is the only path new callers need: preparation already encoded the
    /// projection id, and the journal still deduplicates an identical retry.
    pub fn execute_prepared(
        &mut self,
        adapter: &mut dyn BrowserAdapter,
        state: &CanonicalState,
        prepared: &PreparedAction,
        request_id: &str,
    ) -> Result<ExecutionOutcome, ActionError> {
        if let Some(outcome) = self.journaled(prepared.descriptor(), request_id)? {
            return Ok(outcome);
        }
        if prepared.state_id != state.id() {
            return Err(ActionError::WrongState {
                expected: prepared.state_id,
                actual: state.id(),
            });
        }
        self.execute_checked(adapter, state, &prepared.descriptor, request_id)
    }

    fn journaled(
        &self,
        descriptor: &ActionDescriptor,
        request_id: &str,
    ) -> Result<Option<ExecutionOutcome>, ActionError> {
        let Some(previous) = self.journal.get(request_id) else {
            return Ok(None);
        };
        if previous.action_ref != descriptor.action_ref || previous.node != descriptor.node_ref {
            return Err(ActionError::RequestIdReused {
                request_id: request_id.to_owned(),
                existing: previous.action_ref,
            });
        }
        Ok(Some(previous.outcome.clone()))
    }

    #[allow(clippy::too_many_lines)]
    fn execute_checked(
        &mut self,
        adapter: &mut dyn BrowserAdapter,
        state: &CanonicalState,
        descriptor: &ActionDescriptor,
        request_id: &str,
    ) -> Result<ExecutionOutcome, ActionError> {
        let node = state
            .node(descriptor.node_ref)
            .ok_or_else(|| ActionError::StaleTarget {
                node: descriptor.node_ref,
                reason: "node is not present in the observed state".to_owned(),
            })?;

        let current = current_material(state, node);
        compare_material(descriptor, &current)?;

        for precondition in &descriptor.preconditions {
            if let Err(reason) = precondition.check(node) {
                return Err(ActionError::PreconditionChanged {
                    node: descriptor.node_ref,
                    condition: precondition.describe(),
                    reason,
                });
            }
        }

        if matches!(descriptor.kind, ActionKind::Upload(_))
            && !(node.node_name.eq_ignore_ascii_case("input")
                && node
                    .attributes
                    .get("type")
                    .is_some_and(|ty| ty.eq_ignore_ascii_case("file")))
        {
            return Err(ActionError::NotActionable {
                node: descriptor.node_ref,
                reason: "upload requires a file input".into(),
            });
        }
        let hit_point = if matches!(
            descriptor.kind,
            ActionKind::Click { .. } | ActionKind::Hover | ActionKind::Drag(_)
        ) || (matches!(
            descriptor.kind,
            ActionKind::Fill { .. } | ActionKind::Type { .. }
        ) && adapter.requires_edit_hit())
        {
            adapter.capabilities().require(Capability::HitTest)?;
            Some(prepare_click(adapter, state, descriptor, node, &current)?)
        } else {
            validate_target(adapter, state, descriptor, &current, None)?;
            None
        };

        let input =
            if let (ActionKind::Drag(destination), Some(from)) = (&descriptor.kind, hit_point) {
                let other =
                    state
                        .node(destination.node_ref)
                        .ok_or_else(|| ActionError::StaleTarget {
                            node: destination.node_ref,
                            reason: "destination is not present".into(),
                        })?;
                let material = current_material(state, other);
                compare_material(destination, &material)?;
                let to = prepare_click(adapter, state, destination, other, &material)?;
                // Preparing the destination can scroll or move the source.
                let source = validate_target(adapter, state, descriptor, &current, Some(from))?;
                check_hit(state, descriptor, &source)?;
                Input::Drag { from, to }
            } else {
                input_for(descriptor, node, hit_point)?
            };
        let receipt = match adapter.dispatch(&DispatchRequest {
            node_ref: descriptor.node_ref,
            input,
            request_id: request_id.to_owned(),
        }) {
            Ok(receipt) => receipt,
            Err(error) => match error {
                AdapterError::UnsupportedCapability { .. }
                | AdapterError::TargetNotFound { .. }
                | AdapterError::InputRejected { .. }
                | AdapterError::FrameUnavailable { .. } => {
                    return Err(ActionError::Adapter(error));
                }
                // Once input may have reached the page, a failed response is
                // unknown. Never blind-retry a side effect.
                AdapterError::Timeout { .. }
                | AdapterError::Disconnected
                | AdapterError::Protocol { .. }
                | AdapterError::InvalidResponse { .. } => {
                    let outcome = ExecutionOutcome {
                        action_ref: descriptor.action_ref,
                        request_id: request_id.to_owned(),
                        dispatch: DispatchStatus::Unknown,
                        effect: EffectStatus::Inconclusive,
                        observed_state: state.id(),
                        detail: Some(error.to_string()),
                    };
                    self.journal.insert(
                        request_id.to_owned(),
                        JournalEntry {
                            node: descriptor.node_ref,
                            action_ref: descriptor.action_ref,
                            outcome: outcome.clone(),
                        },
                    );
                    return Ok(outcome);
                }
            },
        };

        let dispatch = if receipt.acknowledged {
            DispatchStatus::Acknowledged
        } else {
            DispatchStatus::Sent
        };
        let (effect, detail) = match evaluate_effect(adapter, descriptor, node) {
            Ok(effect) => (effect, None),
            Err(error) => (
                EffectStatus::Inconclusive,
                Some(format!(
                    "dispatch succeeded but effect check failed: {error}"
                )),
            ),
        };

        let outcome = ExecutionOutcome {
            action_ref: descriptor.action_ref,
            request_id: request_id.to_owned(),
            dispatch,
            effect,
            observed_state: state.id(),
            detail,
        };
        self.journal.insert(
            request_id.to_owned(),
            JournalEntry {
                node: descriptor.node_ref,
                action_ref: descriptor.action_ref,
                outcome: outcome.clone(),
            },
        );
        Ok(outcome)
    }

    /// A previous outcome by request id.
    #[must_use]
    pub fn outcome(&self, request_id: &str) -> Option<&ExecutionOutcome> {
        self.journal.get(request_id).map(|entry| &entry.outcome)
    }
}

#[cfg(test)]
fn check_current(
    current_action: &CurrentAction,
    descriptor: &ActionDescriptor,
) -> Result<(), ActionError> {
    if current_action.action_revision != descriptor.action_revision {
        return Err(ActionError::ActionRevisionChanged {
            action_ref: descriptor.action_ref,
            expected: descriptor.action_revision,
            current: current_action.action_revision,
        });
    }
    if current_action.binding_revision != descriptor.binding_revision {
        return Err(ActionError::BindingChanged {
            node: descriptor.node_ref,
            field: "binding_revision".to_owned(),
            expected: descriptor.binding_revision.to_string(),
            actual: Some(current_action.binding_revision.to_string()),
        });
    }
    if current_action.entity_ref != descriptor.entity_ref {
        return Err(ActionError::BindingChanged {
            node: descriptor.node_ref,
            field: "entity_ref".to_owned(),
            expected: format!("{:?}", descriptor.entity_ref),
            actual: current_action
                .entity_ref
                .map(|entity| format!("{entity:?}")),
        });
    }
    Ok(())
}

fn compare_material(
    descriptor: &ActionDescriptor,
    current: &MaterialContext,
) -> Result<(), ActionError> {
    let checks = [
        (
            "role",
            descriptor.material.role.as_ref(),
            current.role.as_ref(),
        ),
        (
            "name",
            descriptor.material.name.as_ref(),
            current.name.as_ref(),
        ),
    ];
    for (field, expected, actual) in checks {
        if let Some(expected) = expected
            && actual != Some(expected)
        {
            return Err(ActionError::BindingChanged {
                node: descriptor.node_ref,
                field: field.to_owned(),
                expected: expected.clone(),
                actual: actual.cloned(),
            });
        }
    }

    if descriptor.material.entity.is_some() && current.entity != descriptor.material.entity {
        return Err(ActionError::BindingChanged {
            node: descriptor.node_ref,
            field: "entity".to_owned(),
            expected: format!("{:?}", descriptor.material.entity),
            actual: current.entity.map(|entity| format!("{entity:?}")),
        });
    }
    for (field, expected, actual) in [
        (
            "field",
            descriptor.material.field.as_ref(),
            current.field.as_ref(),
        ),
        (
            "value",
            descriptor.material.value.as_ref(),
            current.value.as_ref(),
        ),
    ] {
        if let Some(expected) = expected
            && actual != Some(expected)
        {
            return Err(ActionError::BindingChanged {
                node: descriptor.node_ref,
                field: field.to_owned(),
                expected: expected.clone(),
                actual: actual.cloned(),
            });
        }
    }
    Ok(())
}

fn accepts_hit(state: &CanonicalState, target: NodeRef, hit: NodeRef, click: bool) -> bool {
    if hit.target() != target.target()
        || hit.frame() != target.frame()
        || hit.document_epoch() != target.document_epoch()
    {
        return false;
    }
    let Some(document) = state.documents().iter().find(|document| {
        document.target() == target.target() && document.frame() == target.frame()
    }) else {
        return false;
    };
    let Some(mut index) = document
        .nodes()
        .iter()
        .position(|node| node.node_ref == hit)
    else {
        return false;
    };
    loop {
        let inner = &document.nodes()[index];
        if inner.node_ref == target {
            return true;
        }
        let Some(parent) = document.parents()[index] else {
            return false;
        };
        // A hit on a decorative descendant can bubble to the intended
        // control. Crossing another control boundary can dispatch both.
        if click
            && (inner.click_listener == Some(true)
                || matches!(
                    inner.node_name.to_ascii_lowercase().as_str(),
                    "button" | "input" | "textarea" | "select" | "summary"
                )
                || (inner.node_name.eq_ignore_ascii_case("a")
                    && inner.attributes.contains_key("href"))
                || inner.attributes.get("role").is_some_and(|role| {
                    matches!(
                        role.to_ascii_lowercase().as_str(),
                        "button"
                            | "link"
                            | "checkbox"
                            | "radio"
                            | "option"
                            | "tab"
                            | "menuitem"
                            | "switch"
                            | "combobox"
                    )
                })
                || (inner.node_name.eq_ignore_ascii_case("li")
                    && document.nodes()[parent as usize].node_ref == target
                    && matches!(
                        document.nodes()[parent as usize]
                            .node_name
                            .to_ascii_lowercase()
                            .as_str(),
                        "ul" | "ol"
                    )))
        {
            return false;
        }
        index = parent as usize;
    }
}

fn current_material(state: &CanonicalState, node: &DomNode) -> MaterialContext {
    // The projection derives role and name from the DOM. Reading the AX role
    // or the raw tag here would reject a live target that the projection had
    // already named correctly, for example a `<button>` whose AX role is
    // `none` or a `<span role="combobox">`.
    let role = Some(state_core::projection::role_from_parts_with_type(
        &node.node_name,
        node.attributes.get("role").map(String::as_str),
        node.attributes.get("type").map(String::as_str),
    ));
    let name = state
        .document(node.node_ref.target(), node.node_ref.frame())
        .and_then(|document| {
            let topology = document.topology();
            state_core::projection::computed_name(document, &topology, node).map(|(text, _)| text)
        });

    let field = node
        .attributes
        .get("name")
        .cloned()
        .or_else(|| node.attributes.get("id").cloned());
    let value = node.control_value().map(str::to_owned);

    MaterialContext {
        role,
        name,
        entity: None,
        field,
        value,
    }
}

fn click_point(
    descriptor: &ActionDescriptor,
    node: &DomNode,
) -> Result<Option<(f64, f64)>, ActionError> {
    if !matches!(
        descriptor.kind,
        ActionKind::Click { .. } | ActionKind::Hover | ActionKind::Drag(_)
    ) {
        return Ok(None);
    }
    let rect = node.layout.ok_or_else(|| ActionError::NeedsObservation {
        scope: "geometry".to_owned(),
        reason: "pointer action requires a current layout box".to_owned(),
    })?;
    if !rect.has_area() {
        return Err(ActionError::NotActionable {
            node: descriptor.node_ref,
            reason: "layout box has no positive area".to_owned(),
        });
    }
    Ok(Some((
        rect.x + rect.width / 2.0,
        rect.y + rect.height / 2.0,
    )))
}

fn validate_target(
    adapter: &mut dyn BrowserAdapter,
    state: &CanonicalState,
    descriptor: &ActionDescriptor,
    current: &MaterialContext,
    point: Option<(f64, f64)>,
) -> Result<TargetValidation, ActionError> {
    let validation = adapter.validate(descriptor.node_ref, point)?;
    if !validation.exists || !validation.route_matches || !validation.attached {
        return Err(ActionError::StaleTarget {
            node: descriptor.node_ref,
            reason: "adapter validation failed for the route or node".to_owned(),
        });
    }
    if validation.material.disabled == Some(true) {
        return Err(ActionError::NotActionable {
            node: descriptor.node_ref,
            reason: "control is disabled in the current page".to_owned(),
        });
    }
    if let Some(address) = &descriptor.child
        && (address.child != descriptor.node_ref || !adapter.validate_child(address)?)
    {
        return Err(ActionError::PreconditionChanged {
            node: descriptor.node_ref,
            condition: "child address".into(),
            reason: "listener, child or membership changed or unavailable".into(),
        });
    }
    if let Some(scope) = &descriptor.option_scope
        && !adapter.validate_option_scope(scope, descriptor.node_ref)?
    {
        return Err(ActionError::PreconditionChanged {
            node: descriptor.node_ref,
            condition: "declared option scope".into(),
            reason: "controller, list or membership changed or unavailable".into(),
        });
    }
    if matches!(descriptor.kind, ActionKind::Click { .. })
        && let Some(anchor) = state.node(descriptor.node_ref)
        && (anchor.node_name.eq_ignore_ascii_case("a")
            || anchor.node_name.eq_ignore_ascii_case("area"))
    {
        let id = anchor.node_ref;
        let base = state
            .document(id.target(), id.frame())
            .and_then(|d| d.base_url());
        let href = anchor.attributes.get("href");
        if href != validation.material.href.as_ref()
            || validation.material.base_url.is_none()
            || (href.is_some() && base != validation.material.base_url.as_deref())
        {
            return Err(ActionError::PreconditionChanged {
                node: id,
                condition: "link destination".into(),
                reason: "href or document base changed or unavailable".into(),
            });
        }
    }
    compare_material(
        descriptor,
        &MaterialContext {
            role: validation
                .material
                .role
                .clone()
                .or_else(|| current.role.clone()),
            name: validation
                .material
                .name
                .clone()
                .or_else(|| current.name.clone()),
            entity: current.entity,
            field: validation
                .material
                .field
                .clone()
                .or_else(|| current.field.clone()),
            value: validation
                .material
                .value
                .clone()
                .or_else(|| current.value.clone()),
        },
    )?;
    Ok(validation)
}

fn check_hit(
    state: &CanonicalState,
    descriptor: &ActionDescriptor,
    validation: &TargetValidation,
) -> Result<(), ActionError> {
    let Some(hit) = validation.hit else {
        return Err(ActionError::NeedsObservation {
            scope: "geometry".to_owned(),
            reason: "the target has no hit-testable point in the current viewport".to_owned(),
        });
    };
    if !accepts_hit(
        state,
        descriptor.node_ref,
        hit,
        matches!(descriptor.kind, ActionKind::Click { .. }),
    ) {
        return Err(ActionError::Obstructed {
            node: descriptor.node_ref,
            hit,
            attempts: 1,
        });
    }
    Ok(())
}

const CLICK_PREPARATION_ATTEMPTS: usize = 3;
const CLICK_PREPARATION_INTERVAL: Duration = Duration::from_millis(50);

fn prepare_click(
    adapter: &mut dyn BrowserAdapter,
    state: &CanonicalState,
    descriptor: &ActionDescriptor,
    node: &DomNode,
    current: &MaterialContext,
) -> Result<(f64, f64), ActionError> {
    let sample_point = |adapter: &mut dyn BrowserAdapter| match adapter.pointer_point(
        descriptor.node_ref,
        matches!(descriptor.kind, ActionKind::Click { .. }),
    )? {
        LiveClickPoint::HiddenDocument => Err(ActionError::NeedsObservation {
            scope: "visibility".to_owned(),
            reason: format!(
                "document hidden (background tab or hidden window); switch to tab {} or make its window visible, then refresh and recheck the target",
                descriptor.node_ref.target().get()
            ),
        }),
        sample => Ok(sample),
    };
    if sample_point(adapter)? == LiveClickPoint::Unsupported {
        let point =
            click_point(descriptor, node)?.ok_or_else(|| ActionError::NeedsObservation {
                scope: "geometry".into(),
                reason: "edit requires live geometry".into(),
            })?;
        let validation = validate_target(adapter, state, descriptor, current, Some(point))?;
        check_hit(state, descriptor, &validation)?;
        return Ok(point);
    }

    // Validate before preparation can scroll/lazy-load the page, then repeat
    // after each preparation. Material/route failures are never retried.
    validate_target(adapter, state, descriptor, current, None)?;
    let mut previous: Option<(f64, f64)> = None;
    let mut last_error = ActionError::NeedsObservation {
        scope: "geometry".to_owned(),
        reason: "click preparation did not produce a live point".to_owned(),
    };
    for attempt in 0..CLICK_PREPARATION_ATTEMPTS {
        adapter.prepare_pointer(descriptor.node_ref)?;
        let sample = sample_point(adapter)?;
        let point = match &sample {
            LiveClickPoint::Ready { x, y } if x.is_finite() && y.is_finite() => Some((*x, *y)),
            _ => None,
        };
        let validation = validate_target(adapter, state, descriptor, current, point)?;
        if let Some(point) = point {
            let hit = check_hit(state, descriptor, &validation);
            let stable = previous.is_some_and(|previous| {
                (point.0 - previous.0).abs() <= 0.5 && (point.1 - previous.1).abs() <= 0.5
            });
            if stable && hit.is_ok() {
                return Ok(point);
            }
            last_error = hit.err().unwrap_or_else(|| ActionError::NotActionable {
                node: descriptor.node_ref,
                reason: "live click point has not stabilized".to_owned(),
            });
            previous = Some(point);
        } else {
            last_error = ActionError::NeedsObservation {
                scope: "geometry".to_owned(),
                reason: match sample {
                    LiveClickPoint::NotReady { reason } => reason,
                    _ => {
                        "adapter did not provide finite live geometry during preparation".to_owned()
                    }
                },
            };
            previous = None;
        }
        if attempt + 1 < CLICK_PREPARATION_ATTEMPTS {
            std::thread::sleep(CLICK_PREPARATION_INTERVAL);
        }
    }
    match &mut last_error {
        ActionError::Obstructed { attempts, .. } => *attempts = CLICK_PREPARATION_ATTEMPTS,
        ActionError::NeedsObservation { reason, .. }
        | ActionError::NotActionable { reason, .. } => {
            *reason = format!(
                "{reason}; exhausted {CLICK_PREPARATION_ATTEMPTS} pre-dispatch preparation attempts"
            );
        }
        _ => {}
    }
    Err(last_error)
}

fn input_for(
    descriptor: &ActionDescriptor,
    _node: &DomNode,
    point: Option<(f64, f64)>,
) -> Result<Input, ActionError> {
    match &descriptor.kind {
        ActionKind::Upload(path) => Ok(Input::Upload(path.clone())),
        ActionKind::Hover => {
            let (x, y) = point.ok_or_else(|| ActionError::NeedsObservation {
                scope: "geometry".into(),
                reason: "hover has no point".into(),
            })?;
            Ok(Input::Move { x, y })
        }
        ActionKind::Drag(_) => Err(ActionError::NeedsObservation {
            scope: "geometry".into(),
            reason: "drag needs two points".into(),
        }),
        ActionKind::Click { count } => {
            let (x, y) = point.ok_or_else(|| ActionError::NeedsObservation {
                scope: "geometry".to_owned(),
                reason: "click has no point".to_owned(),
            })?;
            Ok(Input::Click {
                x,
                y,
                button: MouseButton::Left,
                count: *count,
            })
        }
        ActionKind::Fill { text } => Ok(Input::Fill(text.clone())),
        ActionKind::Type { text } => Ok(Input::Text(text.clone())),
        ActionKind::Press {
            key,
            code,
            modifiers,
        } => Ok(Input::Key {
            key: key.clone(),
            code: code.clone(),
            modifiers: *modifiers,
        }),
        ActionKind::Scroll { delta_x, delta_y } => Ok(Input::Scroll {
            delta_x: *delta_x,
            delta_y: *delta_y,
        }),
        ActionKind::Select { value, requested } => Ok(Input::Select {
            value: value.clone(),
            requested: requested.clone(),
        }),
    }
}

fn evaluate_effect(
    adapter: &mut dyn BrowserAdapter,
    descriptor: &ActionDescriptor,
    node: &DomNode,
) -> Result<EffectStatus, ActionError> {
    let Some(postcondition) = &descriptor.postcondition else {
        return Ok(EffectStatus::Inconclusive);
    };

    let outcome = adapter.wait(&WaitPredicate::Expression {
        target: descriptor.node_ref.target(),
        expression: postcondition.expression.clone(),
        expected: postcondition.expected.clone(),
    })?;
    let _ = node;
    Ok(if outcome.satisfied {
        EffectStatus::Satisfied
    } else if outcome.timed_out {
        EffectStatus::Timeout
    } else {
        EffectStatus::Unsatisfied
    })
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use adapter_api::mock::MockAdapter;
    use adapter_api::{Capability, Support, TargetValidation};
    use state_core::builder::{CaptureEnvelope, StateBuilder};
    use state_core::capture::{
        AxNodeCapture, DocumentCapture, DomNodeCapture, NodeType, PageCapture, Rect,
    };
    use state_core::coverage::{Consistency, Coverage, ScopeId, Timestamp};
    use state_core::ids::{
        ActionRef, ActionRevision, BindingRevision, ConnectionEpoch, DocumentEpoch, FrameId,
        NodeRef, TargetId,
    };
    use state_core::projection::{ProjectionActionKind, SemanticProjector};

    use super::*;

    fn select_state() -> CanonicalState {
        let element = |backend: u64,
                       parent: Option<u32>,
                       name: &str,
                       attrs: &[(&str, &str)],
                       text: Option<&str>| DomNodeCapture {
            backend_node_id: backend,
            parent,
            node_type: if name == "#document" {
                NodeType::Document
            } else {
                NodeType::Element
            },
            node_name: name.to_owned(),
            node_value: text.map(ToOwned::to_owned),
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
        };
        let capture = PageCapture {
            connection_epoch: ConnectionEpoch::new(1),
            captured_from: Timestamp::from_millis(1),
            captured_to: Timestamp::from_millis(2),
            consistency: Consistency::BestEffort,
            documents: vec![DocumentCapture {
                base_url: None,
                target: TargetId::new(1),
                frame: FrameId::new(2),
                document_epoch: DocumentEpoch::new(3),
                url: "https://example.test/".to_owned(),
                title: "Select".to_owned(),
                nodes: vec![
                    element(1, None, "#document", &[], None),
                    element(2, Some(0), "SELECT", &[("aria-label", "Choice")], None),
                    element(3, Some(1), "OPTION", &[("value", "1")], Some("Option 1")),
                    element(4, Some(1), "OPTION", &[("value", "2")], Some("Option 2")),
                    element(
                        5,
                        Some(1),
                        "OPTION",
                        &[("value", "3"), ("disabled", "true")],
                        Some("Disabled"),
                    ),
                ],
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
    fn select_accepts_a_visible_option_label() {
        let state = select_state();
        let projection = SemanticProjector::flat(&state);
        let action = projection
            .actions
            .iter()
            .find(|action| action.kind == ProjectionActionKind::Select)
            .expect("select action");
        for (input, expected) in [("Option 2", "2"), ("2", "2")] {
            let prepared = prepare_action(
                &projection,
                action.id.get(),
                ActionInput {
                    value: Some(input.to_owned()),
                    ..ActionInput::default()
                },
            )
            .expect("prepare by value or label");
            assert_eq!(
                prepared.descriptor().kind,
                ActionKind::Select {
                    value: expected.to_owned(),
                    requested: input.to_owned()
                }
            );
        }
    }

    fn demo_state() -> (CanonicalState, NodeRef) {
        demo_state_with_name(Some("Save"))
    }

    fn demo_button(name: Option<&str>) -> DomNodeCapture {
        let mut button = DomNodeCapture {
            backend_node_id: 3,
            parent: Some(0),
            node_type: NodeType::Element,
            node_name: "BUTTON".to_owned(),
            node_value: None,
            current_value: None,
            selected_option: None,
            attributes: [("class".to_owned(), "primary".to_owned())]
                .into_iter()
                .collect(),
            ax_node_id: Some("ax-1".to_owned()),
            layout: Some(Rect {
                x: 10.0,
                y: 20.0,
                width: 100.0,
                height: 40.0,
            }),
            computed_style: BTreeMap::new(),
            click_listener: None,
        };
        if let Some(name) = name {
            button
                .attributes
                .insert("aria-label".to_owned(), name.to_owned());
        }
        button
    }

    fn demo_state_with_name(name: Option<&str>) -> (CanonicalState, NodeRef) {
        let capture = PageCapture {
            connection_epoch: ConnectionEpoch::new(1),
            captured_from: Timestamp::from_millis(1),
            captured_to: Timestamp::from_millis(2),
            consistency: Consistency::BestEffort,
            documents: vec![DocumentCapture {
                base_url: None,
                target: TargetId::new(1),
                frame: FrameId::new(2),
                document_epoch: DocumentEpoch::new(3),
                url: "https://example.test/".to_owned(),
                title: "Fixture".to_owned(),
                nodes: vec![
                    DomNodeCapture {
                        backend_node_id: 1,
                        parent: None,
                        node_type: NodeType::Document,
                        node_name: "#document".to_owned(),
                        node_value: None,
                        current_value: None,
                        selected_option: None,
                        attributes: BTreeMap::new(),
                        ax_node_id: None,
                        layout: None,
                        computed_style: BTreeMap::new(),
                        click_listener: None,
                    },
                    demo_button(name),
                    DomNodeCapture {
                        backend_node_id: 4,
                        parent: Some(0),
                        node_type: NodeType::Element,
                        node_name: "INPUT".to_owned(),
                        node_value: None,
                        current_value: None,
                        selected_option: None,
                        attributes: [
                            ("aria-label".to_owned(), "Destination".to_owned()),
                            ("name".to_owned(), "destination".to_owned()),
                            ("value".to_owned(), "old".to_owned()),
                        ]
                        .into_iter()
                        .collect(),
                        ax_node_id: None,
                        layout: Some(Rect {
                            x: 10.0,
                            y: 70.0,
                            width: 100.0,
                            height: 20.0,
                        }),
                        computed_style: BTreeMap::new(),
                        click_listener: None,
                    },
                ],
            }],
            ax_nodes: vec![AxNodeCapture {
                target: None,
                frame: None,
                ax_id: "ax-1".to_owned(),
                parent_id: None,
                ignored: false,
                role: Some("button".to_owned()),
                name: name.map(str::to_owned),
                description: None,
                backend_node_id: Some(3),
                properties: BTreeMap::new(),
            }],
            scopes: [(ScopeId::from("page"), Coverage::CompleteInScope)]
                .into_iter()
                .collect(),
            evidence: BTreeMap::default(),
            issues: Vec::new(),
        };
        let outcome = StateBuilder::new(ConnectionEpoch::new(1))
            .accept(&CaptureEnvelope {
                generation: 1,
                capture,
            })
            .expect("state");
        let node = outcome.state.documents()[0].nodes()[1].node_ref;
        (outcome.state, node)
    }

    fn catalog() -> ActionCatalog {
        let mut catalog = ActionCatalog::new();
        catalog.insert(CurrentAction {
            action_ref: ActionRef::new(7),
            action_revision: ActionRevision::new(1),
            binding_revision: BindingRevision::new(1),
            entity_ref: None,
        });
        catalog
    }

    #[test]
    fn an_unnamed_projected_action_executes_without_inventing_a_name() {
        let (state, node) = demo_state_with_name(None);
        let projection = SemanticProjector::flat(&state);
        let action = projection
            .actions
            .iter()
            .find(|action| action.node_ref == node)
            .expect("unnamed action");
        assert_eq!(action.name, "");
        let prepared =
            prepare_action(&projection, action.id.get(), ActionInput::default()).expect("prepare");
        let mut adapter = adapter(node);
        let outcome = Executor::new()
            .execute_prepared(&mut adapter, &state, &prepared, "unnamed-click")
            .expect("an unnamed action must not reject its own canonical material");
        assert_eq!(outcome.dispatch, DispatchStatus::Acknowledged);
        assert_eq!(adapter.dispatches().len(), 1);
        assert_eq!(
            prepared.descriptor().material.name,
            None,
            "missing name evidence is not an observed empty name"
        );
    }

    #[test]
    fn legacy_nonempty_names_remain_required_without_provenance() {
        let (state, node) = demo_state();
        let mut projection = SemanticProjector::flat(&state);
        let action = projection
            .actions
            .iter_mut()
            .find(|action| action.node_ref == node)
            .expect("named action");
        action.name_provenance = None;
        let id = action.id.get();
        let prepared =
            prepare_action(&projection, id, ActionInput::default()).expect("legacy action");
        assert_eq!(prepared.descriptor().material.name.as_deref(), Some("Save"));
        let mut validation = live_validation(Some(node));
        validation.material.name = Some("Different operation".to_owned());
        let mut adapter = MockAdapter::new();
        adapter.push_validation(validation);
        let error = Executor::new()
            .execute_prepared(&mut adapter, &state, &prepared, "legacy-name")
            .expect_err("legacy known names are still checked");
        assert!(matches!(error, ActionError::BindingChanged { ref field, .. } if field == "name"));
        assert_eq!(adapter.dispatches(), []);
    }

    #[test]
    fn explicitly_empty_name_evidence_still_rejects_a_live_name_change() {
        let (state, node) = demo_state_with_name(Some(""));
        let projection = SemanticProjector::flat(&state);
        let action = projection
            .actions
            .iter()
            .find(|action| action.node_ref == node)
            .expect("empty named action");
        let prepared =
            prepare_action(&projection, action.id.get(), ActionInput::default()).expect("prepare");
        assert_eq!(prepared.descriptor().material.name.as_deref(), Some(""));
        let mut validation = live_validation(Some(node));
        validation.material.name = Some("Different operation".to_owned());
        let mut adapter = MockAdapter::new();
        adapter.push_validation(validation);
        let error = Executor::new()
            .execute_prepared(&mut adapter, &state, &prepared, "renamed-empty")
            .expect_err("known empty is a real material expectation");
        assert!(matches!(error, ActionError::BindingChanged { ref field, .. } if field == "name"));
        assert_eq!(adapter.dispatches(), []);
    }

    #[test]
    fn a_known_name_becoming_observed_empty_is_not_accepted_as_unknown() {
        let (state, node) = demo_state();
        let projection = SemanticProjector::flat(&state);
        let action = projection
            .actions
            .iter()
            .find(|action| action.node_ref == node)
            .expect("named action");
        let prepared =
            prepare_action(&projection, action.id.get(), ActionInput::default()).expect("prepare");
        let mut validation = live_validation(Some(node));
        validation.material.name = Some(String::new());
        let mut adapter = MockAdapter::new();
        adapter.push_validation(validation);
        let error = Executor::new()
            .execute_prepared(&mut adapter, &state, &prepared, "removed-name")
            .expect_err("name removal changes material");
        assert!(matches!(error, ActionError::BindingChanged { ref field, .. } if field == "name"));
        assert_eq!(adapter.dispatches(), []);
    }

    fn descriptor(node: NodeRef) -> ActionDescriptor {
        ActionDescriptor {
            child: None,
            option_scope: None,
            action_ref: ActionRef::new(7),
            action_revision: ActionRevision::new(1),
            node_ref: node,
            entity_ref: None,
            binding_revision: BindingRevision::new(1),
            kind: ActionKind::Click { count: 1 },
            material: MaterialContext {
                role: Some("button".to_owned()),
                name: Some("Save".to_owned()),
                ..MaterialContext::default()
            },
            preconditions: vec![Precondition::HasLayout],
            postcondition: None,
        }
    }

    fn adapter(node: NodeRef) -> MockAdapter {
        let mut adapter = MockAdapter::new();
        adapter.push_validation(TargetValidation {
            material: ValidatedMaterial::default(),
            exists: true,
            route_matches: true,
            attached: true,
            hit: Some(node),
            checked_at: Timestamp::from_millis(3),
        });
        adapter
    }

    use adapter_api::ValidatedMaterial;

    fn live_validation(hit: Option<NodeRef>) -> TargetValidation {
        TargetValidation {
            material: ValidatedMaterial::default(),
            exists: true,
            route_matches: true,
            attached: true,
            hit,
            checked_at: Timestamp::from_millis(3),
        }
    }

    fn live_adapter(
        points: Vec<LiveClickPoint>,
        validations: Vec<TargetValidation>,
    ) -> MockAdapter {
        let mut adapter = MockAdapter::new();
        for point in points {
            adapter.push_click_point(point);
        }
        for validation in validations {
            adapter.push_validation(validation);
        }
        adapter
    }

    fn live_point() -> LiveClickPoint {
        LiveClickPoint::Ready { x: 60.0, y: 40.0 }
    }

    #[test]
    fn hidden_document_stops_preparation_at_the_first_hidden_sample() {
        let (state, node) = demo_state();
        for before in 0..=1 {
            let mut samples = vec![live_point(); before];
            samples.push(LiveClickPoint::HiddenDocument);
            let mut adapter = live_adapter(samples, vec![live_validation(None)]);
            let err = Executor::new()
                .execute(
                    &mut adapter,
                    &state,
                    &catalog(),
                    &descriptor(node),
                    "hidden",
                )
                .unwrap_err();
            assert!(
                matches!(err, ActionError::NeedsObservation { scope, .. } if scope == "visibility")
            );
            assert_eq!(adapter.scrolls().len(), before);
            assert_eq!(adapter.click_point_calls(), before + 1);
            assert_eq!(adapter.dispatches(), []);
        }
    }

    #[test]
    fn live_click_retries_a_transient_cover_before_sending_once() {
        let (state, node) = demo_state();
        let cover = NodeRef::new(node.target(), node.frame(), node.document_epoch(), 999);
        let mut adapter = live_adapter(
            vec![live_point(); 3],
            vec![
                live_validation(None),
                live_validation(Some(cover)),
                live_validation(Some(node)),
            ],
        );
        let outcome = Executor::new()
            .execute(
                &mut adapter,
                &state,
                &catalog(),
                &descriptor(node),
                "transient-cover",
            )
            .expect("cover clears before dispatch");
        assert_eq!(outcome.dispatch, DispatchStatus::Acknowledged);
        assert_eq!(outcome.effect, EffectStatus::Inconclusive);
        assert_eq!(adapter.dispatches().len(), 1);
        assert_eq!(adapter.scrolls().len(), 2);
        assert_eq!(adapter.click_point_calls(), 3);
    }

    #[test]
    fn live_click_exhausts_cover_or_missing_geometry_without_captured_fallback() {
        let (state, node) = demo_state();
        let cover = NodeRef::new(node.target(), node.frame(), node.document_epoch(), 999);
        for missing in [false, true] {
            let sample = if missing {
                LiveClickPoint::NotReady {
                    reason: "zero visible area".to_owned(),
                }
            } else {
                live_point()
            };
            let mut adapter = live_adapter(vec![sample; 4], vec![live_validation(Some(cover)); 4]);
            let error = Executor::new()
                .execute(
                    &mut adapter,
                    &state,
                    &catalog(),
                    &descriptor(node),
                    "permanent-block",
                )
                .expect_err("no dispatch");
            if missing {
                assert!(
                    matches!(error, ActionError::NeedsObservation { ref reason, .. } if reason.contains("zero visible area") && reason.contains("3 pre-dispatch"))
                );
            } else {
                assert!(
                    matches!(error, ActionError::Obstructed { hit, attempts: 3, .. } if hit == cover)
                );
            }
            assert_eq!(adapter.dispatches(), []);
            assert_eq!(adapter.scrolls().len(), 3);
            assert_eq!(adapter.click_point_calls(), 4);
        }
    }

    #[test]
    fn live_click_waits_for_missing_geometry_then_uses_the_live_point() {
        let (state, node) = demo_state();
        let recovered = LiveClickPoint::Ready { x: 80.0, y: 45.0 };
        let mut adapter = live_adapter(
            vec![
                LiveClickPoint::NotReady {
                    reason: "no live area".to_owned(),
                },
                LiveClickPoint::NotReady {
                    reason: "no live area".to_owned(),
                },
                recovered.clone(),
                recovered,
            ],
            vec![live_validation(Some(node)); 4],
        );
        Executor::new()
            .execute(
                &mut adapter,
                &state,
                &catalog(),
                &descriptor(node),
                "recovered-geometry",
            )
            .expect("geometry recovers and stabilizes");
        assert_eq!(adapter.dispatches().len(), 1);
        assert!(matches!(
            adapter.dispatches()[0].input,
            Input::Click {
                x: 80.0,
                y: 45.0,
                ..
            }
        ));
        assert_eq!(adapter.click_point_calls(), 4);
    }

    #[test]
    fn live_click_does_not_dispatch_a_point_that_keeps_moving() {
        let (state, node) = demo_state();
        let points = (0..4)
            .map(|offset| LiveClickPoint::Ready {
                x: 60.0 + f64::from(offset) * 10.0,
                y: 40.0,
            })
            .collect();
        let mut adapter = live_adapter(points, vec![live_validation(Some(node)); 4]);
        let error = Executor::new()
            .execute(
                &mut adapter,
                &state,
                &catalog(),
                &descriptor(node),
                "moving-target",
            )
            .expect_err("unstable target");
        assert!(
            matches!(error, ActionError::NotActionable { ref reason, .. } if reason.contains("stabilized"))
        );
        assert_eq!(adapter.dispatches(), []);
        assert_eq!(adapter.click_point_calls(), 4);
    }

    #[test]
    fn live_click_aborts_changed_material_route_or_disabled_state_without_retry() {
        let (state, node) = demo_state();
        let mut renamed = live_validation(Some(node));
        renamed.material.name = Some("Different operation".to_owned());
        let mut disabled = live_validation(Some(node));
        disabled.material.disabled = Some(true);
        let mut wrong_route = live_validation(Some(node));
        wrong_route.route_matches = false;
        for (index, changed) in [renamed, disabled, wrong_route].into_iter().enumerate() {
            for before_scroll in [true, false] {
                let validations = if before_scroll {
                    vec![changed.clone()]
                } else {
                    vec![live_validation(None), changed.clone()]
                };
                let mut adapter = live_adapter(vec![live_point(); 4], validations);
                let error = Executor::new()
                    .execute(
                        &mut adapter,
                        &state,
                        &catalog(),
                        &descriptor(node),
                        "changed-target",
                    )
                    .expect_err("material or route changed");
                assert!(
                    match index {
                        0 => matches!(error, ActionError::BindingChanged { .. }),
                        1 => matches!(error, ActionError::NotActionable { .. }),
                        _ => matches!(error, ActionError::StaleTarget { .. }),
                    },
                    "{error}"
                );
                assert_eq!(adapter.dispatches(), []);
                assert_eq!(adapter.scrolls().len(), usize::from(!before_scroll));
            }
        }
    }

    #[test]
    fn live_click_never_reprepares_after_a_possible_send() {
        let (state, node) = demo_state();
        let mut adapter = live_adapter(vec![live_point(); 3], vec![live_validation(Some(node)); 3])
            .with_dispatch_error(AdapterError::Timeout {
                operation: "mouse release".to_owned(),
            });
        let mut executor = Executor::new();
        let first = executor
            .execute(
                &mut adapter,
                &state,
                &catalog(),
                &descriptor(node),
                "lost-live-click",
            )
            .expect("unknown outcome");
        let mut guarded = descriptor(node);
        guarded.option_scope = Some(OptionScope {
            state_id: state.id(),
            field: node,
            name: None,
            list: node,
            id: "unsupported".into(),
        });
        let retried = executor
            .execute(
                &mut adapter,
                &state,
                &catalog(),
                &guarded,
                "lost-live-click",
            )
            .expect("journaled outcome");
        assert_eq!(first, retried);
        assert_eq!(first.dispatch, DispatchStatus::Unknown);
        // Dropping or changing a child address must neither send again nor
        // attribute the old receipt to a different physical node.
        let other = NodeRef::new(node.target(), node.frame(), node.document_epoch(), 999);
        assert!(matches!(
            executor.execute(
                &mut adapter,
                &state,
                &catalog(),
                &descriptor(other),
                "lost-live-click"
            ),
            Err(ActionError::RequestIdReused { .. })
        ));
        assert_eq!(adapter.click_point_calls(), 3);
        assert_eq!(adapter.scrolls().len(), 2);
        assert_eq!(adapter.dispatches(), []);
        // A fresh request cannot silently drop the unsupported assertion.
        let mut unsupported =
            live_adapter(vec![live_point(); 3], vec![live_validation(Some(node)); 3]);
        let denied = executor.execute(
            &mut unsupported,
            &state,
            &catalog(),
            &guarded,
            "fresh-guarded",
        );
        assert!(matches!(
            denied,
            Err(ActionError::PreconditionChanged { .. })
        ));
        assert_eq!(unsupported.scrolls(), []);
        assert_eq!(unsupported.dispatches(), []);
    }

    #[test]
    fn prepare_action_rejects_an_unknown_id() {
        let (state, _) = demo_state();
        let projection = SemanticProjector::flat(&state);
        let error =
            prepare_action(&projection, 9_999, ActionInput::default()).expect_err("unknown action");
        assert!(matches!(
            error,
            ActionError::UnknownProjectedAction { action_id: 9_999 }
        ));
    }

    #[test]
    fn prepare_action_requires_a_fill_value() {
        let (state, _) = demo_state();
        let projection = SemanticProjector::flat(&state);
        let fill = projection
            .actions
            .iter()
            .find(|action| action.kind == ProjectionActionKind::Fill)
            .expect("fill action");
        let error = prepare_action(&projection, fill.id.get(), ActionInput::default())
            .expect_err("missing value");
        assert!(
            matches!(
                error,
                ActionError::MissingInput {
                    argument: "value",
                    ..
                }
            ),
            "{error:?}"
        );

        let press = prepare_action(
            &projection,
            fill.id.get(),
            ActionInput {
                key: Some("Enter".to_owned()),
                ..ActionInput::default()
            },
        )
        .expect("press from fill");
        assert!(matches!(press.descriptor().kind, ActionKind::Press { .. }));

        let error = prepare_action(
            &projection,
            fill.id.get(),
            ActionInput {
                value: Some("Tokyo".to_owned()),
                key: Some("Enter".to_owned()),
                ..ActionInput::default()
            },
        )
        .expect_err("ambiguous fill and key are rejected");
        assert!(matches!(error, ActionError::InvalidInput { .. }));
    }

    #[test]
    fn explicit_keyboard_operations_preserve_target_and_reject_ambiguous_input() {
        let (state, _) = demo_state();
        let projection = SemanticProjector::flat(&state);
        let fill = projection
            .actions
            .iter()
            .find(|action| action.kind == ProjectionActionKind::Fill)
            .expect("Fill");
        let click = projection
            .actions
            .iter()
            .find(|action| action.kind == ProjectionActionKind::Click)
            .expect("Click");
        let typed = prepare_action(
            &projection,
            fill.id.get(),
            ActionInput {
                operation: ActionOperation::Type,
                value: Some("λ".to_owned()),
                ..ActionInput::default()
            },
        )
        .expect("type");
        assert_eq!(typed.descriptor().node_ref, fill.node_ref);
        assert!(matches!(typed.descriptor().kind, ActionKind::Type { ref text } if text == "λ"));
        let pressed = prepare_action(
            &projection,
            click.id.get(),
            ActionInput {
                operation: ActionOperation::Press,
                key: Some("Space".to_owned()),
                ..ActionInput::default()
            },
        )
        .expect("press on a Click target");
        assert_eq!(pressed.descriptor().node_ref, click.node_ref);
        assert!(
            matches!(pressed.descriptor().kind, ActionKind::Press { ref key, ref code, modifiers: 0 } if key == " " && code == "Space")
        );
        for (id, input) in [
            (
                click.id.get(),
                ActionInput {
                    operation: ActionOperation::Type,
                    value: Some("x".to_owned()),
                    ..ActionInput::default()
                },
            ),
            (
                fill.id.get(),
                ActionInput {
                    operation: ActionOperation::Press,
                    key: Some("Ctrl+Enter".to_owned()),
                    ..ActionInput::default()
                },
            ),
            (
                fill.id.get(),
                ActionInput {
                    operation: ActionOperation::Press,
                    key: Some("a".to_owned()),
                    ..ActionInput::default()
                },
            ),
            (
                fill.id.get(),
                ActionInput {
                    operation: ActionOperation::Press,
                    value: Some("Enter".to_owned()),
                    ..ActionInput::default()
                },
            ),
            (
                fill.id.get(),
                ActionInput {
                    operation: ActionOperation::Type,
                    key: Some("Enter".to_owned()),
                    ..ActionInput::default()
                },
            ),
            (
                fill.id.get(),
                ActionInput {
                    code: Some("Enter".to_owned()),
                    ..ActionInput::default()
                },
            ),
            (
                click.id.get(),
                ActionInput {
                    key: Some("Enter".to_owned()),
                    ..ActionInput::default()
                },
            ),
        ] {
            assert!(matches!(
                prepare_action(&projection, id, input),
                Err(ActionError::InvalidInput { .. })
            ));
        }
    }

    #[test]
    fn keyboard_response_loss_is_journaled_without_redispatch() {
        let (state, node) = demo_state();
        let projection = SemanticProjector::flat(&state);
        let click = projection
            .actions
            .iter()
            .find(|action| action.kind == ProjectionActionKind::Click)
            .expect("Click");
        for (operation, key, value) in [
            (ActionOperation::Press, Some("Enter".to_owned()), None),
            (ActionOperation::Type, None, Some("x".to_owned())),
        ] {
            let target = if operation == ActionOperation::Type {
                projection
                    .actions
                    .iter()
                    .find(|action| action.kind == ProjectionActionKind::Fill)
                    .expect("Fill")
            } else {
                click
            };
            let prepared = prepare_action(
                &projection,
                target.id.get(),
                ActionInput {
                    operation,
                    value,
                    key,
                    ..ActionInput::default()
                },
            )
            .expect("prepare keyboard input");
            let mut adapter = adapter(node).with_dispatch_error(AdapterError::Timeout {
                operation: "keyboard input".to_owned(),
            });
            let mut executor = Executor::new();
            let first = executor
                .execute_prepared(&mut adapter, &state, &prepared, "lost-keyboard")
                .expect("unknown");
            assert_eq!(first.dispatch, DispatchStatus::Unknown);
            assert_eq!(first.effect, EffectStatus::Inconclusive);
            // Mock's error is consumed on first dispatch. An accidental retry
            // would now succeed and appear in dispatches().
            let retry = executor
                .execute_prepared(&mut adapter, &state, &prepared, "lost-keyboard")
                .expect("journal");
            assert_eq!(retry, first);
            assert_eq!(adapter.dispatches(), []);
        }
    }

    #[test]
    fn prepared_action_rejects_a_different_capture() {
        let (state, node) = demo_state();
        let projection = SemanticProjector::flat(&state);
        let action = projection
            .actions
            .iter()
            .find(|action| action.kind == ProjectionActionKind::Click)
            .expect("click action");
        let mut prepared =
            prepare_action(&projection, action.id.get(), ActionInput::default()).expect("prepare");
        prepared.state_id = state_core::ids::StateId::new(9_999);
        let mut adapter = adapter(node);
        let error = Executor::new()
            .execute_prepared(&mut adapter, &state, &prepared, "run-other-state")
            .expect_err("different state");
        assert!(matches!(error, ActionError::WrongState { .. }), "{error:?}");
        assert_eq!(adapter.dispatches().len(), 0);
    }

    #[test]
    fn prepared_action_executes_and_deduplicates_a_retry() {
        let (state, node) = demo_state();
        let projection = SemanticProjector::flat(&state);
        let action = projection
            .actions
            .iter()
            .find(|action| action.kind == ProjectionActionKind::Click)
            .expect("click action");
        let prepared =
            prepare_action(&projection, action.id.get(), ActionInput::default()).expect("prepare");
        let mut adapter = adapter(node);
        let mut executor = Executor::new();
        let first = executor
            .execute_prepared(&mut adapter, &state, &prepared, "run-prepared")
            .expect("first");
        let second = executor
            .execute_prepared(&mut adapter, &state, &prepared, "run-prepared")
            .expect("retry");
        assert_eq!(first, second);
        assert_eq!(adapter.dispatches().len(), 1);
    }

    #[test]
    fn prepared_action_still_rejects_a_lookalike_name() {
        let (state, node) = demo_state();
        let projection = SemanticProjector::flat(&state);
        let action = projection
            .actions
            .iter()
            .find(|action| action.kind == ProjectionActionKind::Click)
            .expect("click action");
        let mut prepared =
            prepare_action(&projection, action.id.get(), ActionInput::default()).expect("prepare");
        prepared.descriptor.material.name = Some("Delete".to_owned());
        let mut adapter = adapter(node);
        let error = Executor::new()
            .execute_prepared(&mut adapter, &state, &prepared, "run-lookalike")
            .expect_err("binding changed");
        assert!(matches!(error, ActionError::BindingChanged { .. }));
    }

    #[test]
    fn a_request_id_from_another_action_is_rejected() {
        let (state, node) = demo_state();
        let projection = SemanticProjector::flat(&state);
        let click = projection
            .actions
            .iter()
            .find(|action| action.kind == ProjectionActionKind::Click)
            .expect("click action");
        let fill = projection
            .actions
            .iter()
            .find(|action| action.kind == ProjectionActionKind::Fill)
            .expect("fill action");
        let click = prepare_action(&projection, click.id.get(), ActionInput::default())
            .expect("click prepared");
        let fill = prepare_action(
            &projection,
            fill.id.get(),
            ActionInput {
                value: Some("Tokyo".to_owned()),
                ..ActionInput::default()
            },
        )
        .expect("fill prepared");
        let mut adapter = adapter(node);
        let mut executor = Executor::new();
        executor
            .execute_prepared(&mut adapter, &state, &click, "run-reused")
            .expect("click");
        let error = executor
            .execute_prepared(&mut adapter, &state, &fill, "run-reused")
            .expect_err("request id reused");
        assert!(matches!(error, ActionError::RequestIdReused { .. }));
        assert_eq!(adapter.dispatches().len(), 1);
    }

    #[test]
    fn validates_and_dispatches_a_click_without_claiming_effect() {
        let (state, node) = demo_state();
        let mut adapter = adapter(node);
        let mut executor = Executor::new();
        let catalog = catalog();
        let outcome = executor
            .execute(
                &mut adapter,
                &state,
                &catalog,
                &descriptor(node),
                "run1-step1",
            )
            .expect("execution");
        assert_eq!(outcome.dispatch, DispatchStatus::Acknowledged);
        assert_eq!(outcome.effect, EffectStatus::Inconclusive);
        assert_eq!(adapter.dispatches().len(), 1);
        assert!(matches!(
            adapter.dispatches()[0].input,
            Input::Click {
                x: 60.0,
                y: 40.0,
                ..
            }
        ));
    }

    #[test]
    fn rejects_a_changed_accessible_name() {
        let (state, node) = demo_state();
        let mut adapter = adapter(node);
        let mut executor = Executor::new();
        let catalog = catalog();

        let mut descriptor = descriptor(node);
        descriptor.material.name = Some("Delete".to_owned());
        let error = executor
            .execute(&mut adapter, &state, &catalog, &descriptor, "run1-step2")
            .expect_err("binding changed");
        assert!(matches!(error, ActionError::BindingChanged { .. }));
    }

    #[test]
    fn rejects_a_failed_precondition() {
        let (state, node) = demo_state();
        let mut adapter = adapter(node);
        let mut executor = Executor::new();
        let catalog = catalog();
        let mut descriptor = descriptor(node);
        descriptor.preconditions = vec![Precondition::AttributeEquals {
            name: "class".to_owned(),
            value: "secondary".to_owned(),
        }];
        let error = executor
            .execute(&mut adapter, &state, &catalog, &descriptor, "run1-step3")
            .expect_err("precondition changed");
        assert!(matches!(error, ActionError::PreconditionChanged { .. }));
    }

    #[test]
    fn rejects_a_covered_pointer_target() {
        let (state, node) = demo_state();
        let mut adapter = MockAdapter::new();
        adapter.push_validation(TargetValidation {
            material: ValidatedMaterial::default(),
            exists: true,
            route_matches: true,
            attached: true,
            hit: Some(NodeRef::new(
                TargetId::new(1),
                FrameId::new(2),
                DocumentEpoch::new(3),
                99,
            )),
            checked_at: Timestamp::from_millis(3),
        });
        let mut executor = Executor::new();
        let catalog = catalog();
        let error = executor
            .execute(
                &mut adapter,
                &state,
                &catalog,
                &descriptor(node),
                "run1-step4",
            )
            .expect_err("covered target");
        assert!(matches!(error, ActionError::Obstructed { attempts: 1, .. }));
    }

    #[test]
    fn lost_response_is_unknown_and_not_retried() {
        let (state, node) = demo_state();
        let mut adapter = adapter(node).with_dispatch_error(AdapterError::Timeout {
            operation: "Input.dispatchMouseEvent".to_owned(),
        });
        let mut executor = Executor::new();
        let catalog = catalog();
        let outcome = executor
            .execute(
                &mut adapter,
                &state,
                &catalog,
                &descriptor(node),
                "run1-step5",
            )
            .expect("unknown outcome");
        assert_eq!(outcome.dispatch, DispatchStatus::Unknown);
        assert_eq!(outcome.effect, EffectStatus::Inconclusive);
        assert_eq!(adapter.dispatches().len(), 0);
    }

    #[test]
    fn repeated_request_id_is_idempotent() {
        let (state, node) = demo_state();
        let mut adapter = adapter(node);
        let mut executor = Executor::new();
        let catalog = catalog();
        let first = executor
            .execute(
                &mut adapter,
                &state,
                &catalog,
                &descriptor(node),
                "run1-step6",
            )
            .expect("first");
        let second = executor
            .execute(
                &mut adapter,
                &state,
                &catalog,
                &descriptor(node),
                "run1-step6",
            )
            .expect("second");
        assert_eq!(first, second);
        assert_eq!(adapter.dispatches().len(), 1);
    }

    #[test]
    fn select_dispatches_an_input_instead_of_being_rejected() {
        let (state, node) = demo_state();
        let mut adapter = adapter(node);
        let mut executor = Executor::new();
        let catalog = catalog();
        let mut descriptor = descriptor(node);
        descriptor.kind = ActionKind::Select {
            value: "x".to_owned(),
            requested: "x".into(),
        };
        let acknowledgment = executor
            .execute(&mut adapter, &state, &catalog, &descriptor, "run1-step7")
            .expect("select is an executable action");
        assert_eq!(acknowledgment.dispatch, DispatchStatus::Acknowledged);
        assert_eq!(adapter.dispatches().len(), 1);
    }

    #[test]
    fn stale_action_revision_is_rejected_before_dispatch() {
        let (state, node) = demo_state();
        let mut adapter = adapter(node);
        let mut executor = Executor::new();
        let mut descriptor = descriptor(node);
        descriptor.action_revision = ActionRevision::new(99);
        let error = executor
            .execute(&mut adapter, &state, &catalog(), &descriptor, "run1-rev")
            .expect_err("stale action revision");
        assert!(matches!(error, ActionError::ActionRevisionChanged { .. }));
        assert_eq!(adapter.dispatches().len(), 0);
    }

    #[test]
    fn effect_error_does_not_lose_a_successful_dispatch() {
        let (state, node) = demo_state();
        let mut adapter = adapter(node);
        let mut executor = Executor::new();
        let mut descriptor = descriptor(node);
        descriptor.postcondition = Some(Postcondition {
            expression: "document.body.dataset.done === '1'".to_owned(),
            expected: None,
        });

        let first = executor
            .execute(&mut adapter, &state, &catalog(), &descriptor, "run1-effect")
            .expect("dispatch still reported");
        assert_eq!(first.dispatch, DispatchStatus::Acknowledged);
        assert_eq!(first.effect, EffectStatus::Inconclusive);
        assert!(
            first
                .detail
                .as_deref()
                .unwrap_or_default()
                .contains("effect")
        );

        let second = executor
            .execute(&mut adapter, &state, &catalog(), &descriptor, "run1-effect")
            .expect("journaled");
        assert_eq!(first, second);
        assert_eq!(adapter.dispatches().len(), 1);
    }

    #[test]
    fn request_id_cannot_be_reused_for_another_action() {
        let (state, node) = demo_state();
        let mut adapter = adapter(node);
        let mut executor = Executor::new();
        executor
            .execute(
                &mut adapter,
                &state,
                &catalog(),
                &descriptor(node),
                "run1-reused",
            )
            .expect("first action");

        let mut other = descriptor(node);
        other.action_ref = ActionRef::new(8);
        let mut catalog = catalog();
        catalog.insert(CurrentAction {
            action_ref: ActionRef::new(8),
            action_revision: ActionRevision::new(2),
            binding_revision: BindingRevision::new(1),
            entity_ref: None,
        });
        other.action_revision = ActionRevision::new(2);
        let error = executor
            .execute(&mut adapter, &state, &catalog, &other, "run1-reused")
            .expect_err("request id reused");
        assert!(matches!(error, ActionError::RequestIdReused { .. }));
        assert_eq!(adapter.dispatches().len(), 1);
    }

    #[test]
    fn stale_field_value_is_rejected_for_fill() {
        let (state, node) = demo_state();
        let mut adapter = adapter(node);
        let mut executor = Executor::new();
        let mut descriptor = descriptor(node);
        descriptor.kind = ActionKind::Fill {
            text: "new value".to_owned(),
        };
        descriptor.material.field = Some("status".to_owned());
        descriptor.material.value = Some("pending".to_owned());
        let error = executor
            .execute(&mut adapter, &state, &catalog(), &descriptor, "run1-field")
            .expect_err("stale field value");
        assert!(matches!(error, ActionError::BindingChanged { .. }));
        assert_eq!(adapter.dispatches().len(), 0);
    }

    #[test]
    fn missing_capability_is_surfaced() {
        let mut capabilities = adapter_api::Capabilities::new();
        capabilities.insert(
            Capability::NodeValidation,
            Support::Unsupported("no DOM access".to_owned()),
        );
        let (state, node) = demo_state();
        let mut adapter = MockAdapter::new().with_capabilities(capabilities);
        let mut executor = Executor::new();
        let catalog = catalog();
        let error = executor
            .execute(
                &mut adapter,
                &state,
                &catalog,
                &descriptor(node),
                "run1-step8",
            )
            .expect_err("unsupported");
        assert!(matches!(
            error,
            ActionError::Adapter(AdapterError::UnsupportedCapability { .. })
        ));
    }
}
