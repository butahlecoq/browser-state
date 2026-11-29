//! Action execution with material-context validation.
//!
//! A descriptor carries the context the agent saw. The executor re-checks that
//! context and the current target before sending input, then reports dispatch
//! and effect as independent axes.

use std::collections::BTreeMap;

use adapter_api::{
    AdapterError, BrowserAdapter, DispatchRequest, Input, MouseButton, WaitPredicate,
};
use state_core::ids::{ActionRef, ActionRevision, BindingRevision, EntityRef, NodeRef, StateId};
use state_core::state::{CanonicalState, DomNode};
use thiserror::Error;

/// What the action does.
#[derive(Clone, PartialEq, Debug)]
pub enum ActionKind {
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
    /// The adapter failed before a reliable send.
    #[error(transparent)]
    Adapter(#[from] AdapterError),
}

/// Executes validated actions and deduplicates known request ids.
#[derive(Clone, Debug, Default)]
pub struct Executor {
    journal: BTreeMap<String, ExecutionOutcome>,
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
    pub fn execute(
        &mut self,
        adapter: &mut dyn BrowserAdapter,
        state: &CanonicalState,
        descriptor: &ActionDescriptor,
        request_id: &str,
    ) -> Result<ExecutionOutcome, ActionError> {
        if let Some(previous) = self.journal.get(request_id) {
            return Ok(previous.clone());
        }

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

        let hit_point = click_point(descriptor, node)?;
        let validation = adapter.validate(descriptor.node_ref, hit_point)?;
        if !validation.exists || !validation.route_matches || !validation.attached {
            return Err(ActionError::StaleTarget {
                node: descriptor.node_ref,
                reason: "adapter validation failed for the route or node".to_owned(),
            });
        }
        if validation.hit.is_some()
            && hit_point.is_some()
            && validation.hit != Some(descriptor.node_ref)
        {
            return Err(ActionError::NotActionable {
                node: descriptor.node_ref,
                reason: format!(
                    "point is covered by a different node ({} backend id)",
                    validation
                        .hit
                        .map(NodeRef::backend_node_id)
                        .unwrap_or_default()
                ),
            });
        }

        let input = input_for(descriptor, node, hit_point)?;
        let receipt = match adapter.dispatch(&DispatchRequest {
            node_ref: descriptor.node_ref,
            input,
            request_id: request_id.to_owned(),
        }) {
            Ok(receipt) => receipt,
            Err(error @ (AdapterError::Timeout { .. } | AdapterError::Disconnected)) => {
                let outcome = ExecutionOutcome {
                    action_ref: descriptor.action_ref,
                    request_id: request_id.to_owned(),
                    dispatch: DispatchStatus::Unknown,
                    effect: EffectStatus::Inconclusive,
                    observed_state: state.id(),
                    detail: Some(error.to_string()),
                };
                self.journal.insert(request_id.to_owned(), outcome.clone());
                return Ok(outcome);
            }
            Err(error) => return Err(ActionError::Adapter(error)),
        };

        let dispatch = if receipt.acknowledged {
            DispatchStatus::Acknowledged
        } else {
            DispatchStatus::Sent
        };
        let effect = evaluate_effect(adapter, descriptor, node)?;

        let outcome = ExecutionOutcome {
            action_ref: descriptor.action_ref,
            request_id: request_id.to_owned(),
            dispatch,
            effect,
            observed_state: state.id(),
            detail: None,
        };
        self.journal.insert(request_id.to_owned(), outcome.clone());
        Ok(outcome)
    }

    /// A previous outcome by request id.
    #[must_use]
    pub fn outcome(&self, request_id: &str) -> Option<&ExecutionOutcome> {
        self.journal.get(request_id)
    }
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
    Ok(())
}

fn current_material(state: &CanonicalState, node: &DomNode) -> MaterialContext {
    let ax = node
        .ax_node_id
        .as_deref()
        .and_then(|id| state.ax().by_id(id));

    let role = ax
        .and_then(|ax| ax.role.clone())
        .or_else(|| Some(node.node_name.to_ascii_lowercase()));
    let name = ax
        .and_then(|ax| ax.name.clone())
        .or_else(|| node.attributes.get("aria-label").cloned())
        .or_else(|| node.attributes.get("name").cloned())
        .or_else(|| node.node_value.clone());

    MaterialContext {
        role,
        name,
        entity: None,
        field: None,
        value: None,
    }
}

fn click_point(
    descriptor: &ActionDescriptor,
    node: &DomNode,
) -> Result<Option<(f64, f64)>, ActionError> {
    if !matches!(descriptor.kind, ActionKind::Click { .. }) {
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

fn input_for(
    descriptor: &ActionDescriptor,
    node: &DomNode,
    point: Option<(f64, f64)>,
) -> Result<Input, ActionError> {
    match &descriptor.kind {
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
        ActionKind::Fill { text } => Ok(Input::Text(text.clone())),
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
        ActionKind::Select { .. } => Err(ActionError::UnsupportedAction {
            kind: "select".to_owned(),
            reason: format!("select is not implemented for node {}", node.node_name),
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

    use super::*;

    fn demo_state() -> (CanonicalState, NodeRef) {
        let mut button = DomNodeCapture {
            backend_node_id: 3,
            parent: Some(0),
            node_type: NodeType::Element,
            node_name: "BUTTON".to_owned(),
            node_value: None,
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
        };
        button
            .attributes
            .insert("aria-label".to_owned(), "Save".to_owned());
        let capture = PageCapture {
            captured_from: Timestamp::from_millis(1),
            captured_to: Timestamp::from_millis(2),
            consistency: Consistency::BestEffort,
            documents: vec![DocumentCapture {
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
                        attributes: BTreeMap::new(),
                        ax_node_id: None,
                        layout: None,
                        computed_style: BTreeMap::new(),
                    },
                    button,
                ],
            }],
            ax_nodes: vec![AxNodeCapture {
                ax_id: "ax-1".to_owned(),
                parent_id: None,
                ignored: false,
                role: Some("button".to_owned()),
                name: Some("Save".to_owned()),
                description: None,
                backend_node_id: Some(3),
                properties: BTreeMap::new(),
            }],
            scopes: [(ScopeId::from("page"), Coverage::CompleteInScope)]
                .into_iter()
                .collect(),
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

    fn descriptor(node: NodeRef) -> ActionDescriptor {
        ActionDescriptor {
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
            exists: true,
            route_matches: true,
            attached: true,
            hit: Some(node),
            checked_at: Timestamp::from_millis(3),
        });
        adapter
    }

    #[test]
    fn validates_and_dispatches_a_click_without_claiming_effect() {
        let (state, node) = demo_state();
        let mut adapter = adapter(node);
        let mut executor = Executor::new();
        let outcome = executor
            .execute(&mut adapter, &state, &descriptor(node), "run1-step1")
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

        let mut descriptor = descriptor(node);
        descriptor.material.name = Some("Delete".to_owned());
        let error = executor
            .execute(&mut adapter, &state, &descriptor, "run1-step2")
            .expect_err("binding changed");
        assert!(matches!(error, ActionError::BindingChanged { .. }));
    }

    #[test]
    fn rejects_a_failed_precondition() {
        let (state, node) = demo_state();
        let mut adapter = adapter(node);
        let mut executor = Executor::new();
        let mut descriptor = descriptor(node);
        descriptor.preconditions = vec![Precondition::AttributeEquals {
            name: "class".to_owned(),
            value: "secondary".to_owned(),
        }];
        let error = executor
            .execute(&mut adapter, &state, &descriptor, "run1-step3")
            .expect_err("precondition changed");
        assert!(matches!(error, ActionError::PreconditionChanged { .. }));
    }

    #[test]
    fn rejects_a_covered_pointer_target() {
        let (state, node) = demo_state();
        let mut adapter = MockAdapter::new();
        adapter.push_validation(TargetValidation {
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
        let error = executor
            .execute(&mut adapter, &state, &descriptor(node), "run1-step4")
            .expect_err("covered target");
        assert!(matches!(error, ActionError::NotActionable { .. }));
    }

    #[test]
    fn lost_response_is_unknown_and_not_retried() {
        let (state, node) = demo_state();
        let mut adapter = adapter(node).with_dispatch_error(AdapterError::Timeout {
            operation: "Input.dispatchMouseEvent".to_owned(),
        });
        let mut executor = Executor::new();
        let outcome = executor
            .execute(&mut adapter, &state, &descriptor(node), "run1-step5")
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
        let first = executor
            .execute(&mut adapter, &state, &descriptor(node), "run1-step6")
            .expect("first");
        let second = executor
            .execute(&mut adapter, &state, &descriptor(node), "run1-step6")
            .expect("second");
        assert_eq!(first, second);
        assert_eq!(adapter.dispatches().len(), 1);
    }

    #[test]
    fn unsupported_select_is_explicit() {
        let (state, node) = demo_state();
        let mut adapter = adapter(node);
        let mut executor = Executor::new();
        let mut descriptor = descriptor(node);
        descriptor.kind = ActionKind::Select {
            value: "x".to_owned(),
        };
        let error = executor
            .execute(&mut adapter, &state, &descriptor, "run1-step7")
            .expect_err("unsupported");
        assert!(matches!(error, ActionError::UnsupportedAction { .. }));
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
        let error = executor
            .execute(&mut adapter, &state, &descriptor(node), "run1-step8")
            .expect_err("unsupported");
        assert!(matches!(
            error,
            ActionError::Adapter(AdapterError::UnsupportedCapability { .. })
        ));
    }
}
