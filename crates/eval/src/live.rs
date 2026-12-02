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

use crate::bundle::{Scenario, TaskFamily};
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
    // Reset is a separate observation: a successful task does not imply that
    // the next attempt starts from the initial state.
    let reset_after = verify_initial(adapter, scenario).is_ok();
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
        reset_after,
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
    reset_after: bool,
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
            reset_after,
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

/// Aggregate live report. Every completed pair is retained; malformed
/// attempts are named in `notes` and included in the totals.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct LiveReport {
    /// Completed pairs ordered by pair index.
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

/// Builds a paired report keyed by pair identity.
#[must_use]
pub fn summarize(attempts: &[LiveAttempt]) -> LiveReport {
    let mut pairs = Vec::new();
    let mut notes = Vec::new();
    let mut research_only = false;
    let mut by_pair = BTreeMap::<usize, Vec<LiveAttempt>>::new();
    for attempt in attempts {
        by_pair
            .entry(attempt.pair)
            .or_default()
            .push(attempt.clone());
    }
    for (pair_id, mut entries) in by_pair {
        entries.sort_by_key(|attempt| attempt.position);
        if entries.len() != 2
            || entries[0].position != 0
            || entries[1].position != 1
            || entries[0].task_id != entries[1].task_id
        {
            research_only = true;
            notes.push(format!(
                "pair {pair_id} is malformed: expected position 0 and 1 for one task"
            ));
            continue;
        }
        let first = entries[0].clone();
        let second = entries[1].clone();
        let comparable = first.is_causal() && second.is_causal();
        if !comparable {
            research_only = true;
            notes.push(format!(
                "pair {pair_id} is research-only: reset or manifest failed"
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

/// A material external change that makes a pair research-only.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Drift {
    /// A captcha or bot check appeared.
    Captcha,
    /// The site forced a login or account wall.
    ForcedLogin,
    /// The site was unavailable or returned an error page.
    Outage,
    /// Locale or currency changed between attempts.
    LocaleOrCurrency,
    /// The results page changed materially between attempts.
    MaterialChange,
}

/// One attempt as observed by a driver.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct AttemptRun {
    /// Task the driver actually ran.
    pub task_id: String,
    /// Observation mode the driver actually ran.
    pub mode: ObserveMode,
    /// Pair index the driver actually ran.
    pub pair: usize,
    /// Position inside the pair (0 or 1).
    pub position: u8,
    /// Delivered tokens.
    pub tokens: u64,
    /// Oracle outcome.
    pub success: bool,
    /// Initial state verified before the run.
    pub reset_before: bool,
    /// Initial state verified again after the run.
    pub reset_after: bool,
    /// Setup and reset time.
    pub setup_ms: u64,
    /// Task time.
    pub run_ms: u64,
    /// Failure category, when any.
    pub failure: Option<String>,
    /// External change observed during the attempt.
    pub drift: Option<Drift>,
}

/// A paired live series over runnable bundles.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct SeriesConfig {
    /// Repetitions per runnable task.
    pub repetitions: usize,
    /// Baseline mode.
    pub baseline: ObserveMode,
    /// Candidate mode.
    pub candidate: ObserveMode,
    /// Complete manifest pinned before the first attempt.
    pub manifest: LiveManifest,
    /// Stop after this many tasks the baseline completed and the candidate did
    /// not. The protocol uses two.
    pub stop_losses: usize,
}

/// A pair with its site and family.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct SeriesPair {
    /// Site from the bundle metadata.
    pub site: String,
    /// Task family from the bundle metadata.
    pub family: TaskFamily,
    /// Paired attempts.
    pub pair: LivePair,
}

/// Counts for one site or one site/family group.
#[derive(Clone, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub struct GroupReport {
    /// Pairs in the group.
    pub pairs: usize,
    /// Pairs that are causal.
    pub comparable: usize,
    /// Baseline successes.
    pub baseline_success: usize,
    /// Candidate successes.
    pub candidate_success: usize,
    /// Tasks the baseline completed and the candidate did not.
    pub candidate_losses: usize,
    /// Median paired token delta.
    pub median_token_delta: Option<i64>,
    /// Smallest and largest paired token delta.
    pub token_range: Option<(i64, i64)>,
}

/// A paired series report. Every attempt stays in `pairs`.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct SeriesReport {
    /// Pairs planned from runnable tasks.
    pub planned_pairs: usize,
    /// Pairs actually run.
    pub completed_pairs: usize,
    /// The stop rule ended the series early.
    pub stopped: bool,
    /// Candidate losses observed.
    pub candidate_losses: usize,
    /// Paired attempts in run order.
    pub pairs: Vec<SeriesPair>,
    /// Per-site counts.
    pub by_site: BTreeMap<String, GroupReport>,
    /// Per-site/family counts keyed as `site/family`.
    pub by_site_family: BTreeMap<String, GroupReport>,
    /// Research-only explanations.
    pub notes: Vec<String>,
}

impl SeriesReport {
    /// Whether every planned pair ran and every pair is causal.
    #[must_use]
    pub fn is_complete(&self) -> bool {
        !self.stopped && self.completed_pairs == self.planned_pairs
    }

    /// Whether every pair is causal.
    #[must_use]
    pub fn all_comparable(&self) -> bool {
        self.pairs.iter().all(|entry| entry.pair.comparable)
    }
}

/// The series could not start.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum SeriesError {
    /// The manifest gate failed.
    IncompleteManifest(Vec<String>),
    /// No task was runnable.
    NoRunnableTasks,
    /// The driver returned a result for a different request.
    AttemptMismatch {
        /// Requested scenario/mode/pair/position.
        requested: String,
        /// Returned scenario/mode/pair/position.
        got: String,
    },
}

/// Runs a paired series.
///
/// The callback must create a fresh browser context and a fresh agent session
/// for every call; the runner enforces order, pairing, alternation, and the
/// stop rule, not the driver's reset mechanics. A blocked bundle is skipped
/// with a note and never counted as a pair.
#[allow(
    clippy::too_many_lines,
    reason = "the series loop keeps order, reset, stop, and grouping in one auditable place"
)]
pub fn run_series<F>(
    tasks: &[Scenario],
    config: &SeriesConfig,
    mut attempt: F,
) -> Result<SeriesReport, SeriesError>
where
    F: FnMut(&Scenario, ObserveMode, usize, u8) -> AttemptRun,
{
    if !config.manifest.is_complete() {
        return Err(SeriesError::IncompleteManifest(
            config
                .manifest
                .missing()
                .into_iter()
                .map(str::to_owned)
                .collect(),
        ));
    }
    let runnable = tasks
        .iter()
        .filter(|scenario| scenario.runnable())
        .collect::<Vec<_>>();
    if runnable.is_empty() {
        return Err(SeriesError::NoRunnableTasks);
    }

    let mut notes = Vec::new();
    for scenario in tasks.iter().filter(|scenario| !scenario.runnable()) {
        let reason = scenario
            .live
            .as_ref()
            .and_then(|live| live.status_reason.clone())
            .unwrap_or_else(|| "no reason recorded".to_owned());
        notes.push(format!(
            "{} skipped: not runnable ({reason})",
            scenario.spec.id
        ));
    }

    let planned_pairs = runnable.len().saturating_mul(config.repetitions);
    let mut pairs = Vec::new();
    let mut candidate_losses = 0_usize;
    let mut stopped = false;
    let mut pair_index = 0_usize;
    for scenario in &runnable {
        let Some(live) = scenario.live.as_ref() else {
            continue;
        };
        for _ in 0..config.repetitions {
            if config.stop_losses > 0 && candidate_losses >= config.stop_losses {
                stopped = true;
                break;
            }
            let order = if pair_index % 2 == 0 {
                (config.baseline, config.candidate)
            } else {
                (config.candidate, config.baseline)
            };
            let mut attempts = Vec::with_capacity(2);
            for (position, mode) in [(0_u8, order.0), (1_u8, order.1)] {
                let run = attempt(scenario, mode, pair_index, position);
                if run.task_id != scenario.spec.id
                    || run.mode != mode
                    || run.pair != pair_index
                    || run.position != position
                {
                    return Err(SeriesError::AttemptMismatch {
                        requested: format!(
                            "{} {mode:?} pair {pair_index} position {position}",
                            scenario.spec.id
                        ),
                        got: format!(
                            "{} {:?} pair {} position {}",
                            run.task_id, run.mode, run.pair, run.position
                        ),
                    });
                }
                if let Some(drift) = run.drift {
                    notes.push(format!("pair {pair_index} {mode:?} drift: {drift:?}"));
                }
                attempts.push(LiveAttempt {
                    task_id: scenario.spec.id.clone(),
                    mode,
                    pair: pair_index,
                    position,
                    setup_ms: run.setup_ms,
                    run_ms: run.run_ms,
                    tokens: run.tokens,
                    success: run.success,
                    reset_before: run.reset_before,
                    reset_after: run.reset_after,
                    external_change: run.drift.is_some(),
                    failure: run.failure,
                    manifest: config.manifest.clone(),
                });
            }
            let pair = pair_from(attempts[0].clone(), attempts[1].clone());
            if !pair.comparable {
                notes.push(format!("pair {pair_index} is research-only"));
            }
            let baseline = if pair.first.mode == config.baseline {
                &pair.first
            } else {
                &pair.second
            };
            let candidate = if pair.first.mode == config.candidate {
                &pair.first
            } else {
                &pair.second
            };
            if pair.comparable && baseline.success && !candidate.success {
                candidate_losses = candidate_losses.saturating_add(1);
            }
            pairs.push(SeriesPair {
                site: live.site.clone(),
                family: live.family,
                pair,
            });
            pair_index = pair_index.saturating_add(1);
        }
        if stopped {
            break;
        }
    }

    let by_site = group_pairs(&pairs, config, |entry| entry.site.clone());
    let by_site_family = group_pairs(&pairs, config, |entry| {
        format!("{}/{:?}", entry.site, entry.family)
    });
    Ok(SeriesReport {
        planned_pairs,
        completed_pairs: pairs.len(),
        stopped,
        candidate_losses,
        pairs,
        by_site,
        by_site_family,
        notes,
    })
}

fn group_pairs<F>(
    pairs: &[SeriesPair],
    config: &SeriesConfig,
    key: F,
) -> BTreeMap<String, GroupReport>
where
    F: Fn(&SeriesPair) -> String,
{
    let mut groups: BTreeMap<String, Vec<&SeriesPair>> = BTreeMap::new();
    for entry in pairs {
        groups.entry(key(entry)).or_default().push(entry);
    }
    groups
        .into_iter()
        .map(|(key, entries)| {
            let comparable = entries
                .iter()
                .filter(|entry| entry.pair.comparable)
                .collect::<Vec<_>>();
            let deltas = comparable
                .iter()
                .map(|entry| entry.pair.token_delta)
                .collect::<Vec<_>>();
            let baseline_success = comparable
                .iter()
                .filter(|entry| {
                    let attempt = if entry.pair.first.mode == config.baseline {
                        &entry.pair.first
                    } else {
                        &entry.pair.second
                    };
                    attempt.success
                })
                .count();
            let candidate_success = comparable
                .iter()
                .filter(|entry| {
                    let attempt = if entry.pair.first.mode == config.candidate {
                        &entry.pair.first
                    } else {
                        &entry.pair.second
                    };
                    attempt.success
                })
                .count();
            let candidate_losses = entries
                .iter()
                .filter(|entry| entry.pair.comparable)
                .filter(|entry| {
                    let baseline = if entry.pair.first.mode == config.baseline {
                        &entry.pair.first
                    } else {
                        &entry.pair.second
                    };
                    let candidate = if entry.pair.first.mode == config.candidate {
                        &entry.pair.first
                    } else {
                        &entry.pair.second
                    };
                    baseline.success && !candidate.success
                })
                .count();
            let mut sorted = deltas.clone();
            sorted.sort_unstable();
            (
                key,
                GroupReport {
                    pairs: entries.len(),
                    comparable: comparable.len(),
                    baseline_success,
                    candidate_success,
                    candidate_losses,
                    token_range: sorted.first().copied().zip(sorted.last().copied()),
                    median_token_delta: median(&sorted),
                },
            )
        })
        .collect()
}

fn pair_from(first: LiveAttempt, second: LiveAttempt) -> LivePair {
    let comparable = first.is_causal() && second.is_causal();
    LivePair {
        token_delta: i64::try_from(second.tokens).unwrap_or(i64::MAX)
            - i64::try_from(first.tokens).unwrap_or(i64::MAX),
        success_delta: i8::from(second.success) - i8::from(first.success),
        first,
        second,
        comparable,
    }
}

fn median(sorted: &[i64]) -> Option<i64> {
    if sorted.is_empty() {
        return None;
    }
    if sorted.len() % 2 == 0 {
        let left = sorted[sorted.len() / 2 - 1];
        let right = sorted[sorted.len() / 2];
        Some((left + right) / 2)
    } else {
        Some(sorted[sorted.len() / 2])
    }
}

fn millis(duration: std::time::Duration) -> u64 {
    u64::try_from(duration.as_millis()).unwrap_or(u64::MAX)
}

#[cfg(test)]
mod tests {
    use state_engine::task::{
        Constraints, EvaluationSpec, OracleKind, OracleSpec, ResetSpec, SetupSpec, TaskSpec,
    };

    use super::*;
    use crate::bundle::{LiveMetadata, LiveStatus};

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

    fn live_scenario(id: &str, site: &str, family: TaskFamily, status: LiveStatus) -> Scenario {
        Scenario {
            spec: TaskSpec {
                id: id.to_owned(),
                goal: "On the site, find a hotel and report three with prices.".to_owned(),
                setup: SetupSpec {
                    initial_state_ref: "https://example.test/".to_owned(),
                },
                reset: ResetSpec {
                    procedure_ref: "fresh-context".to_owned(),
                    verification_ref: "reset.js".to_owned(),
                },
                success_oracle: OracleSpec {
                    kind: OracleKind::Assertion,
                    checks_ref: "oracle.js".to_owned(),
                },
                constraints: Constraints {
                    allowed_actions_ref: "agent".to_owned(),
                    time_limit_s: 300,
                    token_budget: 20_000,
                    action_limit: 12,
                },
                evaluation: EvaluationSpec {
                    required_facts_ref: None,
                    external_failure_rules_ref: None,
                },
            },
            initial_url: "https://example.test/".to_owned(),
            steps: Vec::new(),
            oracle: "answer.properties.length >= 3".to_owned(),
            reset_check: "location.origin === 'https://example.test'".to_owned(),
            directory: std::path::PathBuf::from("."),
            live: Some(LiveMetadata {
                site: site.to_owned(),
                family,
                locale: "en-US".to_owned(),
                timezone: "Asia/Tokyo".to_owned(),
                currency: "site-default".to_owned(),
                status,
                status_reason: (status != LiveStatus::Measurable)
                    .then(|| "coverage is blocked".to_owned()),
            }),
        }
    }

    fn six_tasks() -> Vec<Scenario> {
        let mut tasks = Vec::new();
        for (site, prefix) in [("booking", "B"), ("trip", "T")] {
            for (family, suffix) in [
                (TaskFamily::Search, "1"),
                (TaskFamily::FreeCancellation, "2"),
                (TaskFamily::PriceSort, "3"),
            ] {
                tasks.push(live_scenario(
                    &format!("{prefix}{suffix}"),
                    site,
                    family,
                    LiveStatus::Measurable,
                ));
            }
        }
        tasks
    }

    fn series_config() -> SeriesConfig {
        SeriesConfig {
            repetitions: 3,
            baseline: ObserveMode::O0Full,
            candidate: ObserveMode::O1Reduced,
            manifest: manifest(),
            stop_losses: 2,
        }
    }

    fn run_for(scenario: &Scenario, mode: ObserveMode, pair: usize, position: u8) -> AttemptRun {
        AttemptRun {
            task_id: scenario.spec.id.clone(),
            mode,
            pair,
            position,
            tokens: 100,
            success: true,
            reset_before: true,
            reset_after: true,
            setup_ms: 10,
            run_ms: 100,
            failure: None,
            drift: None,
        }
    }

    #[test]
    fn an_incomplete_manifest_aborts_before_the_first_attempt() {
        let mut config = series_config();
        config.manifest.fields.remove("viewport");
        let mut called = false;
        let error = run_series(&six_tasks(), &config, |scenario, mode, pair, position| {
            called = true;
            run_for(scenario, mode, pair, position)
        })
        .expect_err("manifest must gate the series");
        assert!(!called);
        assert_eq!(
            error,
            SeriesError::IncompleteManifest(vec!["viewport".to_owned()])
        );
    }

    #[test]
    fn eighteen_pairs_run_with_alternating_order_and_per_site_reports() {
        let mut calls = 0;
        let report = run_series(
            &six_tasks(),
            &series_config(),
            |scenario, mode, pair, position| {
                calls += 1;
                let mut outcome = run_for(scenario, mode, pair, position);
                outcome.tokens = calls;
                outcome
            },
        )
        .expect("series");

        assert_eq!(calls, 36);
        assert_eq!(report.planned_pairs, 18);
        assert_eq!(report.completed_pairs, 18);
        assert!(report.is_complete());
        assert!(report.all_comparable());
        assert!(!report.stopped);
        assert_eq!(report.pairs[0].pair.first.mode, ObserveMode::O0Full);
        assert_eq!(report.pairs[1].pair.first.mode, ObserveMode::O1Reduced);
        assert_eq!(report.by_site.len(), 2);
        assert_eq!(report.by_site_family.len(), 6);
        assert!(report.by_site.values().all(|group| group.pairs == 9));
        assert!(report.by_site_family.values().all(|group| group.pairs == 3));
        assert_eq!(report.notes, Vec::<String>::new());
    }

    #[test]
    fn the_stop_rule_ends_the_series_after_two_candidate_losses() {
        let tasks = six_tasks().into_iter().take(3).collect::<Vec<_>>();
        let mut calls = 0;
        let report = run_series(
            &tasks,
            &series_config(),
            |scenario, mode, pair, position| {
                calls += 1;
                let mut outcome = run_for(scenario, mode, pair, position);
                outcome.success = !(mode == ObserveMode::O1Reduced && pair < 2);
                outcome
            },
        )
        .expect("series");

        assert!(report.stopped);
        assert_eq!(report.candidate_losses, 2);
        assert_eq!(report.completed_pairs, 2);
        assert_eq!(report.planned_pairs, 9);
        assert!(!report.is_complete());
        assert_eq!(calls, 4);
    }

    #[test]
    fn a_non_causal_candidate_loss_does_not_stop_the_series() {
        let tasks = six_tasks().into_iter().take(1).collect::<Vec<_>>();
        let mut config = series_config();
        config.stop_losses = 1;
        let report = run_series(&tasks, &config, |scenario, mode, pair, position| {
            let mut outcome = run_for(scenario, mode, pair, position);
            if pair == 0 {
                outcome.success = mode != ObserveMode::O1Reduced;
                outcome.reset_before = false;
            }
            outcome
        })
        .expect("series");
        assert!(
            !report.stopped,
            "a research-only pair must not stop the series"
        );
        assert_eq!(report.completed_pairs, 3);
    }

    #[test]
    fn a_mismatched_attempt_is_rejected() {
        let tasks = six_tasks().into_iter().take(1).collect::<Vec<_>>();
        let error = run_series(
            &tasks,
            &series_config(),
            |scenario, mode, pair, position| {
                let mut outcome = run_for(scenario, mode, pair, position);
                outcome.task_id = "other".to_owned();
                outcome
            },
        )
        .expect_err("mismatched attempt");
        assert!(
            matches!(error, SeriesError::AttemptMismatch { .. }),
            "{error:?}"
        );
    }

    #[test]
    fn drift_and_a_failed_post_reset_make_a_pair_research_only() {
        let tasks = six_tasks().into_iter().take(1).collect::<Vec<_>>();
        let mut calls = 0;
        let report = run_series(
            &tasks,
            &series_config(),
            |scenario, mode, pair, position| {
                calls += 1;
                let mut outcome = run_for(scenario, mode, pair, position);
                if pair == 0 {
                    outcome.drift = Some(Drift::Captcha);
                }
                if pair == 1 {
                    outcome.reset_after = false;
                }
                outcome
            },
        )
        .expect("series");

        assert_eq!(report.completed_pairs, 3);
        assert!(!report.pairs[0].pair.comparable);
        assert!(!report.pairs[1].pair.comparable);
        assert!(report.pairs[2].pair.comparable);
        assert!(report.notes.iter().any(|note| note.contains("Captcha")));
        assert!(
            report
                .notes
                .iter()
                .any(|note| note.contains("research-only"))
        );
        assert_eq!(report.by_site["booking"].comparable, 1);
    }

    #[test]
    fn a_successful_task_with_a_failed_post_reset_is_not_causal() {
        let tasks = six_tasks().into_iter().take(1).collect::<Vec<_>>();
        let report = run_series(
            &tasks,
            &series_config(),
            |scenario, mode, pair, position| {
                let mut outcome = run_for(scenario, mode, pair, position);
                outcome.reset_after = false;
                outcome
            },
        )
        .expect("series");
        assert!(report.pairs.iter().all(|entry| !entry.pair.comparable));
        assert!(!report.all_comparable());
    }

    #[test]
    fn a_blocked_task_is_skipped_and_named_in_the_report() {
        let mut tasks = six_tasks().into_iter().take(1).collect::<Vec<_>>();
        tasks.push(live_scenario(
            "B2",
            "booking",
            TaskFamily::FreeCancellation,
            LiveStatus::Blocked,
        ));
        let report = run_series(&tasks, &series_config(), run_for).expect("series");
        assert_eq!(report.planned_pairs, 3);
        assert_eq!(report.completed_pairs, 3);
        assert!(report.notes.iter().any(|note| note.contains("B2 skipped")));
    }

    #[test]
    fn order_alternates_between_pairs() {
        let order = alternating_order(4, ObserveMode::O0Full, ObserveMode::O2Entities);
        assert_eq!(
            order,
            vec![
                (ObserveMode::O0Full, ObserveMode::O2Entities),
                (ObserveMode::O2Entities, ObserveMode::O0Full),
                (ObserveMode::O0Full, ObserveMode::O2Entities),
                (ObserveMode::O2Entities, ObserveMode::O0Full),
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
    fn summarize_names_malformed_pairs_without_dropping_valid_ones() {
        let attempts = vec![
            attempt(0, 0, ObserveMode::O0Full, 100, true),
            attempt(0, 1, ObserveMode::O2Entities, 40, true),
            attempt(1, 0, ObserveMode::O2Entities, 30, true),
            attempt(1, 0, ObserveMode::O2Entities, 35, true),
            attempt(2, 0, ObserveMode::O0Full, 90, true),
            attempt(2, 1, ObserveMode::O2Entities, 45, true),
        ];
        let report = summarize(&attempts);
        assert_eq!(report.pairs.len(), 2);
        assert_eq!(report.pairs[0].first.pair, 0);
        assert_eq!(report.pairs[1].first.pair, 2);
        assert!(report.research_only);
        assert!(
            report
                .notes
                .iter()
                .any(|note| note.contains("pair 1 is malformed")),
            "{:?}",
            report.notes
        );
    }

    #[test]
    fn summarize_pairs_by_identity_not_input_order() {
        let attempts = vec![
            attempt(1, 1, ObserveMode::O0Full, 90, true),
            attempt(0, 1, ObserveMode::O2Entities, 40, true),
            attempt(1, 0, ObserveMode::O2Entities, 30, true),
            attempt(0, 0, ObserveMode::O0Full, 100, true),
        ];
        let report = summarize(&attempts);
        assert_eq!(report.pairs.len(), 2);
        assert_eq!(report.pairs[0].first.pair, 0);
        assert_eq!(report.pairs[0].second.pair, 0);
        assert_eq!(report.pairs[1].first.pair, 1);
        assert_eq!(report.pairs[1].first.position, 0);
        assert!(report.pairs.iter().all(|pair| pair.comparable));
    }

    #[test]
    fn a_failed_reset_marks_the_pair_research_only() {
        let attempts = vec![
            attempt(0, 0, ObserveMode::O0Full, 100, true),
            attempt(0, 1, ObserveMode::O2Entities, 40, false),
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
            attempt(0, 1, ObserveMode::O2Entities, 40, true),
            attempt(1, 0, ObserveMode::O2Entities, 30, true),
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
