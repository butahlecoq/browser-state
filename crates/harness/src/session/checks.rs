//! Bind a core assertion to the exact observations used by the session.
use super::{
    ActionCapture, BrowserSession, DispatchStatus, ObservationRecord, SessionError,
    changes::observed, epoch_key,
};
use serde::Serialize;
use state_core::coverage::Coverage;
use state_core::expectation::{Expectation, Verdict};
use state_core::logic::Tri;
use std::time::{Duration, Instant};

/// Evidence for an independent assertion, never a dispatch receipt.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Check {
    #[serde(skip_serializing_if = "Option::is_none")]
    from_observation_id: Option<u64>,
    observation_id: Option<u64>,
    coverage: Option<Coverage>,
    #[serde(skip_serializing_if = "Option::is_none")]
    wait: Option<WaitEvidence>,
    #[serde(flatten)]
    outcome: Outcome,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
struct WaitEvidence {
    status: &'static str,
    captures: u32,
    elapsed_ms: u128,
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
            wait: None,
            from_observation_id: before.map(|r| r.handle.observation_id),
            observation_id: after.map(|r| r.handle.observation_id),
            coverage: after.map(|r| r.context.coverage),
            outcome,
        }
    }

    fn terminal(&self, expired: bool) -> Option<&'static str> {
        match &self.outcome {
            Outcome::Missing { .. } => Some("inconclusive"),
            Outcome::Evaluated(v) if expired && v.result.is_unknown() => Some("inconclusive"),
            Outcome::Evaluated(_) if expired => Some("timeout"),
            Outcome::Evaluated(v) if v.result.is_true() => Some("satisfied"),
            Outcome::Evaluated(_) => None,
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

    pub(crate) fn wait_checked(
        &mut self,
        state_id: u64,
        expr: &Expectation,
        timeout: u64,
    ) -> Result<super::WaitResult, SessionError> {
        if self.current_state_id() != Some(state_id) {
            return Err(SessionError::UnknownState(state_id));
        }
        let (capture, check) = self.capture_checked(expr, None, Some(timeout));
        let status = check.wait.as_ref().expect("explicit wait").status;
        let held = capture.held.ok_or(SessionError::NoState)?;
        Ok(super::WaitResult {
            state_id: held.handle.state_id,
            observation_id: held.handle.observation_id,
            status: status.to_owned(),
            condition: Some("expect".into()),
            evidence: None,
            expectation: Some(check),
            next: capture.after().map(|r| r.handle.clone()),
            detail: capture.error,
        })
    }

    // Keep the original displaced record across every refresh. Intermediate
    // observations are never rebound as the baseline for changed/unchanged.
    pub(super) fn capture_checked(
        &mut self,
        expr: &Expectation,
        dispatch: Option<DispatchStatus>,
        timeout: Option<u64>,
    ) -> (ActionCapture<'_>, Check) {
        let started = Instant::now();
        let deadline = timeout.map(|ms| started + Duration::from_millis(ms.clamp(1, 10_000)));
        let mut pause = Duration::from_millis(25);
        let mut captures = 0;
        let mut baseline = None;
        let (mut check, error, status) = loop {
            captures += 1;
            match self.capture_page() {
                Ok(previous) if captures == 1 => baseline = previous,
                Ok(_) => {}
                Err(error) => {
                    let before = baseline.as_ref().or_else(|| self.ledger.current());
                    break (
                        Check::evaluate(expr, before, None, Some("capture_failed")),
                        Some(error.to_string()),
                        "inconclusive",
                    );
                }
            }
            let current = self.ledger.current();
            let gap = match baseline.as_ref().zip(current) {
                _ if dispatch.is_some_and(|s| s != DispatchStatus::Acknowledged) => {
                    Some("dispatch_not_acknowledged")
                }
                Some((a, b))
                    if observed(a)
                        && !b.checkpoint_required
                        && epoch_key(&a.state) == epoch_key(&b.state) =>
                {
                    None
                }
                _ => Some("observation_gap"),
            };
            let check = Check::evaluate(expr, baseline.as_ref(), current, gap);
            let Some(end) = deadline else {
                break (check, None, "sampled");
            };
            if let Some(status) = check.terminal(Instant::now() >= end) {
                break (check, None, status);
            }
            std::thread::sleep(pause.min(end.saturating_duration_since(Instant::now())));
            if Instant::now() >= end {
                let status = check.terminal(true).expect("deadline terminates wait");
                break (check, None, status);
            }
            pause = (pause * 2).min(Duration::from_millis(250));
        };
        check.wait = deadline.map(|_| WaitEvidence {
            status,
            captures,
            elapsed_ms: started.elapsed().as_millis(),
        });
        (
            ActionCapture {
                displaced: baseline,
                error,
                held: self.ledger.current(),
            },
            check,
        )
    }
}
