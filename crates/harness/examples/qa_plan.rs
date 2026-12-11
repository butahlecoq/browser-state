//! Run a known QA plan through the harness, without a model.
//!
//! This is intentionally a harness feature, not an MCP tool: the browser MCP
//! exposes primitives (`state_find`, `state_act`), while a whole-scenario plan
//! is orchestration.
//!
//! Usage:
//!   cargo run --release -p state-harness --example `qa_plan` -- plan.json
//!
//! Set `BROWSER_STATE_CDP_URL` to attach to an existing browser, otherwise a
//! local Chromium is launched.

use std::fs;
use std::process::ExitCode;

use adapter_cdp::CdpAdapter;
use adapter_cdp::cdp::CDP_URL_ENV;
use state_core::ids::ConnectionEpoch;
use state_harness::session::{BrowserSession, PlanStep};

fn main() -> Result<ExitCode, Box<dyn std::error::Error>> {
    let path = std::env::args()
        .nth(1)
        .ok_or("usage: qa_plan <plan.json>")?;
    let value: serde_json::Value = serde_json::from_str(&fs::read_to_string(path)?)?;
    let plan = value.get("plan").cloned().unwrap_or(value);
    let steps: Vec<PlanStep> = serde_json::from_value(plan)?;

    let adapter = match std::env::var(CDP_URL_ENV) {
        Ok(url) => CdpAdapter::connect(&url)?,
        Err(_) => CdpAdapter::launch()?,
    };
    let mut session = BrowserSession::new(Box::new(adapter), ConnectionEpoch::new(1));
    let run = session.run_plan(&steps);
    println!("{}", serde_json::to_string_pretty(&run)?);
    Ok(if run.completed == run.total {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    })
}
