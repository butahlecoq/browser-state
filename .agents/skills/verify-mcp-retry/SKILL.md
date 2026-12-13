---
name: verify-mcp-retry
description: Check bounded browser-state MCP retry safety after changes to state_act, state_act_batch, state pinning, capture failure handling, request identity, or the executor journal.
---

# Verify MCP retries

On one pinned state, an identical fill may reach the adapter at most once,
even if the reply is lost and the caller changes between single and batch.
Sending it twice can repeat a page side effect.

## Run

From the repo root:

```bash
.agents/skills/verify-mcp-retry/check
```

Use the repo's Rust stable toolchain and committed `Cargo.lock`. Reference
run: rustc 1.100.1 (20ddd0171), Cargo test profile. The helper prints the
compiler version. Require exit 0 and `checked 4608 bounded MCP retry schedules`.
The same test runs under `cargo test --workspace`. No browser or JDK needed.

## What is exhausted

`crates/harness/tests/mcp/retry.rs` enumerates **16 × 16 × 3² × 2** schedules
through `ToolServer::handle`. Each starts with a fresh session and one
snapshot. Both calls reference that snapshot, not an automatically refreshed one.

- Each call is a single fill, a one-item batch or an ordered two-field batch.
  Two distinct fields, values A/B, no duplicate field inside a batch.
- The first call has two reply slots: acknowledged, sent without acknowledgement,
  or timeout after possible send. Unused slots repeat equivalent traces.
  Its final capture succeeds or times out. New retry sends are acknowledged.
- The probe records target and value at `BrowserAdapter::dispatch` **before**
  returning any error. The oracle compares ordered attempts, not request IDs.
  After successful capture the stale retry must fail. After failure only
  previously unsent fills may dispatch, up to the first journaled unknown;
  that item stops the batch. A changed value is distinct.

This is finite exhaustive execution of Rust with a deterministic adapter,
not an unbounded proof. Validation succeeds, the page is static and calls
are sequential. Excludes real DOM effects, transport timing, process restarts,
more calls, keyboard aliases, other operations and cross-state intent.

## Diagnose and maintain

Read `Trace` left to right: first call, retry, reply slots, capture failure.
`left` is observed adapter traffic, `right` is allowed traffic. Example:
Destination=A times out, capture fails, the same fill returns as a batch.
A second Destination=A in the log means a duplicate send even if its status
looks correct. A missing new value can mean two distinct requests collided.

Check fixture node IDs and values against the captured snapshot first.
Confirm the timeout occurs at dispatch, not validation, and the same state
is requested twice. If those assumptions hold, preserve the counterexample
as a finding; do not relax the oracle. If the fixture or protocol intentionally
changed, update its mapping, domain, count and oracle against the documented
contract. Run the check, then bypass the journal lookup in `execute_prepared`
in a disposable checkout, require a duplicate-send failure, undo that edit
and require a clean pass.

## Coverage and sync

Last checked against `c50eb32fc0095394c87fa960e9fbd41d1453ecf3`. Compare the
working tree with that commit for these paths:

- `crates/harness/src/mcp.rs`: `call_tool`, `state_act`, `state_act_batch`.
- `crates/harness/src/session.rs`: `ActionTransaction::{pin,execute}`,
  `request_id`, `act_with_delta`, `act_batch`, `capture_page`.
- `crates/harness/src/scope.rs`: `ObservationLedger::commit`.
- `crates/engine/src/action.rs`: `prepare_action`, `Executor::{execute_prepared,journaled,execute_checked}`.
- `crates/adapter-api/src/mock.rs`: `capture`, `validate`, `dispatch`;
  `crates/harness/tests/mcp.rs`: `two_field_capture`, `call`, `queue_validation`.

Inspect changes to these functions and the checker itself. Advance the sync
commit only after confirming the domain, transition order and observation
points still describe that revision and rerunning the positive and negative checks.
