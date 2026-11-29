# Plan v0.1

Source: [`spec-v0.1.ru.md`](spec-v0.1.ru.md). This plan turns the specification
into stages, GitHub milestones, and testable issues. It does not add product
requirements.

## Operating principles

1. **Quality first, then total cost.** A cheaper representation that loses a
   needed fact or mis-grounds an action is a regression, not an optimization.
2. **One variable per comparison.** O0 → O1 → O2 → O3 → O4 are adjacent,
   recorded changes. If two changes ship together, the report says so.
3. **Negative results count.** "No advantage on these tasks" and "regression"
   are valid completed outcomes. Pre-set speedup percentages are not acceptance
   criteria.
4. **The state is not atomic.** Coverage, freshness, and consistency are
   per-scope. The engine never upgrades uncertainty to success.
5. **Reads do not observe.** `expand`, `query`, and `read_batch` never click,
   scroll, focus, or capture. New browser facts require `refresh` (v0.1).
6. **Evaluation is external.** The oracle is never in the agent's context.

## Hypotheses

| Id | Claim | Isolated comparison | Signal of no benefit |
|---|---|---|---|
| H1 | Topology uses less memory | Flat vs BP, same payload and indexes | Fixed overhead and temporaries erase the saving |
| H2 | Topology work is cheaper | Same states and queries from user traces | Build + navigation are not faster in total |
| H3 | Bitmap indexes pay off | Flat scan vs Flat + bitmap | Index maintenance costs more than executed queries |
| H4 | Compact semantics keep the needed facts | Full vs reduced projection, same addressing | Needed facts lost or too expensive to recover |
| H5 | Entities and actions improve decisions | Same facts as tree attributes vs entity/action form | No reduction in wrong-target or grounding errors |
| H6 | Deltas beat repeated full observations | Full delivery vs delta delivery, same projection | More desync, higher total tokens, or more time |
| H7 | Lazy observation improves outcomes net of cost | Full vs paged delivery, same semantics | Extra reads consume the saving without better success |

Support levels for every hypothesis: *supported on these tasks*, *no advantage
detected*, *regression detected*, *insufficient data*.

## Stages

GitHub milestones mirror these five stages. An issue belongs to exactly one
stage; dependencies are stated in the issue body.

### Stage 1 — Contract and baseline

**Deliverable:** one adapter, Flat topology, node/action refs, executor, full
observations, `TaskSpec`, trace recording.

**Exit criteria:** one of our own tasks runs end to end; the oracle and failure
reasons are visible; identity checks from spec §14 pass for the baseline.

### Stage 2 — Semantics and lazy reads

**Deliverable:** regions, entities, query, expand, full fallback, `read_batch`;
the `state.*` API envelope with budgets and cursors.

**Exit criteria:** O0–O2 and lazy can be compared; no needed fact is hidden by
heuristic filtering. Lazy in v0.1 pages *delivery*, not capture.

### Stage 3 — Deltas and recovery

**Deliverable:** `ObservationStore`, patch/checkpoint, dependency
invalidation, resync, cold-context recovery.

**Exit criteria:** patch applied to the previous observation equals full
materialization in the same scopes; resync and cold context are tested; O3–O4
are available.

### Stage 4 — Succinct comparison

**Deliverable:** Flat scan, Flat + bitmap, and BP + bitmap behind one interface;
replay harness and memory/latency measurements.

**Exit criteria:** replay results are equivalent; H1–H3 and fixed costs on small
states are measured. Only topology changes between Flat and BP; AX and payloads
stay identical.

### Stage 5 — Select useful modes

**Deliverable:** paired live results on user tasks; supported/regressed
hypotheses; default mode.

**Exit criteria:** the default mode is justified by task quality first and total
cost second. Unsupported optimizations are documented and not silently kept.

## Issue map

[Kanban board](https://github.com/users/butahlecoq/projects/2/views/2) — move issues
through `Todo`, `In Progress`, and `Done` as work lands. Stages 1–5 are landed;
the pre-live hardening issues below close the Stage 1 review gaps before paired
live runs.

Landed in the bootstrap commit, before the issue map below: the converted
specification, architecture and plan, CI, opaque identity/epoch/node-ref types,
coverage/freshness/count contracts, Kleene logic, and Flat + BP topology
backends with generated-forest equivalence tests. The issues cover the
remaining work.

### Stage 1 — Contract and baseline

- [x] [#1 S1.1 Spike: verify anomalyco/browse adapter contracts](https://github.com/butahlecoq/browser-state/issues/1) — `area/adapter`, `type/spike`
- [x] [#2 S1.2 Adapter API boundary and explicit capability report](https://github.com/butahlecoq/browser-state/issues/2) — `area/core`, `area/adapter`, `type/feature`
- [x] [#3 S1.3 First browser adapter: targets, frames, DOMSnapshot, AX, layout](https://github.com/butahlecoq/browser-state/issues/3) — `area/adapter`, `type/feature`
- [x] [#4 S1.4 CanonicalState and StateBuilder with epochs and capture races](https://github.com/butahlecoq/browser-state/issues/4) — `area/core`, `type/feature`
- [x] [#5 S1.5 Node identity and continuity across DOM changes](https://github.com/butahlecoq/browser-state/issues/5) — `area/core`, `type/feature`
- [x] [#6 S1.6 ActionDescriptor, validation, and dispatch outcomes](https://github.com/butahlecoq/browser-state/issues/6) — `area/actions`, `type/feature`
- [x] [#7 S1.7 TaskSpec, trace recorder, and isolated oracle harness](https://github.com/butahlecoq/browser-state/issues/7) — `area/eval`, `type/feature`
- [x] [#8 S1.8 Stage 1 gate: first end-to-end task on full observation](https://github.com/butahlecoq/browser-state/issues/8) — `area/eval`, `type/test`

### Stage 2 — Semantics and lazy reads

- [x] [#9 S2.1 Deterministic semantic projection: regions, entities, facts, provenance](https://github.com/butahlecoq/browser-state/issues/9) — `area/projection`, `type/feature`
- [x] [#10 S2.2 State API envelope, budgets, and opaque cursors](https://github.com/butahlecoq/browser-state/issues/10) — `area/api`, `type/feature`
- [x] [#11 S2.3 Tri-state query engine with conclusive negative results](https://github.com/butahlecoq/browser-state/issues/11) — `area/core`, `area/api`, `type/feature`
- [x] [#12 S2.4 Lazy observation O0–O2 with full fallback and read_batch](https://github.com/butahlecoq/browser-state/issues/12) — `area/api`, `area/eval`, `type/feature`
- [x] [#13 S2.5 Semantics correctness checks: reachability, labels, hidden vs offscreen](https://github.com/butahlecoq/browser-state/issues/13) — `area/projection`, `type/test`

### Stage 3 — Deltas and recovery

- [x] [#14 S3.1 ObservationStore with delivery sequence and acknowledgements](https://github.com/butahlecoq/browser-state/issues/14) — `area/core`, `area/api`, `type/feature`
- [x] [#15 S3.2 Patch engine, checkpoints, and dependency invalidation](https://github.com/butahlecoq/browser-state/issues/15) — `area/core`, `type/feature`
- [x] [#16 S3.3 Resync, expiry, and cold-context recovery](https://github.com/butahlecoq/browser-state/issues/16) — `area/core`, `type/feature`
- [x] [#17 S3.4 O3–O4 delivery comparison and delta invariant report](https://github.com/butahlecoq/browser-state/issues/17) — `area/eval`, `type/test`

### Stage 4 — Succinct comparison

- [x] [#18 S4.1 Harden BP backend: multi-word rank/select, memory, equivalence](https://github.com/butahlecoq/browser-state/issues/18) — `area/succinct`, `type/feature`
- [x] [#19 S4.2 Bitmap indexes for roles and flags with explicit unknown](https://github.com/butahlecoq/browser-state/issues/19) — `area/succinct`, `type/feature`
- [x] [#20 S4.3 Replay comparison: Flat, Flat+bitmap, BP+bitmap](https://github.com/butahlecoq/browser-state/issues/20) — `area/eval`, `area/succinct`, `type/test`

### Stage 5 — Select useful modes

- [x] [#21 S5.1 Paired live-run protocol, manifest, and reset verification](https://github.com/butahlecoq/browser-state/issues/21) — `area/eval`, `type/feature`
- [x] [#22 S5.2 H4–H7 results and default-mode decision](https://github.com/butahlecoq/browser-state/issues/22) — `area/eval`, `type/test`
- [x] [#23 S5.3 Post-v0.1 spike: partial capture and base+delta, only if traces justify](https://github.com/butahlecoq/browser-state/issues/23) — `area/core`, `area/adapter`, `type/spike`

### Pre-live hardening

Milestone: **Pre-live hardening**. These close the contract gaps found by the
Stage 1 review; they are prerequisites for a causal live series, not new
product scope.

- [x] [#24 S5.4 Scope status per data kind, omitted scopes, and preserved invalidations](https://github.com/butahlecoq/browser-state/issues/24) — `area/core`, `area/api`, `type/feature`
- [x] [#25 S5.5 Capture coverage evidence and CompleteInScope audit](https://github.com/butahlecoq/browser-state/issues/25) — `area/core`, `area/adapter`, `type/feature`
- [x] [#26 S5.6 Reciprocal AX-to-DOM link validation](https://github.com/butahlecoq/browser-state/issues/26) — `area/projection`, `area/core`, `type/test`
- [x] [#27 S5.7 Complete trace evidence and replay with epochs and invalidations](https://github.com/butahlecoq/browser-state/issues/27) — `area/eval`, `area/core`, `type/feature`
- [x] [#28 S5.8 Wire adapter events to invalidation and resync in the run path](https://github.com/butahlecoq/browser-state/issues/28) — `area/adapter`, `area/core`, `type/feature`
- [x] [#29 S5.9 Fill replace semantics and bound Press input](https://github.com/butahlecoq/browser-state/issues/29) — `area/actions`, `area/adapter`, `type/test`

## Experiment protocol

### Replay contour (no browser, no LLM)

- Input: recorded canonical states, projection config, query scripts.
- Compare O0/O1/O2/O3/O4 projection equivalence and Flat/Flat+bitmap/BP+bitmap
  topology results.
- Measure capture decode, build, query, projection, diff, serialize, validation,
  memory, and peak rebuild. Fixed costs are reported separately for small pages.
- Storage backends in a comparison are measured as alternatives, never summed
  as one production footprint.

### Paired live runs

- Every pair starts from a separately restored and verified state per
  `TaskSpec`; reset the agent history, application state, and browser context.
- Alternate A/B order; run pairs close in time. Mark materially changed external
  sites as incomparable; do not hide them in an average.
- Same model, parameters, base instructions, API version, transport, Chromium,
  viewport, locale, input settings, capture profile, `TaskSpec` schema, budgets,
  and executor across modes. Tool-description differences are recorded.
- The action sequence is not fixed; its change is an experimental result.
- Run a few tasks with repetitions first; add tasks only to resolve a named
  uncertainty.

### Metrics

Success/partial/external failure/timeout; wrong entity or target, missed fact,
wrong argument, extra step; expansions, queries, LLM rounds, full-view fallback,
discovery cost; capture/parse/build/query/projection/diff/serialize/validation
latency; CDP bytes, node count, text bytes, bitmaps, refs, payload, RSS, peak
rebuild; input/cached/uncached/output/reasoning tokens; stale refs, prevented
actions, resyncs, unknown outcomes, lost delta bases.

All attempts are included in cost. Timeouts are censored for time-to-success but
their real time and tokens stay in the total. `p95`, significance, and
cross-site transfer are not claimed without enough data.

### Manifest fields to pin before the first live series

Adapter and revision, Chromium version, model and parameters, base instructions,
API/transport versions, viewport, locale, input settings, capture profile,
projection algorithm version, `TaskSpec` schema, budgets, retained versions,
refresh policy, compaction threshold, cost/quality tradeoff.

## Initial decisions

| Id | Decision | Reason |
|---|---|---|
| D1 | Rust workspace | Specification proposes Rust; no Playwright runtime |
| D2 | Independent `state-core` | Keeps experiment separate from `anomalyco/browse` |
| D3 | Flat preorder is the baseline | Simple reference for H1–H3 |
| D4 | Static BP is experimental | Succinctness is a replaceable storage question |
| D5 | One adapter; browse vs direct CDP decided by spike | Browse contracts are not yet verified |
| D6 | No LLM in projection | Determinism and one fewer error source |
| D7 | Kleene three-valued predicates | Unknown must not become false |
| D8 | Lazy means delivery in v0.1 | Partial capture is a later experiment |
| D9 | Immutable snapshots and rebuild first | Base+delta only if traces justify it |
| D10 | MIT license | Simple public use |

## Open parameters

Not fixed until the first task: overview budget, retained version count, refresh
frequency, compaction threshold, cost/quality tradeoff. Their initial values go
into the run manifest; changing one starts a new variant.

## Correctness checks

The §14 table is mapped to issues rather than duplicated here. Every change to
identity, projection, deltas, or topology must keep the corresponding checks
green:

- identity continuity across container rebuilds;
- no transfer of an action to a recreated identical button;
- virtual-row entity re-binding;
- external label changes invalidate derived names and actions;
- JS-property changes without attribute events are found on refresh;
- dirty scopes stay dirty on capture races;
- no document/epoch mixing across navigation or OOPIF swap;
- stable pagination cursors or explicit expiry;
- partial-scope search is not reported as absence;
- event-queue loss triggers resync;
- lost delta base produces a checkpoint;
- lost click response is `unknown`, never retried blindly;
- overlay before pointer input is re-checked;
- Flat and BP are logically equivalent;
- patch application equals full materialization.

Tri-state predicates, invalid cursors, mandatory envelopes under budget,
disabled frames, and removed-node references are tested alongside the feature
that introduces them.
