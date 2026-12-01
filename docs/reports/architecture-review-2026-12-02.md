# Architecture review — 2026-12-02

Issue: [#49 S6.22](https://github.com/butahlecoq/browser-state/issues/49)

One pass of `/improve-codebase-architecture` over the workspace. The review used
the deep-module vocabulary (module, interface, implementation, depth, seam,
adapter, leverage, locality, deletion test). It did not change code.

## What was scanned

Recent churn is concentrated in `docs/reports/native-compare-2026-11-30.md`,
`docs/plan.md`, `scripts/structured_probe.py`, `scripts/live_compare.py`,
`crates/adapter-cdp/src/adapter.rs`, and the live task bundles. The scan
therefore started at the delivery path (projection → `state-core::api` →
`crates/harness` → scripts) and the action path (`Projection` → `ActionCatalog`
→ `Executor`), then widened to the live runner, delta store, and capture loop.

## Proposals and decisions

Each accepted proposal has its own board issue with scope, acceptance, and a
negative/incomplete case. Rejected proposals keep the reason here so a future
review does not re-suggest them without new evidence.

| # | Proposal | Strength | Decision | Issue |
|---|---|---|---|---|
| 1 | Declare a bounded-observation envelope | Strong | Accept | [#53](https://github.com/butahlecoq/browser-state/issues/53) |
| 2 | One action-preparation seam in the engine | Strong | Accept | [#54](https://github.com/butahlecoq/browser-state/issues/54) |
| 3 | One live-series driver and one task table | Strong | Accept | [#55](https://github.com/butahlecoq/browser-state/issues/55) |
| 4 | One fact-omission policy | Strong | Accept | [#56](https://github.com/butahlecoq/browser-state/issues/56) |
| 5 | Move delta equivalence behind `ObservationStore` | Worth exploring | Accept as a bounded spike | [#57](https://github.com/butahlecoq/browser-state/issues/57) |
| 6 | Collapse `BrowserSession`'s delivery-shaped methods | Worth exploring | Accept | [#58](https://github.com/butahlecoq/browser-state/issues/58) |
| 7 | Extract `CaptureSession`'s event drain | Worth exploring | Accept | [#59](https://github.com/butahlecoq/browser-state/issues/59) |
| 8 | Single MCP tool-descriptor table | Speculative | Reject for now | closed with reason |

## 1. Declare a bounded-observation envelope

**Files:** `crates/harness/src/surface.rs`, `crates/harness/src/session.rs`,
`crates/state-core/src/api.rs`, `scripts/general_probe.py`.

**Problem:** `surface::observe` is a second delivery module beside
`state-core`'s `read`. `ObserveView` has `shown`/`total_actions` but no
coverage, freshness, truncation reason, cursor, or `observation_id`.
`surface_lines` and `printed_facts` drop actions and facts silently. The Python
probe reimplements the renderer with different limits, so the two surfaces
drift.

**Deepening:** one bounded-delivery module in `state-core` accepts a
`Projection`, `ReadContext`, and `ReadBinding`, and returns records plus an
`Envelope` and per-record fetch hints. `surface.rs` becomes formatting over
that result and keeps its run-collapse choices. Move the kind-to-name mappings
onto `RegionKind`/`ProjectionActionKind` so they are not duplicated.

**Benefit:** omission rules get locality; the MCP bridge, eval, and probes get
the same truncation semantics; tests can assert that every hidden action or
fact has a reason and that `observation_id` is distinct from `state_id`.

**Negative case:** a dirty page with `cap=1` must report dirty coverage, show
one action, and say how many were omitted; an unknown count must not render as
zero.

**Deletion test:** deleting `surface.rs` scatters its formatter into every
caller; deleting the Python copy concentrates nothing. Deepen, don't delete.

## 2. One action-preparation seam in the engine

**Files:** `crates/harness/src/session.rs::descriptor_for`,
`crates/eval/src/runner.rs::descriptor_for`,
`crates/engine/src/action.rs::ActionCatalog::from_projection`,
`Executor::execute`.

**Problem:** both callers independently encode `ActionRef`, `ActionRevision`,
`BindingRevision`, `EntityRef`, material role/name, and preconditions. The
encoding belongs to `ActionCatalog::from_projection`, but callers must reproduce
it or validation fails with confusing errors. Request-id policy also differs.
A change to binding identity must be edited in three places.

**Deepening:** `engine::action` exposes
`prepare_action(projection, action_id, input)` and
`Executor::execute_prepared(...)`. Callers pass an opaque projected action id
and the requested value/key. Both `descriptor_for` functions disappear.

**Benefit:** identity construction has one home; harness, runner, and a future
live driver share it; tests at the seam can cover unknown action, missing fill
value, stale entity, and lost dispatch without hand-building descriptors.

**Negative case:** a recreated lookalike with the same role/name must fail
`BindingChanged`/`StaleTarget`; `Fill` without a value must be `NotSent`.

**Deletion test:** deleting both builders concentrates real identity work in
the engine; it is not a pass-through.

## 3. One live-series driver and one task table

**Files:** `crates/eval/src/live.rs`, `crates/eval/src/agent.rs`,
`scripts/live_compare.py`, `scripts/live_smoke.py`, `docs/live/tasks/*`.

**Problem:** `run_series` is exercised only by tests; the published reports came
from Python scripts with their own attempt record, failure vocabulary, and
summarizer. `live_compare.py` hardcodes B1/B3/T1 goals, dates, and destinations
while `docs/live/tasks/*/task.json` already owns those facts. A pairing or reset
fix in Rust does not reach the arm that produced evidence.

**Deepening:** #41's driver owns manifest gating, task loading, alternating
order, the stop rule, attempt record, and grouping. Scripts become thin
entrypoints that load scenarios and print. Delete the Python task table and
aggregator.

**Benefit:** reset interpretation, pairing, and success categories live once;
tests drive the real driver with a fake callback; the two arms cannot silently
use different task text.

**Negative case:** a blocked bundle is skipped and named while pairing
continues; a successful task with a failed post-reset stays research-only; the
stop rule counts only paired causal candidate losses.

**Deletion test:** deleting the Python aggregators concentrates complexity in
`live.rs`; deleting `run_series` scatters order/stop across scripts.

## 4. One fact-omission policy

**Files:** `crates/state-core/src/projection.rs::FactSet`,
`crates/harness/src/surface.rs::printed_facts`/`label_text`,
`scripts/general_probe.py`, `crates/eval/src/lazy.rs::ObserveMode::fact_set`.

**Problem:** three policies decide what a model sees. `FactSet` drops
capture-health facts and `text` when a label exists; `surface.rs` prints only a
hardcoded list and drops long values and false flags; the Python probe repeats
the list with different limits. H4 never sees the MCP arm, so a needed card
fact can disappear with no marker.

**Deepening:** one delivery policy returns each kept fact plus an omission
reason, parameterized by `FactSet` and a limit. Projection stays lossless;
delivery records why each fact was hidden. `surface.rs` and the probe consume
the result; H4 runs over the same function.

**Benefit:** locality for reduction and leverage across every observation
surface; tests assert drop reasons instead of comparing three copies.

**Negative case:** an entity without a label keeps `text`; `price` and an equal
`prices` keep one with a dedupe reason; `Unknown` stays unknown, not omitted as
empty.

**Deletion test:** deleting `printed_facts` pushes the policy into every caller;
it earns its keep but in the wrong module.

## 5. Move delta equivalence behind `ObservationStore`

**Files:** `crates/eval/src/runner.rs::deliver_delta`/`patch_matches`,
`crates/state-core/src/observation.rs::apply_patch`/`records`,
`crates/state-core/src/patch.rs::diff`.

**Problem:** invariant 10 is implemented only as a private runner helper
comparing `store.records()` with `full_view_records`. Checkpoint fallback is
also reimplemented in the runner. A new caller can apply a patch without the
equivalence check and still report success; the harness has no delta path.

**Deepening:** `ObservationStore::apply_verified(&patch, &projection)` returns
an outcome carrying desync and checkpoint decisions and owns the fallback
policy. The runner passes a checkpoint constructor; the comparison moves beside
`apply_patch`.

**Benefit:** every delta caller gets the same guarantee; negative cases live
next to the store; the runner stops carrying an invariant it does not own.

**Negative case:** a patch based on a lost or competing observation returns the
checkpoint path, not a silent apply; a verification mismatch is a desync, not a
cheap success.

**Deletion test:** deleting `patch_matches` removes the only enforcement, so
move it instead.

## 6. Collapse `BrowserSession`'s delivery-shaped methods

**Files:** `crates/harness/src/session.rs::navigate`/`navigate_compact`/
`observe_compact`/`act`/`act_compact`, `ActResult`/`CompactActResult`,
`SnapshotView`/`EntityView`; `crates/harness/src/mcp.rs`.

**Problem:** each operation exists twice, and the `compact` boolean is
interpreted in three places. `act` always captures a full `SnapshotView`, and
`act_compact` then re-projects it, so compact callers pay full materialization.
Five result fields are repeated across two structs.

**Deepening:** one `observe_state()` returns a pinned observed state handle;
`surface` renders either form; `act` returns one outcome plus the next handle.
MCP chooses a rendering form, not a different method. Delete the duplicate
result struct.

**Benefit:** one path for `state_id`, next-state, and `capture_error`; tests
cross one seam; no drift between full and compact outcomes.

**Negative case:** a capture failure after dispatch returns both axes and
`capture_error` for either form, with no retry.

**Deletion test:** deleting the compact methods removes duplicated interface
rather than scattering complexity; merge.

## 7. Extract `CaptureSession`'s event drain

**Files:** `crates/engine/src/session.rs::observe_with`.

**Problem:** the drain/invalidate loop appears twice, before and after
`adapter.capture`, including scope mapping and reason formatting. A fix to scope
assignment or invalidation reason must be made twice.

**Deepening:** private `drain(...)` returns `checkpoint_required`;
`observe_with` calls it on both sides.

**Benefit:** locality for event mapping; one test surface for queue overflow,
full invalidation, and per-scope routing.

**Negative case:** an event during capture dirties only its assigned scope and
triggers one bounded retry; overflow marks all scopes unknown and requires a
checkpoint.

**Deletion test:** deleting the helper re-expands the same block, so the
duplication is real.

## 8. Single MCP tool-descriptor table — rejected

**Files:** `crates/harness/src/mcp.rs`.

**Problem:** each tool's name, schema, required arguments, and handler are
written twice, and `cap` is clamped separately. Adding a tool touches two
places.

**Reason for rejection:** at six tools the table would add a parser/handler
indirection without removing a real class of bug; the current negative tests
already cover unknown tools and bad arguments. Revisit only when the tool count
or the number of cross-cutting argument rules grows enough that drift is
observed, not predicted.

## Top recommendation

Start with **#1, the bounded-observation envelope**. It is the newest public
interface, every live attempt consumes it, and it is the place where "unknown
is not empty" and "complete in scope is not completeness" are currently
enforced by convention rather than by the interface. #2 is the natural next
step: once callers no longer assemble action identity, the MCP and eval paths
can share one preparation seam.
