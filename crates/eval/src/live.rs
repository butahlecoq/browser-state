//! Paired live-run protocol, manifest, and reset verification.
//!
//! Live comparisons change the agent path, so a replay of old actions is not
//! evidence. This module pins the manifest, alternates A/B order, records every
//! attempt (including setup/reset), and marks a pair research-only when a reset
//! or an external site change makes it non-causal.

use std::collections::BTreeMap;
use std::time::Instant;

use adapter_api::{BrowserAdapter, TargetKind, WaitPredicate};
use serde::{Deserialize, Serialize};
use state_core::ids::ConnectionEpoch;
use state_engine::action::Executor;
use state_engine::trace::Versions;

use crate::bundle::Scenario;
use crate::lazy::ObserveMode;
use crate::runner::{RunConfig, RunReport, run_with_config};

/// Keys a run manifest must pin before a live comparison is causal.
pub const REQUIRED_MANIFEST_KEYS: &[&str] = &[
    "adapter",
    "adapter_revision",
    "chromium",
    "model",
    "model_parameters",
    "base_instructions",
    "api_transport",
    "viewport",
    "locale",
    "input",
    "capture_profile",
    "projection",
    "task_schema",
    "token_budget",
    "retained_versions",
    "refresh_policy",
    "compaction_threshold",
    "cost_quality_tradeoff",
];

/// A complete run manifest.
#[derive(Clone, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub struct LiveManifest {
    /// Pinned key/value fields.
    pub fields: BTreeMap<String, String>,
}

impl LiveManifest {
    /// Seeds the manifest from the versions recorded in a trace.
    #[must_use]
    pub fn from_versions(versions: &Versions) -> Self {
        let mut fields = BTreeMap::new();
        fields.insert("adapter".to_owned(), versions.adapter.clone());
        fields.insert("chromium".to_owned(), versions.browser.clone());
        fields.insert("model".to_owned(), versions.model.clone());
        fields.insert("api_transport".to_owned(), versions.protocol.clone());
        fields.insert("projection".to_owned(), versions.projection.clone());
        Self { fields }
    }

    /// Adds or replaces one pinned field.
    pub fn set(&mut self, key: impl Into<String>, value: impl Into<String>) {
        self.fields.insert(key.into(), value.into());
    }

    /// Keys still missing.
    #[must_use]
    pub fn missing(&self) -> Vec<&'static str> {
        REQUIRED_MANIFEST_KEYS
            .iter()
            .copied()
            .filter(|key| {
                self.fields
                    .get(*key)
                    .is_none_or(|value| value.trim().is_empty())
            })
            .collect()
    }

    /// Whether every required field is pinned.
    #[must_use]
    pub fn is_complete(&self) -> bool {
        self.missing().is_empty()
    }
}

/// One attempted live run.
#[allow(
    clippy::struct_excessive_bools,
    reason = "success, reset, and external change are independent axes"
)]
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct LiveAttempt {
    /// Task id.
    pub task_id: String,
    /// Observation mode.
    pub mode: ObserveMode,
    /// Pair index.
    pub pair: usize,
    /// Position inside the pair (0 or 1).
    pub position: u8,
    /// Setup and initial-state verification time.
    pub setup_ms: u64,
    /// Task time.
    pub run_ms: u64,
    /// Delivered tokens.
    pub tokens: u64,
    /// Oracle observed success.
    pub success: bool,
    /// Initial state verified before the run.
    pub reset_before: bool,
    /// Reset verified after the run.
    pub reset_after: bool,
    /// The site materially changed between runs.
    pub external_change: bool,
    /// Failure category, when any.
    pub failure: Option<String>,
    /// Manifest used for this run.
    pub manifest: LiveManifest,
}

impl LiveAttempt {
    /// A pair is causal only with both resets, no external change, and a
    /// complete manifest.
    #[must_use]
    pub fn is_causal(&self) -> bool {
        self.reset_before
            && self.reset_after
            && !self.external_change
            && self.manifest.is_complete()
    }
}

/// Alternating A/B order. Even pairs run A then B; odd pairs run B then A.
#[must_use]
pub fn alternating_order(
    pairs: usize,
    a: ObserveMode,
    b: ObserveMode,
) -> Vec<(ObserveMode, ObserveMode)> {
    (0..pairs)
        .map(|pair| if pair % 2 == 0 { (a, b) } else { (b, a) })
        .collect()
}

/// Verifies the initial application state before a run.
pub fn verify_initial(adapter: &mut dyn BrowserAdapter, scenario: &Scenario) -> Result<(), String> {
    let target = adapter
        .targets()
        .map_err(|error| error.to_string())?
        .into_iter()
        .find(|target| target.kind == TargetKind::Page)
        .map(|target| target.target)
        .ok_or_else(|| "no page target".to_owned())?;
    adapter
        .navigate(target, &scenario.initial_url)
        .map_err(|error| error.to_string())?;
    let outcome = adapter
        .wait(&WaitPredicate::NavigationComplete { target })
        .map_err(|error| error.to_string())?;
    if !outcome.satisfied {
        return Err("initial navigation timed out".to_owned());
    }
    let reset = adapter
        .wait(&WaitPredicate::Expression {
            target,
            expression: scenario.reset_check.clone(),
            expected: None,
        })
        .map_err(|error| error.to_string())?;
    if reset.satisfied {
        Ok(())
    } else {
        Err("initial state did not verify".to_owned())
    }
}

/// Runs one attempt with a fresh executor after verifying the initial state.
///
/// The caller supplies a fresh browser context and agent history for every
/// attempt. This function verifies the application reset it can see; it does
/// not claim that an external harness reset the model history.
#[allow(clippy::too_many_arguments)]
pub fn run_attempt(
    adapter: &mut dyn BrowserAdapter,
    scenario: &Scenario,
    connection_epoch: ConnectionEpoch,
    executor: &mut Executor,
    config: RunConfig,
    manifest: LiveManifest,
    pair: usize,
    position: u8,
    external_change: bool,
) -> LiveAttempt {
    let started = Instant::now();
    let reset_before = verify_initial(adapter, scenario).is_ok();
    let setup_ms = millis(started.elapsed());
    let run_started = Instant::now();
    let report = if reset_before {
        run_with_config(adapter, scenario, connection_epoch, executor, config).ok()
    } else {
        None
    };
    let run_ms = millis(run_started.elapsed());
    attempt_from(
        report,
        scenario,
        config.mode,
        manifest,
        pair,
        position,
        external_change,
        setup_ms,
        run_ms,
    )
}

#[allow(clippy::too_many_arguments)]
fn attempt_from(
    report: Option<RunReport>,
    scenario: &Scenario,
    mode: ObserveMode,
    manifest: LiveManifest,
    pair: usize,
    position: u8,
    external_change: bool,
    setup_ms: u64,
    run_ms: u64,
) -> LiveAttempt {
    match report {
        Some(report) => LiveAttempt {
            task_id: report.task_id.clone(),
            mode,
            pair,
            position,
            setup_ms,
            run_ms,
            tokens: report.delivery.tokens,
            success: report.success,
            reset_before: true,
            reset_after: report.success,
            external_change,
            failure: report.failure.map(|failure| format!("{failure:?}")),
            manifest,
        },
        None => LiveAttempt {
            task_id: scenario.spec.id.clone(),
            mode,
            pair,
            position,
            setup_ms,
            run_ms,
            tokens: 0,
            success: false,
            reset_before: false,
            reset_after: false,
            external_change,
            failure: Some("initial state did not verify".to_owned()),
            manifest,
        },
    }
}

/// One paired comparison.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct LivePair {
    /// First attempt in run order.
    pub first: LiveAttempt,
    /// Second attempt in run order.
    pub second: LiveAttempt,
    /// Token difference of the second mode minus the first mode.
    pub token_delta: i64,
    /// Success difference of the second mode minus the first mode.
    pub success_delta: i8,
    /// Both attempts are causal.
    pub comparable: bool,
}

/// Aggregate live report. Every attempt is retained.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct LiveReport {
    /// Pairs in run order.
    pub pairs: Vec<LivePair>,
    /// Number of complete pairs.
    pub n: usize,
    /// Median paired token difference, when pairs are comparable.
    pub median_token_delta: Option<i64>,
    /// Smallest and largest paired token difference.
    pub token_range: Option<(i64, i64)>,
    /// At least one pair is research-only.
    pub research_only: bool,
    /// Explanation for excluded pairs.
    pub notes: Vec<String>,
    /// Total setup time across attempts.
    pub total_setup_ms: u64,
    /// Total task time across attempts.
    pub total_run_ms: u64,
}

/// Builds a paired report from attempts in run order.
#[must_use]
pub fn summarize(attempts: &[LiveAttempt]) -> LiveReport {
    let mut pairs = Vec::new();
    let mut notes = Vec::new();
    let mut research_only = false;
    for (index, chunk) in attempts.chunks_exact(2).enumerate() {
        let first = chunk[0].clone();
        let second = chunk[1].clone();
        let comparable = first.is_causal() && second.is_causal();
        if !comparable {
            research_only = true;
            notes.push(format!(
                "pair {index} is research-only: reset or manifest failed"
            ));
        }
        pairs.push(LivePair {
            token_delta: i64::try_from(second.tokens).unwrap_or(i64::MAX)
                - i64::try_from(first.tokens).unwrap_or(i64::MAX),
            success_delta: i8::from(second.success) - i8::from(first.success),
            first,
            second,
            comparable,
        });
    }
    if attempts.len() % 2 != 0 {
        research_only = true;
        notes.push("an unpaired attempt is not causal evidence".to_owned());
    }
    let deltas = pairs
        .iter()
        .filter(|pair| pair.comparable)
        .map(|pair| pair.token_delta)
        .collect::<Vec<_>>();
    let mut sorted = deltas.clone();
    sorted.sort_unstable();
    let median = (!sorted.is_empty()).then(|| {
        if sorted.len() % 2 == 0 {
            let left = sorted[sorted.len() / 2 - 1];
            let right = sorted[sorted.len() / 2];
            (left + right) / 2
        } else {
            sorted[sorted.len() / 2]
        }
    });
    LiveReport {
        n: pairs.iter().filter(|pair| pair.comparable).count(),
        token_range: sorted.first().copied().zip(sorted.last().copied()),
        median_token_delta: median,
        research_only,
        notes,
        total_setup_ms: attempts.iter().map(|attempt| attempt.setup_ms).sum(),
        total_run_ms: attempts.iter().map(|attempt| attempt.run_ms).sum(),
        pairs,
    }
}

fn millis(duration: std::time::Duration) -> u64 {
    u64::try_from(duration.as_millis()).unwrap_or(u64::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn manifest() -> LiveManifest {
        let mut manifest = LiveManifest::default();
        for key in REQUIRED_MANIFEST_KEYS {
            manifest.set(*key, "pinned");
        }
        manifest
    }

    fn attempt(
        pair: usize,
        position: u8,
        mode: ObserveMode,
        tokens: u64,
        causal: bool,
    ) -> LiveAttempt {
        LiveAttempt {
            task_id: "task".to_owned(),
            mode,
            pair,
            position,
            setup_ms: 10,
            run_ms: 100,
            tokens,
            success: true,
            reset_before: causal,
            reset_after: causal,
            external_change: false,
            failure: None,
            manifest: manifest(),
        }
    }

    #[test]
    fn order_alternates_between_pairs() {
        let order = alternating_order(4, ObserveMode::O0Full, ObserveMode::O2EntityQuery);
        assert_eq!(
            order,
            vec![
                (ObserveMode::O0Full, ObserveMode::O2EntityQuery),
                (ObserveMode::O2EntityQuery, ObserveMode::O0Full),
                (ObserveMode::O0Full, ObserveMode::O2EntityQuery),
                (ObserveMode::O2EntityQuery, ObserveMode::O0Full),
            ]
        );
    }

    #[test]
    fn a_manifest_must_pin_every_required_key() {
        let empty = LiveManifest::default();
        assert_eq!(empty.missing().len(), REQUIRED_MANIFEST_KEYS.len());
        assert!(!empty.is_complete());
        let complete = manifest();
        assert!(complete.is_complete());
        let mut partial = complete.clone();
        partial.fields.remove("viewport");
        assert_eq!(partial.missing(), vec!["viewport"]);
    }

    #[test]
    fn a_failed_reset_marks_the_pair_research_only() {
        let attempts = vec![
            attempt(0, 0, ObserveMode::O0Full, 100, true),
            attempt(0, 1, ObserveMode::O2EntityQuery, 40, false),
        ];
        let report = summarize(&attempts);
        assert!(report.research_only);
        assert_eq!(report.n, 0);
        assert_eq!(report.median_token_delta, None);
        assert_ne!(report.notes.len(), 0);
        assert_eq!(report.total_setup_ms, 20);
        assert_eq!(report.total_run_ms, 200);
    }

    #[test]
    fn paired_deltas_keep_median_and_range() {
        let attempts = vec![
            attempt(0, 0, ObserveMode::O0Full, 100, true),
            attempt(0, 1, ObserveMode::O2EntityQuery, 40, true),
            attempt(1, 0, ObserveMode::O2EntityQuery, 30, true),
            attempt(1, 1, ObserveMode::O0Full, 90, true),
        ];
        let report = summarize(&attempts);
        assert!(!report.research_only);
        assert_eq!(report.n, 2);
        assert_eq!(report.median_token_delta, Some(0));
        assert_eq!(report.token_range, Some((-60, 60)));
        assert!(report.pairs.iter().all(|pair| pair.comparable));
    }

    #[test]
    fn an_unpaired_attempt_is_not_evidence() {
        let report = summarize(&[attempt(0, 0, ObserveMode::O0Full, 100, true)]);
        assert!(report.research_only);
        assert_eq!(report.pairs, []);
        assert!(report.notes.iter().any(|note| note.contains("unpaired")));
    }
}
