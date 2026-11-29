//! O3/O4 delivery comparison.
//!
//! This compares how the same recorded state is delivered. It never changes
//! the executor, the capture, or the success check. Each pair is reported; a
//! failure is not averaged into a token advantage.

use serde::{Deserialize, Serialize};

use crate::lazy::ObserveMode;

/// The cost and outcome of one run.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct RunCost {
    /// Observation mode.
    pub mode: ObserveMode,
    /// Task succeeded.
    pub success: bool,
    /// Approximate delivered tokens.
    pub tokens: u64,
    /// API reads.
    pub reads: u64,
    /// Region or entity expansions.
    pub expansions: u64,
    /// Structured queries.
    pub queries: u64,
    /// Applied patches.
    pub patches: u64,
    /// Checkpoints delivered or forced.
    pub checkpoints: u64,
    /// Patch bases that were not held.
    pub failed_patch_bases: u64,
    /// Resyncs.
    pub resyncs: u64,
    /// Patch applications that disagreed with a full materialization.
    pub desyncs: u64,
    /// Tokens spent re-sending unchanged history.
    pub redundant_tokens: u64,
}

impl From<&crate::runner::RunReport> for RunCost {
    fn from(report: &crate::runner::RunReport) -> Self {
        Self {
            mode: report.mode,
            success: report.success,
            tokens: report.delivery.tokens,
            reads: report.delivery.reads,
            expansions: report.delivery.expansions,
            queries: report.delivery.queries,
            patches: report.delivery.patches,
            checkpoints: report.delivery.checkpoints,
            failed_patch_bases: report.delivery.failed_patch_bases,
            resyncs: report.delivery.resyncs,
            desyncs: report.delivery.desyncs,
            redundant_tokens: report.delivery.redundant_tokens,
        }
    }
}

/// One baseline/delta pair.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct PairedRun {
    /// Full or lazy-without-delta baseline.
    pub baseline: RunCost,
    /// Delta mode under test.
    pub delta: RunCost,
    /// `delta.tokens - baseline.tokens`.
    pub token_delta: i64,
    /// Baseline success minus delta success.
    pub success_delta: i8,
}

/// The H6 verdict for one comparison.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HypothesisOutcome {
    /// Delta delivery reduced cost without losing a task.
    Supported,
    /// Delta delivery did not beat the baseline.
    NoAdvantage,
    /// Delta delivery lost a task the baseline completed.
    Regression,
    /// The available pairs cannot support a claim.
    InsufficientData,
}

/// A per-run and paired report. It has no aggregate that hides failures.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct DeltaReport {
    /// Baseline mode.
    pub baseline_mode: ObserveMode,
    /// Delta mode.
    pub delta_mode: ObserveMode,
    /// Paired runs in order.
    pub pairs: Vec<PairedRun>,
    /// Number of pairs.
    pub n: usize,
    /// Total token difference across pairs.
    pub token_delta: i64,
    /// Smallest and largest paired token difference.
    pub token_range: Option<(i64, i64)>,
    /// Verdict.
    pub outcome: HypothesisOutcome,
    /// Why the verdict was reached.
    pub note: String,
}

/// Compares a baseline series with a delta series.
///
/// Both series must be aligned by task and run order. Unmatched lengths are
/// insufficient data, not a reason to average the prefix.
#[must_use]
pub fn compare(baseline: &[RunCost], delta: &[RunCost]) -> DeltaReport {
    let baseline_mode = baseline
        .first()
        .map_or(ObserveMode::O2EntityQuery, |run| run.mode);
    let delta_mode = delta.first().map_or(ObserveMode::O3Delta, |run| run.mode);
    if baseline.len() != delta.len() || baseline.is_empty() {
        return DeltaReport {
            baseline_mode,
            delta_mode,
            pairs: Vec::new(),
            n: baseline.len().min(delta.len()),
            token_delta: 0,
            token_range: None,
            outcome: HypothesisOutcome::InsufficientData,
            note: "baseline and delta series are empty or not the same length".to_owned(),
        };
    }

    let pairs = baseline
        .iter()
        .zip(delta)
        .map(|(baseline, delta)| PairedRun {
            baseline: baseline.clone(),
            delta: delta.clone(),
            token_delta: i64::try_from(delta.tokens).unwrap_or(i64::MAX)
                - i64::try_from(baseline.tokens).unwrap_or(i64::MAX),
            success_delta: i8::from(delta.success) - i8::from(baseline.success),
        })
        .collect::<Vec<_>>();
    let token_delta = pairs.iter().map(|pair| pair.token_delta).sum();
    let lowest = pairs.iter().map(|pair| pair.token_delta).min();
    let highest = pairs.iter().map(|pair| pair.token_delta).max();
    let token_range = lowest.zip(highest);

    let outcome = if pairs.iter().any(|pair| pair.delta.desyncs > 0) {
        HypothesisOutcome::InsufficientData
    } else if pairs
        .iter()
        .any(|pair| !pair.delta.success && pair.baseline.success)
    {
        HypothesisOutcome::Regression
    } else if pairs.iter().any(|pair| !pair.baseline.success) {
        HypothesisOutcome::InsufficientData
    } else if pairs.iter().all(|pair| pair.token_delta < 0) {
        HypothesisOutcome::Supported
    } else {
        HypothesisOutcome::NoAdvantage
    };
    let note = match outcome {
        HypothesisOutcome::Supported => "every pair used fewer tokens with the same success",
        HypothesisOutcome::NoAdvantage => "at least one pair did not save tokens",
        HypothesisOutcome::Regression => "delta delivery lost a task the baseline completed",
        HypothesisOutcome::InsufficientData => {
            "a desync, a baseline failure, or an unverified patch prevents a claim"
        }
    }
    .to_owned();

    DeltaReport {
        baseline_mode,
        delta_mode,
        n: pairs.len(),
        pairs,
        token_delta,
        token_range,
        outcome,
        note,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cost(mode: ObserveMode, success: bool, tokens: u64) -> RunCost {
        RunCost {
            mode,
            success,
            tokens,
            reads: 1,
            expansions: 0,
            queries: 1,
            patches: 1,
            checkpoints: 0,
            failed_patch_bases: 0,
            resyncs: 0,
            desyncs: 0,
            redundant_tokens: 0,
        }
    }

    #[test]
    fn a_token_saving_pair_supports_h6() {
        let baseline = vec![cost(ObserveMode::O2EntityQuery, true, 100)];
        let delta = vec![cost(ObserveMode::O3Delta, true, 40)];
        let report = compare(&baseline, &delta);
        assert_eq!(report.outcome, HypothesisOutcome::Supported);
        assert_eq!(report.n, 1);
        assert_eq!(report.token_delta, -60);
        assert_eq!(report.pairs[0].success_delta, 0);
    }

    #[test]
    fn a_lost_task_is_a_regression_not_an_average() {
        let baseline = vec![cost(ObserveMode::O2EntityQuery, true, 100)];
        let delta = vec![cost(ObserveMode::O3Delta, false, 10)];
        let report = compare(&baseline, &delta);
        assert_eq!(report.outcome, HypothesisOutcome::Regression);
        assert_eq!(report.pairs[0].success_delta, -1);
    }

    #[test]
    fn a_desync_blocks_a_claim() {
        let baseline = vec![cost(ObserveMode::O2EntityQuery, true, 100)];
        let mut delta = cost(ObserveMode::O3Delta, true, 40);
        delta.desyncs = 1;
        let report = compare(&baseline, &[delta]);
        assert_eq!(report.outcome, HypothesisOutcome::InsufficientData);
    }

    #[test]
    fn mismatched_or_empty_series_are_insufficient() {
        let report = compare(&[], &[]);
        assert_eq!(report.outcome, HypothesisOutcome::InsufficientData);
        let baseline = vec![cost(ObserveMode::O2EntityQuery, true, 100)];
        let report = compare(&baseline, &[]);
        assert_eq!(report.outcome, HypothesisOutcome::InsufficientData);
    }
}
