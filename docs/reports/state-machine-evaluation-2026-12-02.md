# State-machine evaluation for lifecycle orchestration

- Date: 2026-12-02
- Issue: [#62](https://github.com/butahlecoq/browser-state/issues/62)
- Baseline commit: `aab79c4` (`S6.29: extract CaptureSession's event drain`)
- Toolchain: `rustc 1.100.1`, `cargo 1.100.1`, workspace MSRV `1.85`
- Scope: investigation and decision; no state-machine dependency was adopted.

## Executive summary

The repository does not contain the authentication, user-profile, task
decomposition, or LLM tool-loop services named in the assignment. It is a
synchronous browser-state engine: adapter → builder → canonical state →
projection → bounded delivery → executor, plus a small MCP bridge and an eval
harness. The only external agent is an `opencode` child process.

The important lifecycle axes are already represented by enums and typed
outcomes (`ScopeHealth`, `DispatchStatus`, `EffectStatus`, `ApplyOutcome`,
`VerifiedApply`, `ObservedState`). The remaining problems are integration
bugs and missing policy, not missing transition machinery. A state-machine
crate would add a second vocabulary without removing those bugs.

**Recommendation: REFACTOR WITHOUT STATE MACHINES.** Keep the existing
architecture. Do not add `statig`, `state-machines`, `smlang`, or typestate.
The investigation produced two verified bugs, filed as [#63](https://github.com/butahlecoq/browser-state/issues/63)
and [#64](https://github.com/butahlecoq/browser-state/issues/64); those fixes
are the useful next step. No draft PR exists because adoption was rejected.

## What the codebase actually is

| Area | Reality | Consequence for this evaluation |
|---|---|---|
| Agent runtime | `crates/eval/src/agent.rs` spawns one blocking `opencode` process per turn | No async agent loop, no future cancellation, no tool-call state machine in Rust |
| Browser automation | `adapter-cdp` uses blocking `tungstenite` and `std::thread` | No tokio, `CancellationToken`, `TaskTracker`, or async state-machine execution |
| Auth / profiles | No auth service or user-profile store; cookie seed and persistent profile are adapter launch options | The assignment's auth/session-recovery candidates do not exist here |
| Task planning | `TaskSpec` is validation and references only; live tasks are operator bundles | No planner/subtask graph to model |
| State ownership | `CaptureSession`/`ResyncCoordinator`, `ObservationStore`, `Executor`, `BrowserSession`, `CdpAdapter` | These are the only meaningful lifecycle owners |
| Delivery | `BrowserSession` and eval use different observation owners | Integration gap, but not a transition-legality problem |

The workspace has no `async fn`, no `.await`, and no tokio dependency. That makes
the async/cancellation half of the assignment inapplicable to the current code.
The real concurrency is a single blocking MCP loop and adapter events arriving
during blocking CDP calls.

## Baseline

Run before any change, at `aab79c4`:

| Command | Result |
|---|---|
| `cargo fmt --all --check` | pass (0.8 s) |
| `cargo check --workspace` | pass (1.6 s) |
| `cargo clippy --workspace --all-targets -- -D warnings` | pass (0.2 s) |
| `cargo test --workspace` | pass, 26 suites, 316 tests, 0 failed (17.8 s) |
| `cargo build --workspace --release` | pass (29.5 s) |

No warnings, no ignored failures. Timings are warm-cache and environment
specific; they are recorded only as a relative baseline.

Manual size and branch counts (not cyclomatic complexity; no automated tool is
installed):

| File | Lines | State-ish tokens (`bool`, `Option<`, `enum`, `match`, `if`, retry/checkpoint) |
|---|---:|---:|
| `engine/src/session.rs` | 446 | 30 |
| `engine/src/resync.rs` | 642 | 35 |
| `engine/src/action.rs` | 1605 | — |
| `adapter-cdp/src/adapter.rs` | 2194 | 184 |
| `harness/src/session.rs` | 789 | 36 |
| `eval/src/live.rs` | 1046 | 67 |
| `eval/src/runner.rs` | 1215 | — |
| `state-core/src/observation.rs` | 757 | — |
| `state-core/src/patch.rs` | 954 | — |

## Lifecycle owners and evidence

### CaptureSession / ResyncCoordinator

`CaptureSession::observe_with` is an implicit state machine:
`drain-before → capture → drain-after → accept → retry-or-finish`, with a
bounded attempt count and `Strict`/`BestEffort` policy. The transition logic is
small and already tested; #59 removed its duplicated drain.

`ResyncCoordinator` already uses explicit `ScopeHealth::{Current, Dirty,
Unknown}` and typed `ResyncTrigger`s. The problem is not missing state
representation; it is that `observe` ignores the state's freshness.

**Verified bug.** `CaptureSession` calls `coordinator.observe(&outcome.state)`
before checking `requires_retry` (`engine/src/session.rs`). `observe` marks every
scope in the accepted state `Current` (`engine/src/resync.rs`). A
`BestEffort` capture with a dirty scope therefore becomes `Current` in the
coordinator while the same scope remains dirty in `ScopeStatus`. This violates
the "no false freshness" invariant.

I added a temporary test that captures a persistently dirty page with
`observe_best_effort` and asserts the page scope is not current. It failed:

```text
a dirty best-effort scope must not become current
```

The test was removed after recording the result. Follow-up: #63.

### ObservationStore / VerifiedApply

This is the strongest existing state model. `ApplyOutcome`, `VerifiedApply`,
`CheckpointReason`, lease state, and patch base/sequence checks are explicit and
covered by tests. `apply_verified` already owns replay, desync, and checkpoint
fallback. A state-machine crate would duplicate these enums.

Two residual concerns are transactional, not transition-shaped:
`apply_checkpoint` clears the held view before a fallible `apply`, and
`restore` resets the lease configuration. Both are better fixed with a
transactional apply, not a statechart.

### Executor

The executor already separates `DispatchStatus` and `EffectStatus`, journals
unknown outcomes, and never blind-retries a side effect. The remaining risk is
journal scope: the journal is keyed only by `request_id`, and eval request ids
are task+step. Reusing an `Executor` across runs with reset state ids can replay
an old outcome. That is an ownership/keying bug, not a missing state machine.

### BrowserSession

`BrowserSession` has `state`, `projection`, `target`, `last_context`,
`last_binding`, and `last_dirty` as separate fields. `ObservedState` pins
`state_id`/`observation_id`, and both renderers reject a stale handle. The
Options can theoretically disagree, but they are written together in
`observe_state` and checked on use. A typestate could make `act` require a ready
session at compile time, but it would add generic state parameters to an API
that already returns typed errors and is used by a synchronous bridge.

### CdpAdapter

The adapter has the most implicit lifecycle: per-target `present`/`session`/
`accessibility_enabled`, per-frame `detached`/`epoch`, `disconnected_pending`,
and an event queue overflow flag. It also has no reconnect: a disconnect emits
one event and the socket is never rebuilt; the connection epoch is fixed at 1.
This is the best future candidate for an explicit state machine, but only after
reconnect/epoch rollover exists. A state machine over the current one-way
disconnect path would model a transition that never occurs.

## Candidate ranking

Ranked by risk, concurrency/recovery, test difficulty, and operational impact.
Evidence is from the code surveys; the ranking is a judgement.

| Rank | Workflow | Evidence | Why not selected |
|---|---|---|---|
| 1 | Capture acceptance / scope freshness | Verified false-freshness test; invariant 2; core production path | Fix is a small mapping refactor, not a state machine |
| 2 | Paired live attempt lifecycle | Stop-rule bug verified; callback provenance unvalidated; duplicate pairing in `summarize` | Eval-only; #55 owns the driver unification; fix is typed ticket/outcome |
| 3 | Adapter target/disconnect lifecycle | Many flags, no reconnect/epoch rollover, no lifecycle unit tests | Reconnect feature does not exist; state machine would model a dead path |
| 4 | Executor journal/run identity | Journal keyed only by request id; reuse across runs can replay | Keying/ownership fix; executor axes already explicit |
| 5 | ObservationStore checkpoint atomicity | Clear-before-apply can lose the view on a bad checkpoint | Transactional fix; explicit outcomes already exist |
| 6 | MCP cancellation | `notifications/cancelled` ignored; blocking calls | No async/concurrency primitive; state machine cannot cancel blocking I/O |

### Second verified bug (runner-up)

`run_series` counts a candidate loss before checking `pair.comparable`. A
research-only pair with a failed reset or drift can stop the series. A
temporary test with a non-causal candidate loss failed:

```text
a research-only pair must not stop the series
```

The same loop trusts the callback's `AttemptRun` without checking the requested
scenario/mode/pair/position, and `summarize` re-pairs with `chunks_exact(2)`
without validating pair identity. Follow-up: #64.

## Selected use case: capture acceptance / scope freshness

This is the highest-value production workflow because it can make every read
claim freshness it does not have. It is bounded to `CaptureSession`,
`ResyncCoordinator`, and `StateBuilder` and can be tested with `MockAdapter`
without a browser or model.

A state-machine reading would be:

```text
Idle
  --capture--> Capturing
Capturing
  --event(scope)--> Dirty(scope)
  --capture-complete--> Accepting
Accepting
  --clean--> Current
  --dirty + attempts-left--> Capturing
  --dirty + attempts-exhausted + Strict--> Failed
  --dirty + attempts-exhausted + BestEffort--> Current?  // the bug
  --overflow--> Unknown + checkpoint
```

The diagram exposes the bug immediately: `BestEffort` has no legal
`Dirty → Current` transition. But the same information is already present in
`ScopeStatus::freshness()` and `Coverage`; the fix is to map it into
`ScopeHealth` instead of asserting `Current`.

## Alternatives

### Keep existing architecture

- Preserves all 316 tests and public contracts.
- Leaves the false-freshness bug and the live stop-rule bug.
- No dependency or MSRV change.

### Refactor without a state machine (recommended)

- Map `ScopeStatus` into `ScopeHealth` in `ResyncCoordinator::observe`; add the
  failing test as a regression test.
- Add a typed attempt ticket/outcome and check `pair.comparable` before counting
  a loss in `run_series`.
- Estimated diff: small, local, no public state-machine vocabulary.
- Fixes the verified bugs; does not attempt to model adapter reconnect or
  cancellation.

### Native Rust state machine

- A pure `transition(state, event) -> (state, effects)` would make
  `CaptureSession` or the live series explicit.
- For capture acceptance, it would still need `ScopeStatus` mapping; the
  transition function would be a wrapper around the same match.
- For the live series, the callback can still return a mismatched attempt unless
  the API uses a ticket; the state machine does not enforce external provenance.
- Adds a state/event/effect vocabulary to code that already uses enums and
  typed outcomes. Judgement: more concepts, little new guarantee.

### `statig` 0.4.1

- MIT, MSRV 1.66, hierarchical states, state-local storage, entry/exit actions,
  async optional, introspection, no required async runtime.
- Best crate fit if hierarchy were needed. The capture workflow has no
  superstates, and the live series has no event dispatch loop.
- Adds a proc macro and a second state vocabulary; no observed bug is fixed by
  hierarchy.

### `state-machines` 0.36.1

- MIT/Apache-2.0, active (2026-11-23), typestate + dynamic mode, guards,
  callbacks, hierarchy, async, snapshots.
- Requires Rust 1.99; the workspace MSRV is 1.85. Adopting it raises the MSRV
  or forces a toolchain policy change.
- The typestate model consumes the machine on each transition; the live series
  and adapter are runtime-event driven. Dynamic mode exists but adds a macro
  DSL and generated types.
- Rejected: MSRV and macro/type complexity exceed the observed need.

### `smlang` 0.8.0

- MIT/Apache-2.0, DSL for states/events/guards/actions, async optional, state
  data. Last release 2024-08-09.
- No hierarchy/parallel states; the live series and capture retry do not need
  them.
- Adds a macro DSL and generated enums; no advantage over native enums for two
  small loops.
- Rejected: maintenance recency and macro cost.

### `typestate` 0.9.0-rc2

- Last release 2021-09-02, release candidate, proc-macro DSL.
- Browser readiness, auth, and freshness are runtime conditions; typestate can
  enforce local call order but not remote expiry or CDP state.
- Rejected: unmaintained and mismatched to runtime-driven events.

### Supporting crates

- `proptest-state-machine` 0.9.0 (MSRV 1.88; 0.8.0 is MSRV 1.84): useful only
  after a native state machine exists; adding it now would test a model nobody
  uses, and 0.9.0 would raise the workspace MSRV.
- `loom` 0.7.3: the workspace has no shared-memory synchronization or async
  runtime to model. Not applicable.
- `tokio-util` 0.7.20: no tokio in the workspace. Adding it would introduce a
  runtime solely for cancellation that the blocking MCP loop cannot honor.
- `proptest`/`tracing`/`thiserror`: `thiserror` already used; `tracing` is not a
  dependency and would be a separate observability decision.

## Decision gate

1. **Concrete problem:** dirty best-effort scopes become `Current`; non-causal
   live pairs can stop the series.
2. **Where:** `engine/src/session.rs` + `engine/src/resync.rs`;
   `eval/src/live.rs`.
3. **Evidence:** two temporary tests failed on the current tree, quoted above.
4. **Difficult invariants:** “dirty never current”; “only causal losses stop the
   series”; “attempt provenance”.
5. **What is wrong:** the state is already represented, but one transition
   ignores it and one loop trusts caller booleans.
6. **Would a state machine improve correctness?** No; a mapping and a guard do.
7. **Simpler refactor?** Yes, and it is the recommended fix.
8. **Native Rust sufficient?** Yes; the existing enums are the native model.
9. **Specialized crate?** No; `statig` is the only low-cost fit and hierarchy is
   unused; `state-machines` violates MSRV.
10. **Complexity introduced:** a state machine would add states/events/effects
    and a macro or generic parameter for no new runtime guarantee.
11. **Measurement:** failing regression tests, baseline suite, line/branch
    counts, and review of the resulting diff.
12. **Risks of adoption:** MSRV/toolchain, macro diagnostics, a second lifecycle
    vocabulary, and false confidence that transition legality fixes external
    side effects.

## Evaluation scorecard

Scores are 1–5, 5 best. “Keep” is the current architecture; “Refactor” is the
recommended targeted change; “Native SM” is a hand-written transition core;
“statig” is the best specialized candidate.

| Criterion | Keep | Refactor | Native SM | statig | Evidence |
|---|---:|---:|---:|---:|---|
| API nuance / cognitive complexity | 5 | 4 | 2 | 2 | Existing enums are one vocabulary; SM adds states/events/effects or macros |
| Type safety | 4 | 4 | 4 | 4 | Enums already exhaustive; typestate adds little for runtime CDP events |
| Testability | 3 | 5 | 4 | 3 | The two bugs are directly testable with `MockAdapter`/fake callbacks |
| Cyclomatic/cognitive complexity | 4 | 4 | 2 | 2 | No evidence that a transition core removes branches; it relocates them |
| Documentation | 5 | 5 | 3 | 3 | Rust enums and repo docs are familiar; macros add upstream docs |
| Deployment/operational impact | 5 | 5 | 5 | 3 | No dependency for Keep/Refactor; statig adds a proc-macro crate; state-machines raises MSRV |
| Behavioral correctness | 2 | 5 | 3 | 3 | Only the refactor fixes the verified bugs; SM alone does not |

The “Keep” correctness score is low because the current tree has two verified
bugs. That is a reason to refactor, not a reason to adopt a state-machine crate.

## Why no proof of concept

The decision gate rejects state-machine adoption. A PoC would either:

- reproduce the existing `ScopeHealth`/`AttemptRun` enums in a new vocabulary,
  or
- wrap the same booleans in a transition function while the actual bug remains
  in the mapping/guard.

Neither demonstrates value. The prompt explicitly allows a well-supported
decision to retain the architecture; this is that outcome. The useful
implementation is the targeted refactor tracked by #63 and #64.

## Risks and limitations

- The two bugs were verified with temporary tests that were removed; the
  regression tests must be added with the fixes.
- No browser/model live run was performed for this evaluation. The live stop-rule
  bug is pure and was verified with a fake callback; no claim is made about
  task success or model behavior.
- The adapter reconnect path is not implemented, so its state-machine value is
  unverified. A future reconnect feature should be designed with explicit
  `Connected/Disconnected/Reconnecting` states, but that is a feature, not this
  spike.
- No performance benchmark of a state-machine crate was run. The deployment
  score is based on dependency/MSRV/build facts, not measured runtime overhead.
- The line/branch counts are manual and should not be treated as cyclomatic
  complexity.

## Follow-ups

- [#63](https://github.com/butahlecoq/browser-state/issues/63) — map dirty
  `ScopeStatus` to non-current `ScopeHealth`; add the failing regression test.
- [#64](https://github.com/butahlecoq/browser-state/issues/64) — count only
  causal candidate losses; tie callback results to the requested
  scenario/mode/pair/position.
- If adapter reconnect is implemented later, revisit a native
  `TargetLifecycle` state machine with a bounded prototype; do not adopt a crate
  before that feature exists.

## Recommendation

**REFACTOR WITHOUT STATE MACHINES; KEEP THE EXISTING ARCHITECTURE.**

The code already uses explicit enums, exhaustive matching, typed errors, and
transactional-ish outcomes where they matter. The verified problems are a
missing freshness mapping and a missing causality guard. Fixing those is
smaller, more testable, and more directly correct than introducing `statig`,
`smlang`, `state-machines`, or typestate. No production code or dependency was
changed in this investigation.
