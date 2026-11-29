//! Checks the checked-in Stage 1 task bundle stays internally consistent.

use std::path::PathBuf;

use state_eval::bundle::Scenario;

#[test]
fn stage1_orders_bundle_loads() {
    let directory = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("tasks")
        .join("stage1-orders");
    let scenario = Scenario::load(&directory).expect("stage1-orders bundle");

    assert_eq!(scenario.spec.id, "stage1-orders");
    assert!(scenario.initial_url.starts_with("data:text/html"));
    assert_eq!(scenario.steps.len(), 1);
    assert_eq!(scenario.steps[0].name, "Approve order 1042");
    assert!(scenario.oracle.contains("data-status"));
    assert!(scenario.spec.validate().is_ok());

    // The agent-facing spec must not contain the oracle text.
    let spec = serde_json::to_string(&scenario.spec).expect("serialize");
    assert!(!spec.contains("data-status"));
    assert!(!spec.contains("data-done"));
}
