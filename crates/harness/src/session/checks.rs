//! Bind a core assertion to the exact observations used by the session.
use super::{
    ActionCapture, BrowserSession, DispatchStatus, ObservationRecord, SessionError,
    changes::observed, epoch_key,
};
use serde::Serialize;
use state_core::coverage::Coverage;
use state_core::expectation::{Expectation, Verdict};
use state_core::logic::Tri;

/// Evidence for an independent assertion, never a dispatch receipt.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Check {
    #[serde(skip_serializing_if = "Option::is_none")]
    from_observation_id: Option<u64>,
    observation_id: Option<u64>,
    coverage: Option<Coverage>,
    #[serde(flatten)]
    outcome: Outcome,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(untagged)]
enum Outcome {
    Evaluated(Verdict),
    Missing { result: Tri, reason: &'static str },
}

impl Check {
    fn evaluate(
        expr: &Expectation,
        before: Option<&ObservationRecord>,
        after: Option<&ObservationRecord>,
        gap: Option<&'static str>,
    ) -> Self {
        let outcome = match (gap, after) {
            (Some(reason), _) => Outcome::Missing {
                result: Tri::Unknown,
                reason,
            },
            (None, None) => Outcome::Missing {
                result: Tri::Unknown,
                reason: "capture_failed",
            },
            (None, Some(record)) if !observed(record) => Outcome::Missing {
                result: Tri::Unknown,
                reason: "not_fresh_or_unobserved",
            },
            (None, Some(record)) => Outcome::Evaluated(expr.check(
                before.map(|r| &r.projection),
                &record.projection,
                record.context.coverage,
            )),
        };
        Self {
            from_observation_id: before.map(|r| r.handle.observation_id),
            observation_id: after.map(|r| r.handle.observation_id),
            coverage: after.map(|r| r.context.coverage),
            outcome,
        }
    }
}

impl BrowserSession {
    pub(crate) fn check(&self, state_id: u64, expr: &Expectation) -> Result<Check, SessionError> {
        let current = self.ledger.current().ok_or(SessionError::NoState)?;
        if current.handle.state_id != state_id {
            return Err(SessionError::UnknownState(state_id));
        }
        Ok(Check::evaluate(expr, None, Some(current), None))
    }
}

impl ActionCapture<'_> {
    pub(super) fn check(&self, expr: &Expectation, dispatch: DispatchStatus) -> Check {
        let gap = match self.before().zip(self.after()) {
            _ if dispatch != DispatchStatus::Acknowledged => Some("dispatch_not_acknowledged"),
            None => Some("capture_failed"),
            Some((a, b))
                if !observed(a)
                    || b.checkpoint_required
                    || epoch_key(&a.state) != epoch_key(&b.state) =>
            {
                Some("observation_gap")
            }
            Some(_) => None,
        };
        Check::evaluate(expr, self.before(), self.after(), gap)
    }
}
