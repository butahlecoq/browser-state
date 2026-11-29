//! Stage 1 exit check: one task end to end through the real CDP adapter.
//!
//! The test skips cleanly when Chromium is unavailable. It uses a local
//! `data:` fixture and never reaches the network.

use std::path::{Path, PathBuf};

use adapter_cdp::CdpAdapter;
use state_core::ids::ConnectionEpoch;
use state_engine::action::Executor;
use state_eval::bundle::Scenario;
use state_eval::runner::run;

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
}
