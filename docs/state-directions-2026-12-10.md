# State architecture directions

Status: decision record, 2026-12-10. The benchmark is at completion parity;
the next work is a structural cost reduction, not more cap/prompt tuning.

## Evidence

Combined v3 (22/22 valid cells) is 11/11 for both arms:

| Metric | State | Browse |
|---|---:|---:|
| Wall | 308.8 s | 261.4 s |
| Recorded tokens | 259,458 | 176,532 |
| Calls | 55 | 66 |

LF5 (Rust `Vec`, ~35k nodes) alone is 90.2 s / 72.4k tokens state versus
28.7 s / 16.7k browse. It accounts for the whole wall gap and about 67% of the
token gap. HF3 (native select) is 10 calls / 36 s state versus 4 / 21 s browse.

On a 4,242-node page the projection is tens of milliseconds. On LF5 it is not
small: A0 measured 15.5 s capture plus 11.5 s Flat projection (14.6 s BP) on
36,147 nodes. The expensive path is the full capture **and full projection**
after each action:

- `BrowserSession::act_with_delta` calls `observe_state` after dispatch.
- `observe_state` calls `CaptureSession::observe_best_effort`, which captures
  `DOMSnapshot.captureSnapshot` and `Accessibility.getFullAXTree` and rebuilds
  the full projection. On LF5 the projection alone is 11.5 s.
- On LF5 the AX tree is about 19 MB. The transport ceiling already allows it,
  but parsing and rebuilding it again after every action is the cost.

The current delta feature reduces **delivery**, not **capture**. Succinct
topologies and bitmap indexes reduce in-memory representation, not this full
scan.

## Path A — incremental live state (adopted)

**Goal:** stop rebuilding the whole page state after every action.

**Shape:**

1. Maintain a DOM/AX/layout mirror from CDP events.
2. Invalidate only affected scopes and nodes.
3. Capture changed subtrees with `Accessibility.getPartialAXTree` and scoped
   DOM reads; compute layout only when an action or query needs it.
4. Patch the canonical state and the projection through the existing
   `ObservationStore`/patch machinery; scoped capture without scoped
   projection is not enough on LF5.
5. Fall back to a full capture on an event gap, ambiguous restore, document or
   connection epoch change, unknown coverage, or any mirror invariant failure.

**Phases and gates:**

- **A0 — instrument.** Measure CDP bytes, decode, AX parse, projection,
  serialization, and model time separately on LF5. No product change yet.
- **A1 — scoped/partial capture.** A flag-gated prototype that captures only
  the visible/interactive subtree plus explicit coverage. Gate: identical
  action results on the scenario fixture; LF5 latency and tokens measured; no
  silent omission. First slice landed: keyed AX/id/node indexes cut LF5 Flat
  projection from 14.5 s to 0.14 s; capture is still the next target.
- **A2 — event mirror.** A flag-gated mirror with full-capture fallback. Gate:
  epoch/coverage invariants, event-gap and navigation tests, and a TLA+ model
  of mirror + patch + fallback.
- **A3 — default decision.** Only after A1/A2 preserve 11/11 and improve LF5
  enough to justify the complexity. No default switch on a single timing.

**Acceptance:**

- Every action still validates material context and never blind-retries.
- A stale or unknown scope is never upgraded to fresh.
- Every omitted node/fact still has a reason.
- A mirror gap returns a checkpoint/full capture, not a partial success.
- No site selectors or task branches; only general CDP/DOM/AX rules.

**TLA+ boundary:** model document/connection epochs, mirror generation, scope
coverage, patch application, and fallback. Do not model CDP wall-clock timing
or DOM parsing performance.

## Path B — queryable affordance surface

**Goal:** reduce calls and tokens by letting the agent ask typed questions
instead of reading a serialized snapshot.

- `state_find` with role/name/fact/region/action predicates and ranked results.
- Return entities with their actions, argument domains, preconditions, and
  explicit absence/unknown.
- Server-side filtering and joins over the projection; no flat substring flood.
- This is where bitmap/rank-select indexes may finally pay off, but only after
  a real query workload is measured.

**Gate:** HF3 calls/tokens, LF5 query cost, and equal completion. The existing
`state_expand`/`state_entities` remain the fallback.

## Path C — model-facing representation

**Goal:** separate canonical state from the smallest observation that supports
a decision.

- Hierarchical summaries with on-demand expansion.
- Delta/diff as a primary observation mode, not only a post-action extra.
- Goal-independent ranking; no task text in projection.
- Preserve unknown, coverage, freshness, and omission reasons.

**Gate:** same tasks, lower tokens/calls, no loss of needed facts. This is
context research, not prompt tuning.

First C0 slice landed as #104: a page-level entity returned its whole action
inventory (2 969 actions, 786 KB) and a computed name reached 236 926
characters, so the client truncated the response at 50 KB. Delivery now caps
actions per entity and clips computed names with explicit omissions; the
canonical projection is unchanged.

## Path D — quality benchmark redesign

**Goal:** measure the properties that make browser-state different, instead of
a saturated 11/11.

Candidate task families: absence versus unknown versus not-delivered, stale
scope after invalidation, dynamic/virtualized lists, custom widgets, partial
batch failures, lost response after a side effect, and recovery after an epoch
change.

These are live tasks with user-supplied oracles and reset procedures. Do not
invent expected values or tune tasks to the implementation. Build the failure
taxonomy from retained v2/v3 traces first.

## Path E — formal core and succinct structures

- TLA+ for mirror/coverage/patch/fallback and action protocol invariants.
- Property tests for generated forests and Flat/BP equivalence.
- Revisit BP/bitmap only when a live state and measured query workload exist.
  The current 4,242-node measurement (Flat 32 ms, BP 62 ms) does not justify
  changing the default.

## Order

1. A0 instrumentation.
2. C0 observation budget: no unbounded action list or computed name in a
   delivered response. Landed as #104; measure before changing capture.
3. A1 scoped capture spike.
4. A2 event-mirror spike with TLA+ model; only when a task with post-action
   recapture shows it dominates.
5. B query/affordance prototype in parallel once A0 data is in.
6. C representation work after B exposes the decision-relevant shape.
7. D benchmark redesign with the user; it defines what "overtake" means.
8. E succinct/index revisit only with a live-state query workload.

## Non-goals

- No site-specific selectors, routes, or task branches in `crates/`.
- No agent/planner inside the product.
- No default switch based only on one timing run.
- No "make the snapshot smaller" change that hides unknown or omission.
