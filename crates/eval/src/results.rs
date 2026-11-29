//! Aggregated task results and the default-mode decision.
//!
//! Quality comes first. A mode is only considered for the default when it has
//! enough comparable runs and does not lose tasks. Token savings never override
//! a task failure, and a negative result is recorded as a completed check.

use serde::{Deserialize, Serialize};

use crate::delta::HypothesisOutcome;
use crate::lazy::ObserveMode;
use crate::live::LiveAttempt;

/// One task outcome with cost and grounding counters.
#[allow(
    clippy::struct_excessive_bools,
    reason = "success, partial, external failure, and timeout are separate axes"
)]
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct TaskOutcome {
    /// Task id.
    pub task_id: String,
    /// Observation mode.
    pub mode: ObserveMode,
    /// The task succeeded.
    pub success: bool,
    /// The task reached a partial result.
    pub partial: bool,
    /// Failure was external to the agent.
    pub external_failure: bool,
    /// The run timed out.
    pub timeout: bool,
    /// Grounding errors.
    pub grounding_errors: u64,
    /// Needed facts that were missed.
    pub missed_facts: u64,
    /// Wrong action arguments.
    pub wrong_arguments: u64,
    /// Extra steps beyond the reference path.
    pub extra_steps: u64,
    /// API reads.
    pub reads: u64,
    /// Region or entity expansions.
    pub expansions: u64,
    /// Model rounds, when an agent participated.
    pub llm_rounds: u64,
    /// Full-view fallbacks.
    pub full_fallbacks: u64,
    /// Stale references rejected.
    pub stale_refs: u64,
    /// Actions prevented before dispatch.
    pub prevented_actions: u64,
    /// Resyncs.
    pub resyncs: u64,
    /// Actions with an unknown effect.
    pub unknown_outcomes: u64,
    /// Lost delta bases.
    pub lost_bases: u64,
    /// Delivered tokens.
    pub tokens: u64,
    /// Total setup and run time.
    pub elapsed_ms: u64,
}

impl TaskOutcome {
    /// Builds an outcome from a scripted run report.
    #[must_use]
    pub fn from_report(report: &crate::runner::RunReport) -> Self {
        Self {
            task_id: report.task_id.clone(),
            mode: report.mode,
            success: report.success,
            partial: false,
            external_failure: false,
            timeout: false,
            grounding_errors: 0,
            missed_facts: 0,
            wrong_arguments: 0,
            extra_steps: 0,
            reads: report.delivery.reads,
            expansions: report.delivery.expansions,
            llm_rounds: report.delivery.llm_rounds,
            full_fallbacks: report.delivery.full_fallbacks,
            stale_refs: 0,
            prevented_actions: 0,
            resyncs: report.delivery.resyncs,
            unknown_outcomes: 0,
            lost_bases: report.delivery.failed_patch_bases,
            tokens: report.delivery.tokens,
            elapsed_ms: 0,
        }
    }

    /// Builds an outcome from a live attempt.
    #[must_use]
    pub fn from_attempt(attempt: &LiveAttempt, tokens: u64, reads: u64) -> Self {
        Self {
            task_id: attempt.task_id.clone(),
            mode: attempt.mode,
            success: attempt.success,
            partial: false,
            external_failure: false,
            timeout: attempt
                .failure
                .as_deref()
                .is_some_and(|failure| failure.contains("Timeout")),
            grounding_errors: 0,
            missed_facts: 0,
            wrong_arguments: 0,
            extra_steps: 0,
            reads,
            expansions: 0,
            llm_rounds: 0,
            full_fallbacks: 0,
            stale_refs: 0,
            prevented_actions: 0,
            resyncs: 0,
            unknown_outcomes: 0,
            lost_bases: 0,
            tokens,
            elapsed_ms: attempt.setup_ms.saturating_add(attempt.run_ms),
        }
    }
}

/// Aggregate for one mode.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct ModeSummary {
    /// Mode.
    pub mode: ObserveMode,
    /// Number of task runs.
    pub n: usize,
    /// Successful runs.
    pub successes: usize,
    /// Total tokens.
    pub tokens: u64,
    /// Total reads.
    pub reads: u64,
    /// Total model rounds.
    pub llm_rounds: u64,
    /// Grounding errors.
    pub grounding_errors: u64,
    /// Missed facts.
    pub missed_facts: u64,
    /// Wrong arguments.
    pub wrong_arguments: u64,
    /// Resyncs.
    pub resyncs: u64,
    /// Lost delta bases.
    pub lost_bases: u64,
    /// Unknown outcomes.
    pub unknown_outcomes: u64,
}

impl ModeSummary {
    /// Success rate in whole percent, or `None` for an empty set.
    #[must_use]
    pub fn success_rate(&self) -> Option<u32> {
        (self.n > 0)
            .then(|| u32::try_from(self.successes.saturating_mul(100) / self.n).unwrap_or(u32::MAX))
    }
}

/// One hypothesis result.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct HypothesisResult {
    /// H4–H7.
    pub id: String,
    /// Verdict.
    pub outcome: HypothesisOutcome,
    /// Number of comparable runs.
    pub n: usize,
    /// Why.
    pub note: String,
}

/// The final public report.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct ResultsReport {
    /// Task ids included.
    pub tasks: Vec<String>,
    /// Per-task outcomes, never aggregated away.
    pub outcomes: Vec<TaskOutcome>,
    /// Per-mode totals.
    pub modes: Vec<ModeSummary>,
    /// H4–H7.
    pub hypotheses: Vec<HypothesisResult>,
    /// Chosen default.
    pub default_mode: ObserveMode,
    /// Whether the choice is supported by quality evidence.
    pub default_justified: bool,
    /// Why the default stayed or changed.
    pub note: String,
    /// Whether runs used a live model.
    pub live: bool,
}

/// Summarizes outcomes by mode.
#[must_use]
pub fn summarize(outcomes: &[TaskOutcome]) -> Vec<ModeSummary> {
    let mut modes = Vec::new();
    for mode in [
        ObserveMode::O0Full,
        ObserveMode::O1OverviewExpand,
        ObserveMode::O2EntityQuery,
        ObserveMode::O3Delta,
        ObserveMode::O4DeltaLazy,
    ] {
        let selected = outcomes
            .iter()
            .filter(|outcome| outcome.mode == mode)
            .collect::<Vec<_>>();
        if selected.is_empty() {
            continue;
        }
        modes.push(ModeSummary {
            mode,
            n: selected.len(),
            successes: selected.iter().filter(|outcome| outcome.success).count(),
            tokens: selected.iter().map(|outcome| outcome.tokens).sum(),
            reads: selected.iter().map(|outcome| outcome.reads).sum(),
            llm_rounds: selected.iter().map(|outcome| outcome.llm_rounds).sum(),
            grounding_errors: selected
                .iter()
                .map(|outcome| outcome.grounding_errors)
                .sum(),
            missed_facts: selected.iter().map(|outcome| outcome.missed_facts).sum(),
            wrong_arguments: selected.iter().map(|outcome| outcome.wrong_arguments).sum(),
            resyncs: selected.iter().map(|outcome| outcome.resyncs).sum(),
            lost_bases: selected.iter().map(|outcome| outcome.lost_bases).sum(),
            unknown_outcomes: selected
                .iter()
                .map(|outcome| outcome.unknown_outcomes)
                .sum(),
        });
    }
    modes
}

/// Chooses the default mode by quality first, then total tokens.
///
/// With fewer than `minimum_tasks` runs per mode, the current default is kept
/// and the choice is marked unjustified.
#[must_use]
pub fn decide_default(
    modes: &[ModeSummary],
    current: ObserveMode,
    minimum_tasks: usize,
) -> (ObserveMode, bool, String) {
    if modes.is_empty() {
        return (current, false, "no task results".to_owned());
    }
    if modes.iter().any(|mode| mode.n < minimum_tasks) {
        return (
            current,
            false,
            format!("fewer than {minimum_tasks} runs for at least one mode"),
        );
    }
    let best_success = modes.iter().map(|mode| mode.successes).max().unwrap_or(0);
    let candidates = modes
        .iter()
        .filter(|mode| mode.successes == best_success)
        .collect::<Vec<_>>();
    let best = candidates
        .iter()
        .min_by_key(|mode| mode.tokens)
        .copied()
        .unwrap_or(&modes[0]);
    let justified = best.successes > 0;
    (
        best.mode,
        justified,
        format!(
            "{} succeeded {}/{} with {} tokens",
            mode_name(best.mode),
            best.successes,
            best.n,
            best.tokens
        ),
    )
}

/// Builds H4–H7 verdicts from the available evidence.
#[must_use]
pub fn hypotheses(outcomes: &[TaskOutcome], live: bool) -> Vec<HypothesisResult> {
    let n = outcomes.len();
    if !live || n < 3 {
        return ["H4", "H5", "H6", "H7"]
            .into_iter()
            .map(|id| HypothesisResult {
                id: id.to_owned(),
                outcome: HypothesisOutcome::InsufficientData,
                n,
                note: if live {
                    "fewer than three live task runs".to_owned()
                } else {
                    "scripted baseline does not exercise model decisions".to_owned()
                },
            })
            .collect();
    }
    ["H4", "H5", "H6", "H7"]
        .into_iter()
        .map(|id| HypothesisResult {
            id: id.to_owned(),
            outcome: HypothesisOutcome::InsufficientData,
            n,
            note: "the task set does not contain a controlled variant for this hypothesis"
                .to_owned(),
        })
        .collect()
}

fn mode_name(mode: ObserveMode) -> String {
    format!("{mode:?}")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn outcome(mode: ObserveMode, success: bool, tokens: u64) -> TaskOutcome {
        TaskOutcome {
            task_id: "task".to_owned(),
            mode,
            success,
            partial: false,
            external_failure: false,
            timeout: false,
            grounding_errors: 0,
            missed_facts: 0,
            wrong_arguments: 0,
            extra_steps: 0,
            reads: 1,
            expansions: 0,
            llm_rounds: 0,
            full_fallbacks: 0,
            stale_refs: 0,
            prevented_actions: 0,
            resyncs: 0,
            unknown_outcomes: 0,
            lost_bases: 0,
            tokens,
            elapsed_ms: 10,
        }
    }

    #[test]
    fn quality_beats_a_cheaper_failing_mode() {
        let modes = summarize(&[
            outcome(ObserveMode::O0Full, true, 100),
            outcome(ObserveMode::O0Full, true, 100),
            outcome(ObserveMode::O2EntityQuery, false, 10),
            outcome(ObserveMode::O2EntityQuery, false, 10),
        ]);
        let (mode, justified, note) = decide_default(&modes, ObserveMode::O0Full, 2);
        assert_eq!(mode, ObserveMode::O0Full);
        assert!(justified);
        assert!(note.contains("2/2"));
    }

    #[test]
    fn insufficient_runs_keep_the_current_default() {
        let modes = summarize(&[outcome(ObserveMode::O2EntityQuery, true, 10)]);
        let (mode, justified, _) = decide_default(&modes, ObserveMode::O0Full, 3);
        assert_eq!(mode, ObserveMode::O0Full);
        assert!(!justified);
    }

    #[test]
    fn scripted_runs_report_insufficient_hypothesis_data() {
        let outcomes = vec![outcome(ObserveMode::O0Full, true, 10)];
        let results = hypotheses(&outcomes, false);
        assert_eq!(results.len(), 4);
        assert!(
            results
                .iter()
                .all(|result| result.outcome == HypothesisOutcome::InsufficientData)
        );
        assert_eq!(results[0].n, 1);
    }
}
