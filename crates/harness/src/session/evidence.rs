//! Evaluate one prepared input against the existing post-action observation.

use serde::Serialize;
use state_core::coverage::Coverage;
use state_core::projection::{
    ActionId, FactValue, ProjectedAction, Provenance, control_delta, live_control_value,
};
use state_engine::action::{ActionKind, DispatchStatus, EffectStatus, ExecutionOutcome};

use super::{ActionCapture, BatchItemResult, dispatch_name, effect_name};

pub(super) const VALUE_LIMIT: usize = 128;

/// Final action context. The value predicate uses the full property, not
/// the display label, which may be ambiguous or clipped.
#[derive(Clone, PartialEq, Eq, Debug, Serialize)]
pub(super) struct Selection {
    next_action_id: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    heading: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    label: Option<String>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    label_truncated: bool,
}

impl Selection {
    pub(super) fn observed(action: &ProjectedAction, label: Option<&str>) -> Self {
        Self {
            next_action_id: action.id.get(),
            name: (!action.name.is_empty() && action.name.chars().count() <= VALUE_LIMIT)
                .then(|| action.name.clone()),
            heading: action.heading.clone(),
            label: label.map(|s| s.chars().take(VALUE_LIMIT).collect()),
            label_truncated: label.is_some_and(|s| s.chars().nth(VALUE_LIMIT).is_some()),
        }
    }
}

/// Bounded facts about the original target and the enclosing page.
#[derive(Clone, PartialEq, Eq, Debug, Serialize)]
pub struct ActionEvidence {
    from_observation_id: u64,
    to_observation_id: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    coverage: Option<Coverage>,
    #[serde(skip_serializing_if = "Option::is_none")]
    predicate: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    source: Option<Provenance>,
    #[serde(skip_serializing_if = "Option::is_none")]
    selection: Option<Selection>,
    #[serde(skip_serializing_if = "Option::is_none")]
    control: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    checked_transition: Option<[bool; 2]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    url_changed: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    title_changed: Option<bool>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    value_truncated: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    gap: Option<&'static str>,
}

pub(super) struct Attempt {
    pub(super) click: bool,
    pub(super) child: bool,
    pub(super) action_id: u32,
    observation_id: u64,
    expected: Option<String>,
    pub(super) dispatch: DispatchStatus,
    effect: EffectStatus,
    detail: Option<String>,
}

impl Attempt {
    pub(super) fn new(
        action_id: u32,
        observation_id: u64,
        kind: &ActionKind,
        outcome: ExecutionOutcome,
    ) -> Self {
        let expected = match kind {
            ActionKind::Fill { text } | ActionKind::Select { value: text, .. } => {
                Some(text.clone())
            }
            _ => None,
        };
        Self {
            click: matches!(kind, ActionKind::Click { .. }),
            child: false,
            action_id,
            observation_id,
            expected,
            dispatch: outcome.dispatch,
            effect: outcome.effect,
            detail: outcome.detail,
        }
    }

    pub(super) fn finish(self, capture: &ActionCapture<'_>) -> BatchItemResult {
        let mut evidence = ActionEvidence {
            from_observation_id: self.observation_id,
            to_observation_id: capture.after().map(|record| record.handle.observation_id),
            coverage: capture.after().map(|record| record.context.coverage),
            predicate: self.expected.as_ref().map(|_| "value_equals"),
            source: None,
            selection: None,
            control: None,
            checked_transition: None,
            url_changed: None,
            title_changed: None,
            value_truncated: false,
            gap: None,
        };
        let mut effect = self.effect;
        let mut observed_value = None;
        match evidence.compare(&self, capture) {
            Ok(value) => {
                if let Some(expected) = &self.expected {
                    effect = if value == expected {
                        EffectStatus::Satisfied
                    } else {
                        EffectStatus::Unsatisfied
                    };
                } else {
                    evidence.gap = Some("no_postcondition");
                }
                let mut chars = value.chars();
                observed_value = Some(chars.by_ref().take(VALUE_LIMIT).collect());
                evidence.value_truncated = chars.next().is_some();
            }
            Err(reason) => evidence.gap = Some(reason),
        }
        BatchItemResult {
            action_id: self.action_id,
            attempted: true,
            dispatch: dispatch_name(self.dispatch),
            effect: effect_name(effect),
            verified: effect == EffectStatus::Satisfied,
            observed_value,
            evidence: Some(evidence),
            error: None,
            detail: self.detail,
        }
    }
}

impl ActionEvidence {
    fn compare<'a>(
        &mut self,
        attempt: &Attempt,
        capture: &ActionCapture<'a>,
    ) -> Result<&'a str, &'static str> {
        let (old, new) = capture
            .before()
            .zip(capture.after())
            .ok_or("capture_failed")?;
        if matches!(
            new.context.coverage,
            Coverage::Unobserved | Coverage::Unsupported
        ) {
            return Err("unobserved_scope");
        }
        if !new.context.freshness.is_observed() || !new.handle.dirty_scopes.is_empty() {
            return Err("not_fresh");
        }
        let comparable = old.context.freshness.is_observed() && old.handle.dirty_scopes.is_empty();
        if comparable
            && let Some((a, b)) = old
                .state
                .documents()
                .first()
                .zip(new.state.documents().first())
        {
            self.url_changed = Some(a.url() != b.url());
            self.title_changed = Some(a.title() != b.title());
        }
        if attempt.dispatch == DispatchStatus::Unknown {
            return Err("dispatch_unknown");
        }
        if attempt.child {
            return Err("child_effect_unverified");
        }
        let id = ActionId::new(attempt.action_id);
        let original = old.projection.action(id).ok_or("target_unavailable")?;
        let action = new
            .projection
            .actions
            .iter()
            .find(|a| a.node_ref == original.node_ref && a.kind == original.kind)
            .ok_or("target_unavailable")?;
        let target = new
            .state
            .node(action.node_ref)
            .ok_or("target_unavailable")?;
        if comparable {
            self.control = control_delta(&old.projection, &new.projection, id);
            // Same control across two observations. This does not attribute
            // the change to a particular member of the ordered batch.
            if let Some(a) = old.projection.entity(original.entity)
                && let Some(b) = new.projection.entity(action.entity)
                && a.node_ref == original.node_ref
                && b.node_ref == original.node_ref
                && let Some(FactValue::Bool(from)) = a.facts.get("checked").map(|f| &f.value)
                && let Some(FactValue::Bool(to)) = b.facts.get("checked").map(|f| &f.value)
                && from != to
            {
                self.checked_transition = Some([*from, *to]);
            }
        }
        let Some((value, source)) = live_control_value(target) else {
            return Err(if self.predicate.is_some() {
                "value_unavailable"
            } else {
                "no_postcondition"
            });
        };
        if comparable
            && self.control.is_none()
            && old
                .state
                .node(original.node_ref)
                .and_then(live_control_value)
                .is_some_and(|(previous, _)| previous != value)
        {
            self.control = Some("value changed".to_owned());
        }
        if target.node_name.eq_ignore_ascii_case("select") {
            self.selection = Some(Selection::observed(action, action.selected_label(target)));
        }
        self.source = Some(source);
        Ok(value)
    }
}
