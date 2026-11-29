//! Scripted O0-O4 runs used for the Stage 5 results report.
//!
//! This is not a model comparison. It records the same task through every
//! delivery mode so the report can show costs and mark H4-H7 as insufficient.

use std::path::{Path, PathBuf};

use adapter_cdp::CdpAdapter;
use state_core::ids::ConnectionEpoch;
use state_engine::action::Executor;
use state_eval::bundle::Scenario;
use state_eval::lazy::ObserveMode;
use state_eval::results::{TaskOutcome, hypotheses, summarize};
use state_eval::runner::{RunConfig, run_with_config};

const CHROMIUM: &str = "/usr/bin/chromium";

#[test]
fn scripted_stage1_runs_across_all_modes() {
    if !Path::new(CHROMIUM).exists() {
        eprintln!("skipping scripted_stage1_runs_across_all_modes: {CHROMIUM} is missing");
        return;
    }
    let directory = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("tasks")
        .join("stage1-orders");
    let scenario = Scenario::load(&directory).expect("stage1-orders bundle");
    let mut outcomes = Vec::new();
    for mode in [
        ObserveMode::O0Full,
        ObserveMode::O1OverviewExpand,
        ObserveMode::O2EntityQuery,
        ObserveMode::O3Delta,
        ObserveMode::O4DeltaLazy,
    ] {
        let mut adapter = CdpAdapter::launch().expect("launch Chromium");
        let mut executor = Executor::new();
        let report = run_with_config(
            &mut adapter,
            &scenario,
            ConnectionEpoch::new(1),
            &mut executor,
            RunConfig { mode, budget: None },
        )
        .expect("run");
        assert!(report.success, "{mode:?}: {report:#?}");
        outcomes.push(TaskOutcome::from_report(&report));
    }
    let modes = summarize(&outcomes);
    let verdicts = hypotheses(&outcomes, false);
    eprintln!(
        "{}",
        serde_json::to_string_pretty(&(&outcomes, &modes, &verdicts)).expect("report")
    );
    assert_eq!(modes.len(), 5);
    assert!(verdicts.iter().all(|verdict| verdict.n == 5));
}
