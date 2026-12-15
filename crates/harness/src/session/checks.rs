//! Bind a core assertion to the exact observations used by the session.
use super::{
    ActionCapture, BrowserSession, DispatchStatus, ObservationRecord, SessionError,
    changes::observed, epoch_key,
};
use serde::Serialize;
use state_core::coverage::Coverage;
use state_core::expectation::{DependencyHistory, Expectation, Verdict};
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
    #[serde(skip_serializing_if = "Option::is_none")]
    history: Option<DependencyHistory>,
    #[serde(flatten)]
    outcome: Outcome,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
struct WaitEvidence {
    status: Stop,
    #[serde(skip_serializing_if = "Option::is_none")]
    reason: Option<&'static str>,
    captures: u32,
    elapsed_ms: u128,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum Stop {
    Satisfied,
    Timeout,
    Inconclusive,
}

impl Stop {
    fn name(self) -> &'static str {
        match self {
            Self::Satisfied => "satisfied",
            Self::Timeout => "timeout",
            Self::Inconclusive => "inconclusive",
        }
    }
}

enum Progress {
    Poll(Duration),
    Done(Stop, Option<&'static str>),
}

struct Wait {
    end: Instant,
    reachable: bool,
    pause: Duration,
    previous_unknown: Option<Verdict>,
}

impl Wait {
    fn expired(check: &Check) -> Stop {
        match &check.outcome {
            Outcome::Evaluated(v) if !v.result.is_unknown() => Stop::Timeout,
            _ => Stop::Inconclusive,
        }
    }

    fn advance(&mut self, check: &Check, now: Instant) -> Progress {
        let Outcome::Evaluated(v) = &check.outcome else {
            return Progress::Done(Stop::Inconclusive, None);
        };
        if now >= self.end {
            return Progress::Done(Self::expired(check), Some("deadline"));
        }
        if v.result.is_true() {
            return Progress::Done(Stop::Satisfied, None);
        }
        if !self.reachable {
            return Progress::Done(Stop::Inconclusive, Some("baseline_unavailable"));
        }
        // Back off only for repeated identical unknown evidence. Neither
        // partial coverage nor a temporarily absent owner is a terminal fact.
        let repeated = self.previous_unknown.as_ref() == Some(v);
        let remaining = self.end - now;
        let slow = repeated && remaining > Duration::from_millis(500);
        let delay = self
            .pause
            .min(Duration::from_millis(if slow { 500 } else { 250 }));
        self.previous_unknown = v.result.is_unknown().then(|| v.clone());
        self.pause = (delay * 2).min(Duration::from_millis(500));
        Progress::Poll(delay.min(remaining))
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(untagged)]
enum Outcome {
    Evaluated(Verdict),
    Missing {
        result: Tri,
        reason: &'static str,
        basis: &'static str,
    },
}

impl Check {
    fn record(&self, history: &mut DependencyHistory) {
        history.sample(match &self.outcome {
            Outcome::Evaluated(v) => Some(v),
            Outcome::Missing { .. } => None,
        });
    }

    fn evaluate(
        expr: &Expectation,
        before: Option<&ObservationRecord>,
        after: Option<&ObservationRecord>,
        gap: Option<&'static str>,
    ) -> Self {
        let missing = |reason| Outcome::Missing {
            result: Tri::Unknown,
            basis: "unavailable",
            reason,
        };
        let outcome = match (gap, after) {
            (Some(reason), _) => missing(reason),
            (None, None) => missing("capture_failed"),
            (None, Some(record)) if !observed(record) => missing("not_fresh_or_unobserved"),
            (None, Some(record)) => Outcome::Evaluated(expr.check(
                before.map(|r| &r.projection),
                &record.projection,
                record.context.coverage,
            )),
        };
        Self {
            wait: None,
            history: None,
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
            status: status.name().to_owned(),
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
        let mut history = expr.dependencies();
        // A wait starts at the pin. For an action the pre-input values are
        // binding evidence only: the transfer has not happened there yet.
        if dispatch.is_none()
            && let Some(h) = &mut history
        {
            Check::evaluate(expr, None, self.ledger.current(), None).record(h);
        }
        let mut wait = timeout.map(|ms| Wait {
            end: started + Duration::from_millis(ms.clamp(1, 10_000)),
            reachable: self
                .ledger
                .current()
                .is_some_and(|r| expr.can_satisfy(&r.projection)),
            pause: Duration::from_millis(25),
            previous_unknown: None,
        });
        let mut captures = 0;
        let mut baseline = None;
        let (mut check, error, stop) = loop {
            captures += 1;
            match self.capture_page() {
                Ok(previous) if captures == 1 => baseline = previous,
                Ok(_) => {}
                Err(error) => {
                    let before = baseline.as_ref().or_else(|| self.ledger.current());
                    let failed = Check::evaluate(expr, before, None, Some("capture_failed"));
                    if let Some(h) = &mut history {
                        failed.record(h);
                    }
                    break (
                        failed,
                        Some(error.to_string()),
                        wait.as_ref().map(|_| (Stop::Inconclusive, None)),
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
            if let Some(h) = &mut history {
                check.record(h);
            }
            let Some(machine) = &mut wait else {
                break (check, None, None);
            };
            match machine.advance(&check, Instant::now()) {
                Progress::Done(status, reason) => break (check, None, Some((status, reason))),
                Progress::Poll(delay) => std::thread::sleep(delay),
            }
            if Instant::now() >= machine.end {
                let status = Wait::expired(&check);
                break (check, None, Some((status, Some("deadline"))));
            }
        };
        check.history = history;
        check.wait = stop.map(|(status, reason)| WaitEvidence {
            status,
            reason,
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
