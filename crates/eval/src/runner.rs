//! Scripted baseline runner over the real adapter boundary.
//!
//! This is the O0 path: full observation, deterministic projection, the common
//! executor, and an operator-only oracle. It is intentionally not an LLM agent;
//! it proves the plumbing and makes failure categories visible.

use adapter_api::{BrowserAdapter, TargetKind, WaitPredicate};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

use state_core::api::{
    BudgetEstimate, Envelope, ReadBinding, ReadContext, ReadError, ReadPage, RecordView,
    estimate_tokens, full_view_records,
};
use state_core::builder::BuildError;
use state_core::coverage::{Coverage, Freshness, ScopeId, Timestamp};
use state_core::ids::{ConnectionEpoch, ObservationId, TargetId};
use state_core::observation::{LeaseConfig, ObservationStore};
use state_core::patch::{CheckpointReason, VerifiedApply, diff};
use state_core::projection::{
    ActionId, ProjectedAction, Projection, ProjectionActionKind, SemanticProjector,
};
use state_core::query::Predicate;
use state_core::state::CanonicalState;
use state_engine::action::{ActionInput, DispatchStatus, Executor, prepare_action};
use state_engine::session::{CaptureSession, Observed, SessionError};
use state_engine::trace::{
    AgentEvent, OracleEvent, RecordedObservation, RecordedRead, Trace, TraceRecorder, Versions,
};
use thiserror::Error;

use crate::bundle::{Scenario, Step, StepAction};
use crate::lazy::{LazyMetrics, LazySession, ObserveMode};

/// The result of one scripted baseline run.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct RunReport {
    /// Task id.
    pub task_id: String,
    /// Whether the oracle observed success and reset verified.
    pub success: bool,
    /// First failure category, when the run failed.
    pub failure: Option<Failure>,
    /// Brief human-readable summary.
    pub summary: String,
    /// Number of canonical states built.
    pub states: usize,
    /// Number of projected actions offered across the run.
    pub actions_offered: usize,
    /// Number of dispatched actions.
    pub actions_sent: usize,
    /// The oracle was never placed in the agent-facing view.
    pub oracle_visible_to_agent: bool,
    /// Observation mode used for delivery.
    pub mode: ObserveMode,
    /// Delivery counters for the selected mode. O0 has no lazy reads.
    pub delivery: LazyMetrics,
    /// The complete operator trace, including captures and oracle events.
    pub trace: Trace,
}

/// Delivery configuration for a baseline run.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct RunConfig {
    /// Observation mode.
    pub mode: ObserveMode,
    /// Per-read budget, when the caller sets one.
    pub budget: Option<u64>,
}

impl Default for RunConfig {
    fn default() -> Self {
        Self {
            mode: ObserveMode::O0Full,
            budget: None,
        }
    }
}

/// Why a run failed. Categories are stable enough to compare between runs.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Failure {
    /// The adapter reported no page target.
    NoPageTarget,
    /// Navigation did not complete.
    NavigationTimeout,
    /// A capture was built but contains a dirty scope.
    DirtyCapture {
        /// Scopes that were invalidated during capture.
        scopes: Vec<String>,
    },
    /// The builder rejected a capture.
    Build {
        /// Error text.
        detail: String,
    },
    /// A requested step did not exist in the current projection.
    ActionMissing {
        /// Step index.
        step: usize,
        /// Expected accessible name.
        name: String,
    },
    /// A step matched more than one projected action.
    ActionAmbiguous {
        /// Step index.
        step: usize,
        /// Expected accessible name.
        name: String,
        /// Number of matches.
        matches: usize,
    },
    /// The executor rejected the action.
    ActionRejected {
        /// Step index.
        step: usize,
        /// Error text.
        detail: String,
    },
    /// The protocol did not acknowledge the input.
    DispatchUnconfirmed {
        /// Step index.
        step: usize,
        /// Status detail.
        detail: String,
    },
    /// The oracle did not observe success.
    OracleFailed {
        /// Last observed value, when available.
        detail: String,
    },
    /// The reset check did not verify the initial state.
    ResetFailed,
    /// The adapter returned an error.
    Adapter {
        /// Error text.
        detail: String,
    },
    /// A lazy read failed.
    Read {
        /// Error text.
        detail: String,
    },
}

/// The runner could not start.
#[derive(Debug, Error)]
pub enum RunError {
    /// The adapter failed before the run could begin.
    #[error(transparent)]
    Adapter(#[from] adapter_api::AdapterError),
    /// A capture could not be built.
    #[error(transparent)]
    Build(#[from] BuildError),
}

/// Runs a scenario and always returns a report when the run started.
///
/// The caller supplies the adapter, the connection epoch, and a base executor.
/// The trace includes operator-only oracle events; use
/// [`Trace::agent_view`](state_engine::trace::Trace::agent_view) for the agent.
#[allow(clippy::too_many_lines)]
pub fn run(
    adapter: &mut dyn BrowserAdapter,
    scenario: &Scenario,
    connection_epoch: ConnectionEpoch,
    executor: &mut Executor,
) -> Result<RunReport, RunError> {
    run_with_config(
        adapter,
        scenario,
        connection_epoch,
        executor,
        RunConfig::default(),
    )
}

/// Runs a scenario with an explicit observation mode.
///
/// The mode changes only delivery: every mode sees the same captured state,
/// the same projection, and the same executor. It never changes what is
/// captured or what counts as success.
#[allow(clippy::too_many_lines)]
pub fn run_with_config(
    adapter: &mut dyn BrowserAdapter,
    scenario: &Scenario,
    connection_epoch: ConnectionEpoch,
    executor: &mut Executor,
    config: RunConfig,
) -> Result<RunReport, RunError> {
    let target = adapter
        .targets()?
        .into_iter()
        .find(|target| target.kind == TargetKind::Page)
        .map(|target| target.target);

    let Some(target) = target else {
        let mut recorder = TraceRecorder::new(Versions::default());
        recorder.agent_event(AgentEvent::Error {
            at: Timestamp::from_millis(0),
            code: "no_page_target".to_owned(),
            scope: None,
        });
        return Ok(failed_report(
            scenario,
            config,
            Failure::NoPageTarget,
            "adapter reported no page target",
            recorder.finish(),
        ));
    };

    let mut recorder = TraceRecorder::new(Versions::default());
    recorder.config("task", scenario.spec.id.clone());
    recorder.config("observation", format!("{:?}", config.mode));
    recorder.config("projection", SemanticProjector::ALGORITHM);
    recorder.config("policy", "scripted-baseline".to_owned());

    let mut session = CaptureSession::new(connection_epoch);
    let mut generation;
    let mut states = 0_usize;
    let mut actions_offered = 0_usize;
    let mut actions_sent = 0_usize;
    let mut delivery = LazyMetrics::default();

    if let Err(failure) = navigate_and_wait(adapter, target, &scenario.initial_url) {
        recorder.oracle_event(OracleEvent {
            at: Timestamp::from_millis(0),
            task_id: scenario.spec.id.clone(),
            success: Some(false),
            detail: format!("navigation failed: {failure:?}"),
        });
        return Ok(failed_report(
            scenario,
            config,
            failure,
            "initial navigation failed",
            recorder.finish(),
        ));
    }

    let observed = match observe_state(adapter, &mut session, &mut recorder, &mut states) {
        Ok(observed) => observed,
        Err(failure) => {
            return Ok(failed_report(
                scenario,
                config,
                failure,
                "initial capture failed",
                recorder.finish(),
            ));
        }
    };
    generation = session.generation();
    let mut state = observed.state.clone();
    let mut projection = SemanticProjector::flat(&state).with_fact_set(config.mode.fact_set());
    actions_offered += projection.actions.len();
    let mut delta_store = if config.mode.uses_delta() {
        Some(initial_delta_store(&projection, generation, &mut delivery))
    } else {
        None
    };
    if let Some(store) = &delta_store {
        record_delta_observation(&mut recorder, store);
    }
    let mut previous_projection = projection.clone();

    for (index, step) in scenario.steps.iter().enumerate() {
        let context = read_context(&state, &projection, generation);
        let (action_ids, step_metrics, reads) =
            match select_action_ids(config.mode, &projection, &context, step, config.budget) {
                Ok(selected) => selected,
                Err(error) => {
                    return Ok(failed_report(
                        scenario,
                        config,
                        Failure::Read {
                            detail: format!("{error:?}"),
                        },
                        "lazy delivery could not select the target action",
                        recorder.finish(),
                    ));
                }
            };
        if !config.mode.uses_delta() && index > 0 {
            delivery.redundant_tokens = delivery
                .redundant_tokens
                .saturating_add(step_metrics.tokens);
        }
        for read in reads {
            recorder.read(read);
        }
        delivery.merge(&step_metrics);
        let matches = action_ids
            .iter()
            .filter_map(|id| projection.action(*id))
            .collect::<Vec<_>>();
        if matches.is_empty() {
            return Ok(failed_report(
                scenario,
                config,
                Failure::ActionMissing {
                    step: index,
                    name: step.name.clone(),
                },
                "scripted target action is not present",
                recorder.finish(),
            ));
        }
        if matches.len() > 1 {
            return Ok(failed_report(
                scenario,
                config,
                Failure::ActionAmbiguous {
                    step: index,
                    name: step.name.clone(),
                    matches: matches.len(),
                },
                "scripted target action is ambiguous",
                recorder.finish(),
            ));
        }
        let action = matches[0];
        let request_id = format!("{}:step{}", scenario.spec.id, index);
        let input = match &step.action {
            StepAction::Click => ActionInput::default(),
            StepAction::Fill { text } => ActionInput {
                value: Some(text.clone()),
                ..ActionInput::default()
            },
            StepAction::Press { key, code } => ActionInput {
                key: Some(key.clone()),
                code: Some(code.clone()),
                ..ActionInput::default()
            },
            StepAction::Select { value } => ActionInput {
                value: Some(value.clone()),
                ..ActionInput::default()
            },
        };
        let prepared = match prepare_action(&projection, action.id.get(), input) {
            Ok(prepared) => prepared,
            Err(error) => {
                return Ok(failed_report(
                    scenario,
                    config,
                    Failure::ActionRejected {
                        step: index,
                        detail: error.to_string(),
                    },
                    "action could not be prepared",
                    recorder.finish(),
                ));
            }
        };
        match executor.execute_prepared(adapter, &state, &prepared, &request_id) {
            Ok(outcome) => {
                if outcome.dispatch == DispatchStatus::Acknowledged {
                    actions_sent += 1;
                }
                recorder.agent_event(AgentEvent::Action {
                    at: Timestamp::from_millis(generation),
                    request_id: request_id.clone(),
                    action_ref: outcome.action_ref,
                    dispatch: format!("{:?}", outcome.dispatch),
                    effect: format!("{:?}", outcome.effect),
                });
                if outcome.dispatch != DispatchStatus::Acknowledged {
                    return Ok(failed_report(
                        scenario,
                        config,
                        Failure::DispatchUnconfirmed {
                            step: index,
                            detail: format!(
                                "dispatch={:?} effect={:?}",
                                outcome.dispatch, outcome.effect
                            ),
                        },
                        "input was not acknowledged",
                        recorder.finish(),
                    ));
                }
            }
            Err(error) => {
                return Ok(failed_report(
                    scenario,
                    config,
                    Failure::ActionRejected {
                        step: index,
                        detail: error.to_string(),
                    },
                    "executor rejected the action",
                    recorder.finish(),
                ));
            }
        }

        match observe_state(adapter, &mut session, &mut recorder, &mut states) {
            Ok(observed) => {
                generation = session.generation();
                state = observed.state.clone();
                projection = SemanticProjector::flat(&state).with_fact_set(config.mode.fact_set());
                actions_offered += projection.actions.len();
                if observed.checkpoint_required && delta_store.is_some() {
                    delivery.resyncs = delivery.resyncs.saturating_add(1);
                    delivery.checkpoints = delivery.checkpoints.saturating_add(1);
                    delta_store = Some(initial_delta_store(&projection, generation, &mut delivery));
                } else if let Some(store) = delta_store.as_mut() {
                    deliver_delta(
                        store,
                        &previous_projection,
                        &projection,
                        generation,
                        &mut delivery,
                    );
                }
                if let Some(store) = &delta_store {
                    record_delta_observation(&mut recorder, store);
                }
                previous_projection = projection.clone();
            }
            Err(failure) => {
                return Ok(failed_report(
                    scenario,
                    config,
                    failure,
                    "post-action capture failed",
                    recorder.finish(),
                ));
            }
        }
    }

    let oracle = adapter
        .wait(&WaitPredicate::Expression {
            target,
            expression: scenario.oracle.clone(),
            expected: None,
        })
        .map_err(adapter_error)?;

    if !oracle.satisfied {
        let detail = oracle
            .last_value
            .clone()
            .unwrap_or_else(|| "oracle was not observed true".to_owned());
        recorder.oracle_event(OracleEvent {
            at: Timestamp::from_millis(generation),
            task_id: scenario.spec.id.clone(),
            success: Some(false),
            detail: detail.clone(),
        });
        let mut report = failed_report(
            scenario,
            config,
            Failure::OracleFailed { detail },
            "oracle did not observe success",
            recorder.finish(),
        );
        report.states = states;
        report.actions_offered = actions_offered;
        report.actions_sent = actions_sent;
        return Ok(report);
    }

    // Reset verification runs only after the oracle, so it can never teach the
    // agent-facing path what the success condition was.
    if let Err(failure) = navigate_and_wait(adapter, target, &scenario.initial_url) {
        return Ok(failed_report(
            scenario,
            config,
            failure,
            "reset navigation failed",
            recorder.finish(),
        ));
    }
    let reset = adapter
        .wait(&WaitPredicate::Expression {
            target,
            expression: scenario.reset_check.clone(),
            expected: None,
        })
        .map_err(adapter_error)?;
    if !reset.satisfied {
        return Ok(failed_report(
            scenario,
            config,
            Failure::ResetFailed,
            "reset check did not verify the initial state",
            recorder.finish(),
        ));
    }

    recorder.oracle_event(OracleEvent {
        at: Timestamp::from_millis(generation),
        task_id: scenario.spec.id.clone(),
        success: Some(true),
        detail: "oracle observed success and reset verified".to_owned(),
    });
    Ok(RunReport {
        task_id: scenario.spec.id.clone(),
        success: true,
        failure: None,
        summary: "scripted baseline completed the task and reset verified".to_owned(),
        states,
        actions_offered,
        actions_sent,
        oracle_visible_to_agent: false,
        mode: config.mode,
        delivery,
        trace: recorder.finish(),
    })
}

fn failed_report(
    scenario: &Scenario,
    config: RunConfig,
    failure: Failure,
    summary: &str,
    trace: Trace,
) -> RunReport {
    RunReport {
        task_id: scenario.spec.id.clone(),
        success: false,
        failure: Some(failure),
        summary: summary.to_owned(),
        states: trace.captures.len(),
        actions_offered: 0,
        actions_sent: 0,
        oracle_visible_to_agent: false,
        mode: config.mode,
        delivery: LazyMetrics::default(),
        trace,
    }
}

fn full_page(projection: &Projection, observation: ObservationId, generation: u64) -> ReadPage {
    ReadPage {
        envelope: Envelope {
            state_id: projection.state_id,
            observation_id: observation,
            scope: ScopeId::from("page"),
            coverage: Coverage::CompleteInScope,
            freshness: Freshness::Observed {
                checked_at: Timestamp::from_millis(generation),
            },
            truncated: false,
            omitted_reason: None,
            next_cursor: None,
            budget: BudgetEstimate {
                tokens: 1,
                approximate: true,
                limit: None,
            },
        },
        records: full_view_records(projection)
            .into_iter()
            .map(|record| RecordView {
                id: record.id,
                fields: record.fields,
                omitted_fields: Vec::new(),
                fetch: Some(record.fetch),
            })
            .collect(),
        omitted: BTreeMap::new(),
    }
}

fn page_tokens(page: &ReadPage) -> u64 {
    page.records.iter().fold(8_u64, |total, record| {
        total
            .saturating_add(estimate_tokens(&record.id))
            .saturating_add(
                record
                    .fields
                    .iter()
                    .map(|(name, value)| {
                        estimate_tokens(name).saturating_add(estimate_tokens(value))
                    })
                    .sum::<u64>(),
            )
    })
}

fn initial_delta_store(
    projection: &Projection,
    generation: u64,
    delivery: &mut LazyMetrics,
) -> ObservationStore {
    let mut store = ObservationStore::new(
        "scripted",
        "page",
        projection.state_id,
        LeaseConfig::default(),
    );
    let observation = store.overview(Timestamp::from_millis(generation));
    let page = full_page(projection, observation, generation);
    delivery.reads = delivery.reads.saturating_add(1);
    delivery.tokens = delivery.tokens.saturating_add(page_tokens(&page));
    store.apply(&page, None).expect("initial delta observation");
    store
}

fn deliver_delta(
    store: &mut ObservationStore,
    previous: &Projection,
    next: &Projection,
    generation: u64,
    delivery: &mut LazyMetrics,
) {
    let to = ObservationId::new(store.observation_id().get().saturating_add(1));
    let patch = diff(previous, next, store.observation_id(), to);
    let patch_tokens = estimate_tokens(&serde_json::to_string(&patch).unwrap_or_default());
    let checkpoint_tokens = std::cell::Cell::new(0_u64);
    let applied = store.apply_verified(
        &patch,
        next,
        Timestamp::from_millis(generation),
        |observation| {
            let page = full_page(next, observation, generation);
            checkpoint_tokens.set(page_tokens(&page));
            page
        },
    );
    match applied {
        Ok(VerifiedApply::Patch { .. }) => {
            delivery.patches = delivery.patches.saturating_add(1);
            delivery.tokens = delivery.tokens.saturating_add(patch_tokens);
        }
        Ok(VerifiedApply::Replay { .. }) => {}
        Ok(VerifiedApply::Checkpoint { reason, .. }) => {
            delivery.checkpoints = delivery.checkpoints.saturating_add(1);
            delivery.resyncs = delivery.resyncs.saturating_add(1);
            delivery.reads = delivery.reads.saturating_add(1);
            delivery.tokens = delivery.tokens.saturating_add(checkpoint_tokens.get());
            match reason {
                CheckpointReason::Desync => {
                    delivery.desyncs = delivery.desyncs.saturating_add(1);
                    delivery.tokens = delivery.tokens.saturating_add(patch_tokens);
                }
                CheckpointReason::BaseLost
                | CheckpointReason::CompetingUpdate
                | CheckpointReason::SequenceGap
                | CheckpointReason::StaleState
                | CheckpointReason::IncompleteScope => {
                    delivery.failed_patch_bases = delivery.failed_patch_bases.saturating_add(1);
                }
                CheckpointReason::LeaseExpired => {}
            }
        }
        Err(_) => {
            delivery.resyncs = delivery.resyncs.saturating_add(1);
            delivery.checkpoints = delivery.checkpoints.saturating_add(1);
            *store = initial_delta_store(next, generation, delivery);
        }
    }
}

fn select_action_ids(
    mode: ObserveMode,
    projection: &Projection,
    context: &ReadContext,
    step: &Step,
    budget: Option<u64>,
) -> Result<(Vec<ActionId>, LazyMetrics, Vec<RecordedRead>), ReadError> {
    let direct = matching_actions(projection, step)
        .into_iter()
        .map(|action| action.id)
        .collect::<Vec<_>>();
    let mut session = LazySession::new(
        projection.clone(),
        context.clone(),
        read_binding(projection),
        mode,
    );
    let mut reads = Vec::new();
    let mut delivered = std::collections::BTreeSet::new();
    if mode.uses_lazy() {
        let overview = session.overview(budget)?;
        reads.push(recorded_read(
            context,
            "overview",
            "{}".to_owned(),
            &overview.page,
        ));
        for region in overview.catalog {
            let page = session.expand_region(region, budget)?;
            reads.push(recorded_read(
                context,
                "expand_region",
                format!("{region:?}"),
                &page.page,
            ));
            collect_entities(&page.page, &mut delivered);
        }
    } else if mode.uses_delta() {
        let predicate = Predicate::And {
            predicates: vec![
                Predicate::Role {
                    value: step.role.clone(),
                },
                Predicate::NameContains {
                    value: step.name.clone(),
                },
            ],
        };
        let (result, page) = session.query(&predicate, budget, None)?;
        reads.push(recorded_read(
            context,
            "query",
            predicate.describe(),
            &page.page,
        ));
        delivered.extend(result.definite_matches.iter().copied());
        collect_entities(&page.page, &mut delivered);
        if result.definite_matches.is_empty() {
            let page = session.full(budget)?;
            reads.push(recorded_read(context, "full", "{}".to_owned(), &page.page));
            collect_entities(&page.page, &mut delivered);
        }
    } else {
        let page = session.full(budget)?;
        reads.push(recorded_read(context, "full", "{}".to_owned(), &page.page));
        collect_entities(&page.page, &mut delivered);
    }
    let selected = direct
        .into_iter()
        .filter(|id| {
            projection
                .action(*id)
                .is_some_and(|action| delivered.contains(&action.entity))
        })
        .collect();
    Ok((selected, session.metrics().clone(), reads))
}

fn recorded_read(
    context: &ReadContext,
    operation: &str,
    request: String,
    page: &state_core::api::ReadPage,
) -> RecordedRead {
    RecordedRead {
        at: Timestamp::from_millis(context.observation_id.get()),
        state_id: context.state_id,
        observation_id: page.envelope.observation_id,
        operation: operation.to_owned(),
        request,
        response: serde_json::to_string(page).unwrap_or_default(),
    }
}

fn record_delta_observation(recorder: &mut TraceRecorder, store: &ObservationStore) {
    recorder.observation(RecordedObservation {
        observation_id: store.observation_id(),
        state_id: store.state_id(),
        sequence: store.sequence(),
        payload: serde_json::to_string(store.records()).unwrap_or_default(),
    });
}

fn collect_entities(
    page: &state_core::api::ReadPage,
    entities: &mut std::collections::BTreeSet<state_core::projection::EntityId>,
) {
    for record in &page.records {
        if let Some(raw) = record.id.strip_prefix("entity:")
            && let Ok(value) = raw.parse::<u32>()
        {
            entities.insert(state_core::projection::EntityId::new(value));
        }
    }
}

fn read_context(state: &CanonicalState, projection: &Projection, generation: u64) -> ReadContext {
    let scope = ScopeId::from("page");
    let status = state.scopes().get(&scope);
    ReadContext {
        state_id: projection.state_id,
        observation_id: ObservationId::new(generation),
        scope,
        coverage: status.map_or(
            Coverage::Unobserved,
            state_core::coverage::ScopeStatus::coverage,
        ),
        freshness: status.map_or(
            Freshness::Unknown,
            state_core::coverage::ScopeStatus::freshness,
        ),
        projection: projection.algorithm.clone(),
    }
}

fn read_binding(projection: &Projection) -> ReadBinding {
    ReadBinding {
        state_id: projection.state_id,
        scope: ScopeId::from("page"),
        projection: projection.algorithm.clone(),
        query: "none".to_owned(),
        order: "business".to_owned(),
    }
}

fn navigate_and_wait(
    adapter: &mut dyn BrowserAdapter,
    target: TargetId,
    url: &str,
) -> Result<(), Failure> {
    adapter
        .navigate(target, url)
        .map_err(|error| adapter_failure(&error))?;
    let outcome = adapter
        .wait(&WaitPredicate::NavigationComplete { target })
        .map_err(|error| adapter_failure(&error))?;
    if outcome.satisfied {
        Ok(())
    } else {
        Err(Failure::NavigationTimeout)
    }
}

#[allow(clippy::needless_pass_by_value)]
fn observe_state(
    adapter: &mut dyn BrowserAdapter,
    session: &mut CaptureSession,
    recorder: &mut TraceRecorder,
    states: &mut usize,
) -> Result<Observed, Failure> {
    let observed = session.observe(adapter).map_err(session_failure)?;
    *states = states.saturating_add(1);
    let state_id = observed.state.id();
    recorder.capture_retried(
        session.generation(),
        observed.capture.clone(),
        state_id,
        u32::try_from(observed.attempts).unwrap_or(u32::MAX),
    );
    recorder.agent_event(AgentEvent::StateTransition {
        at: Timestamp::from_millis(session.generation()),
        from: None,
        to: state_id,
        reason: "capture".to_owned(),
    });
    Ok(observed)
}

fn session_failure(error: SessionError) -> Failure {
    match error {
        SessionError::Adapter(error) => adapter_failure(&error),
        SessionError::Build(error) => Failure::Build {
            detail: error.to_string(),
        },
        SessionError::DirtyAfterRefresh { scopes, .. } => Failure::DirtyCapture { scopes },
    }
}

fn adapter_failure(error: &adapter_api::AdapterError) -> Failure {
    Failure::Adapter {
        detail: error.to_string(),
    }
}

fn adapter_error(error: adapter_api::AdapterError) -> RunError {
    RunError::Adapter(error)
}

fn matching_actions<'a>(projection: &'a Projection, step: &Step) -> Vec<&'a ProjectedAction> {
    let role = step.role.to_ascii_lowercase();
    let name = step.name.trim();
    projection
        .actions
        .iter()
        .filter(|action| {
            action.role.eq_ignore_ascii_case(&role)
                && action.name.trim() == name
                && action_matches(action.kind, &step.action)
        })
        .collect()
}

fn action_matches(kind: ProjectionActionKind, step: &StepAction) -> bool {
    match step {
        StepAction::Click => kind == ProjectionActionKind::Click,
        StepAction::Fill { .. } | StepAction::Press { .. } => kind == ProjectionActionKind::Fill,
        StepAction::Select { .. } => kind == ProjectionActionKind::Select,
    }
}

/// A compact summary suitable for a report file.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct ReportSummary {
    /// Task id.
    pub task_id: String,
    /// Whether the task succeeded.
    pub success: bool,
    /// Failure category name.
    pub failure: Option<String>,
    /// Number of states.
    pub states: usize,
    /// Number of actions dispatched.
    pub actions_sent: usize,
}

impl RunReport {
    /// A summary that omits captures and event payloads.
    #[must_use]
    pub fn summary(&self) -> ReportSummary {
        ReportSummary {
            task_id: self.task_id.clone(),
            success: self.success,
            failure: self.failure.as_ref().map(failure_name),
            states: self.states,
            actions_sent: self.actions_sent,
        }
    }
}

fn failure_name(failure: &Failure) -> String {
    match failure {
        Failure::NoPageTarget => "no_page_target".to_owned(),
        Failure::NavigationTimeout => "navigation_timeout".to_owned(),
        Failure::DirtyCapture { .. } => "dirty_capture".to_owned(),
        Failure::Build { .. } => "build".to_owned(),
        Failure::ActionMissing { .. } => "action_missing".to_owned(),
        Failure::ActionAmbiguous { .. } => "action_ambiguous".to_owned(),
        Failure::ActionRejected { .. } => "action_rejected".to_owned(),
        Failure::DispatchUnconfirmed { .. } => "dispatch_unconfirmed".to_owned(),
        Failure::OracleFailed { .. } => "oracle_failed".to_owned(),
        Failure::ResetFailed => "reset_failed".to_owned(),
        Failure::Adapter { .. } => "adapter".to_owned(),
        Failure::Read { .. } => "read".to_owned(),
    }
}

/// Ensures a report never exposes oracle text in the agent view.
#[must_use]
pub fn oracle_is_isolated(report: &RunReport) -> bool {
    let view = serde_json::to_string(&report.trace.agent_view()).unwrap_or_default();
    !view.contains("oracle") && !view.contains("dataset.done")
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use adapter_api::mock::MockAdapter;
    use adapter_api::{TargetInfo, TargetValidation, ValidatedMaterial};
    use state_core::capture::{
        AxNodeCapture, DocumentCapture, DomNodeCapture, NodeType, PageCapture, Rect,
    };
    use state_core::coverage::{Consistency, Coverage, ScopeId};
    use state_core::ids::{DocumentEpoch, FrameId};

    use super::*;
    use crate::bundle::StepAction;
    use state_engine::task::TaskSpec;

    fn capture() -> PageCapture {
        PageCapture {
            connection_epoch: ConnectionEpoch::new(1),
            captured_from: Timestamp::from_millis(1),
            captured_to: Timestamp::from_millis(2),
            consistency: Consistency::BestEffort,
            documents: vec![DocumentCapture {
                base_url: None,
                target: TargetId::new(1),
                frame: FrameId::new(1),
                document_epoch: DocumentEpoch::new(1),
                url: "data:text/html,fixture".to_owned(),
                title: "Orders".to_owned(),
                nodes: vec![
                    DomNodeCapture {
                        backend_node_id: 1,
                        parent: None,
                        node_type: NodeType::Document,
                        node_name: "#document".to_owned(),
                        node_value: None,
                        current_value: None,
                        selected_option: None,
                        attributes: BTreeMap::new(),
                        ax_node_id: None,
                        layout: None,
                        computed_style: BTreeMap::new(),
                        click_listener: None,
                    },
                    DomNodeCapture {
                        backend_node_id: 2,
                        parent: Some(0),
                        node_type: NodeType::Element,
                        node_name: "BUTTON".to_owned(),
                        node_value: None,
                        current_value: None,
                        selected_option: None,
                        attributes: [("aria-label".to_owned(), "Approve".to_owned())]
                            .into_iter()
                            .collect(),
                        ax_node_id: Some("ax-1".to_owned()),
                        layout: Some(Rect {
                            x: 10.0,
                            y: 10.0,
                            width: 80.0,
                            height: 30.0,
                        }),
                        computed_style: BTreeMap::new(),
                        click_listener: None,
                    },
                ],
            }],
            ax_nodes: vec![AxNodeCapture {
                target: None,
                frame: None,
                ax_id: "ax-1".to_owned(),
                parent_id: None,
                ignored: false,
                role: Some("button".to_owned()),
                name: Some("Approve".to_owned()),
                description: None,
                backend_node_id: Some(2),
                properties: BTreeMap::new(),
            }],
            scopes: [(ScopeId::from("page"), Coverage::CompleteInScope)]
                .into_iter()
                .collect(),
            evidence: BTreeMap::default(),
            issues: Vec::new(),
        }
    }

    fn scenario() -> Scenario {
        Scenario {
            spec: TaskSpec {
                id: "stage1-orders".to_owned(),
                goal: "Approve order 1042".to_owned(),
                setup: state_engine::task::SetupSpec {
                    initial_state_ref: "initial.html".to_owned(),
                },
                reset: state_engine::task::ResetSpec {
                    procedure_ref: "navigate-to-initial".to_owned(),
                    verification_ref: "reset.js".to_owned(),
                },
                success_oracle: state_engine::task::OracleSpec {
                    kind: state_engine::task::OracleKind::Assertion,
                    checks_ref: "oracle.js".to_owned(),
                },
                constraints: state_engine::task::Constraints {
                    allowed_actions_ref: "steps.json".to_owned(),
                    time_limit_s: 120,
                    token_budget: 20_000,
                    action_limit: 12,
                },
                evaluation: state_engine::task::EvaluationSpec {
                    required_facts_ref: None,
                    external_failure_rules_ref: None,
                },
            },
            initial_url: "data:text/html,fixture".to_owned(),
            steps: vec![Step {
                role: "button".to_owned(),
                name: "Approve".to_owned(),
                action: StepAction::Click,
            }],
            oracle: "document.body.dataset.done === '1'".to_owned(),
            reset_check: "document.body.dataset.done !== '1'".to_owned(),
            directory: std::path::PathBuf::from("."),
            live: None,
        }
    }

    fn adapter() -> MockAdapter {
        let node = state_core::ids::NodeRef::new(
            TargetId::new(1),
            FrameId::new(1),
            DocumentEpoch::new(1),
            2,
        );
        let mut adapter = MockAdapter::new()
            .with_target(TargetInfo {
                target: TargetId::new(1),
                kind: TargetKind::Page,
                url: "data:text/html,fixture".to_owned(),
                title: "Orders".to_owned(),
            })
            .with_capture(capture());
        for _ in 0..4 {
            adapter.push_wait(adapter_api::WaitOutcome {
                satisfied: true,
                timed_out: false,
                last_value: Some("true".to_owned()),
            });
        }
        adapter.push_validation(TargetValidation {
            material: ValidatedMaterial::default(),
            exists: true,
            route_matches: true,
            attached: true,
            hit: Some(node),
            checked_at: Timestamp::from_millis(3),
        });
        adapter
    }

    #[test]
    fn scripted_run_reaches_oracle_and_isolates_it() {
        let scenario = scenario();
        let mut adapter = adapter();
        let mut executor = Executor::new();
        let report = run(
            &mut adapter,
            &scenario,
            ConnectionEpoch::new(1),
            &mut executor,
        )
        .expect("run");

        assert!(report.success, "{report:?}");
        assert_eq!(report.actions_sent, 1);
        assert_eq!(adapter.navigations().len(), 2);
        let agent_view =
            serde_json::to_string(&report.trace.agent_view()).expect("serialize agent view");
        assert!(!agent_view.contains("dataset.done"));
        assert!(!agent_view.contains("oracle"));
        assert!(oracle_is_isolated(&report));
    }

    #[test]
    fn observation_modes_deliver_the_same_task() {
        for mode in [
            ObserveMode::O0Full,
            ObserveMode::O1Reduced,
            ObserveMode::O2Entities,
            ObserveMode::O3Delta,
            ObserveMode::O4Lazy,
        ] {
            let scenario = scenario();
            let mut adapter = adapter();
            let mut executor = Executor::new();
            let report = run_with_config(
                &mut adapter,
                &scenario,
                ConnectionEpoch::new(1),
                &mut executor,
                RunConfig { mode, budget: None },
            )
            .expect("run");

            assert!(report.success, "{mode:?}: {report:?}");
            assert_eq!(report.mode, mode);
            assert_eq!(report.actions_sent, 1);
            match mode {
                ObserveMode::O0Full | ObserveMode::O1Reduced | ObserveMode::O2Entities => {
                    assert!(report.delivery.reads >= 1, "{mode:?}");
                    assert!(report.delivery.full_fallbacks >= 1, "{mode:?}");
                    assert!(report.delivery.tokens > 0, "{mode:?}");
                }
                ObserveMode::O3Delta => {
                    assert!(report.delivery.queries >= 1);
                    assert!(report.delivery.patches >= 1);
                    assert_eq!(report.delivery.desyncs, 0);
                    assert_eq!(report.delivery.checkpoints, 0);
                    assert!(report.delivery.tokens > 0);
                }
                ObserveMode::O4Lazy => {
                    assert!(report.delivery.expansions >= 1);
                    assert!(report.delivery.patches >= 1);
                    assert!(report.delivery.tokens > 0);
                }
            }
        }
    }

    #[test]
    fn delta_and_query_runs_are_comparable_without_desync() {
        let scenario = scenario();
        let run_mode = |mode| {
            let mut adapter = adapter();
            let mut executor = Executor::new();
            run_with_config(
                &mut adapter,
                &scenario,
                ConnectionEpoch::new(1),
                &mut executor,
                RunConfig { mode, budget: None },
            )
            .expect("run")
        };
        let baseline = run_mode(ObserveMode::O2Entities);
        let delta = run_mode(ObserveMode::O3Delta);
        assert!(baseline.success && delta.success);
        assert_eq!(delta.delivery.desyncs, 0);
        assert_eq!(delta.delivery.failed_patch_bases, 0);
        assert_ne!(delta.trace.observations.len(), 0);
        assert_ne!(delta.trace.reads.len(), 0);
        assert!(delta.trace.replay_captures().is_ok());
        let report = crate::delta::compare(
            &[crate::delta::RunCost::from(&baseline)],
            &[crate::delta::RunCost::from(&delta)],
        );
        assert_eq!(report.n, 1);
        assert_eq!(report.pairs[0].success_delta, 0);
        assert!(matches!(
            report.outcome,
            crate::delta::HypothesisOutcome::Supported
                | crate::delta::HypothesisOutcome::NoAdvantage
        ));
    }

    #[test]
    fn missing_action_is_a_visible_failure_category() {
        let mut scenario = scenario();
        scenario.steps[0].name = "Delete".to_owned();
        let mut adapter = adapter();
        let mut executor = Executor::new();
        let report = run(
            &mut adapter,
            &scenario,
            ConnectionEpoch::new(1),
            &mut executor,
        )
        .expect("run");
        assert!(!report.success);
        assert!(matches!(
            report.failure,
            Some(Failure::ActionMissing { .. })
        ));
        assert_eq!(report.summary().failure.as_deref(), Some("action_missing"));
    }
}
