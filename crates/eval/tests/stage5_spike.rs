//! Evidence for the post-v0.1 capture/base-delta spike.
//!
//! It runs one real task, replays its recorded captures through all backends,
//! and prints the measured capture and rebuild costs. It does not change the
//! default path.

use std::path::{Path, PathBuf};

use adapter_cdp::CdpAdapter;
use state_core::ids::ConnectionEpoch;
use state_engine::action::Executor;
use state_eval::bundle::Scenario;
use state_eval::replay;
use state_eval::runner::run;

const CHROMIUM: &str = "/usr/bin/chromium";

#[test]
fn record_capture_and_rebuild_cost_for_the_spike() {
    if !Path::new(CHROMIUM).exists() {
        eprintln!("skipping record_capture_and_rebuild_cost_for_the_spike: {CHROMIUM} is missing");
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
    .expect("run");
    assert!(report.success);

    let cases = replay::cases_from_trace(&report.trace, &[]);
    let comparison = replay::replay(&cases, ConnectionEpoch::new(1));
    assert!(comparison.equivalent);
    let totals = &comparison.totals;
    let summary = serde_json::json!({
        "captures": cases.len(),
        "states": comparison.n,
        "totals": totals,
        "hardware_counters": comparison.hardware_counters,
    });
    eprintln!(
        "{}",
        serde_json::to_string_pretty(&summary).expect("summary")
    );
    assert!(totals.iter().all(|total| total.states == cases.len()));
}
