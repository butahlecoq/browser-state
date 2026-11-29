//! Stage 1 exit check: one task end to end through the real CDP adapter.
//!
//! The test skips cleanly when Chromium is unavailable. It uses a local
//! `data:` fixture and never reaches the network.

use std::path::{Path, PathBuf};

use adapter_cdp::CdpAdapter;
use state_core::ids::ConnectionEpoch;
use state_engine::action::Executor;
use state_eval::bundle::Scenario;
use state_eval::lazy::ObserveMode;
use state_eval::replay;
use state_eval::runner::{RunConfig, run, run_with_config};

const CHROMIUM: &str = "/usr/bin/chromium";

#[test]
fn stage1_orders_task_runs_end_to_end() {
    if !Path::new(CHROMIUM).exists() {
        eprintln!("skipping stage1_orders_task_runs_end_to_end: {CHROMIUM} is not installed");
        return;
    }

    let directory = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("tasks")
        .join("stage1-orders");
    let scenario = Scenario::load(&directory).expect("stage1-orders bundle");

    let mut adapter = CdpAdapter::launch().expect("launch Chromium");
    let mut executor = Executor::new();
    let report = run(
        &mut adapter,
        &scenario,
        ConnectionEpoch::new(1),
        &mut executor,
    )
    .expect("run stage 1 task");

    assert!(report.success, "{report:#?}");
    assert_eq!(report.actions_sent, 1);
    assert!(report.states >= 2);
    assert!(!report.oracle_visible_to_agent);
    let agent = serde_json::to_string(&report.trace.agent_view()).expect("agent view");
    assert!(!agent.contains("data-status"));
    assert!(!agent.contains("Approved"));
    report
        .trace
        .replay_captures()
        .expect("recorded captures replay with the same epochs and invalidations");

    let cases = replay::cases_from_trace(
        &report.trace,
        &[state_core::query::Predicate::Role {
            value: "button".to_owned(),
        }],
    );
    let comparison = replay::replay(&cases, ConnectionEpoch::new(1));
    assert!(comparison.equivalent, "replayed backends agree");
    assert_eq!(comparison.n, cases.len());
}

#[test]
fn stage1_orders_task_runs_with_delta_delivery() {
    if !Path::new(CHROMIUM).exists() {
        eprintln!(
            "skipping stage1_orders_task_runs_with_delta_delivery: {CHROMIUM} is not installed"
        );
        return;
    }

    let directory = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("tasks")
        .join("stage1-orders");
    let scenario = Scenario::load(&directory).expect("stage1-orders bundle");
    let mut adapter = CdpAdapter::launch().expect("launch Chromium");
    let mut executor = Executor::new();
    let report = run_with_config(
        &mut adapter,
        &scenario,
        ConnectionEpoch::new(1),
        &mut executor,
        RunConfig {
            mode: ObserveMode::O3Delta,
            budget: None,
        },
    )
    .expect("run stage 1 task with deltas");

    assert!(report.success, "{report:#?}");
    assert_eq!(report.delivery.desyncs, 0);
    assert_eq!(report.delivery.failed_patch_bases, 0);
    assert!(report.delivery.patches >= 1);
}
