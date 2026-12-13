//! Evaluate one prepared input against the existing post-action observation.

use serde::Serialize;
use state_core::coverage::Coverage;
use state_core::projection::{ActionId, Provenance, control_delta, live_control_value};
use state_engine::action::{ActionKind, DispatchStatus, EffectStatus, ExecutionOutcome};

use super::{ActionCapture, BatchItemResult, dispatch_name, effect_name};

const VALUE_LIMIT: usize = 128;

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
    control: Option<String>,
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
    action_id: u32,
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
            ActionKind::Fill { text } | ActionKind::Select { value: text } => Some(text.clone()),
            _ => None,
        };
        Self {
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
            control: None,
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
        let id = ActionId::new(attempt.action_id);
        let original = old.projection.action(id).ok_or("target_unavailable")?;
        let target = new
            .projection
            .actions
            .iter()
            .find(|a| a.node_ref == original.node_ref && a.kind == original.kind)
            .and_then(|a| new.state.node(a.node_ref))
            .ok_or("target_unavailable")?;
        if comparable {
            self.control = control_delta(&old.projection, &new.projection, id);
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
        self.source = Some(source);
        Ok(value)
    }
}
