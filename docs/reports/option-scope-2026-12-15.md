# Declared option scope through MCP — 2026-12-15

Operator probes, not model QA. One fresh Chromium per case, debug
`state-harness`, one retained observation. Using `portal_drift.py`, pin
the fixture witnesses (`PIN`), resolve A, call `state_find` with its action
ID as `controlled_by`, the current `state_id` and name North, then mutate.
Repeat the two pins with the returned option `action_id` on `state_act`.
Inspect `WITNESS` independently even on refusal. No external guard in this
matrix. One trial each, before the additional disabled-list checks.

| Mutation | Trusted clicks | Fields after attempt |
|---|---:|---|
| stable, reopen same objects, twins | 1 each | A only |
| hidden, option clone, list clone retaining option | 0 each | neither |
| transfer, swap, duplicate ID on span, declaration removed, twins swap | 0 each | neither |
| hidden handler redirect, swap on trusted pointerdown | 1 each | B only |

All five trusted clicks hit the original option in the original list. The
last two were acknowledged wrong-field writes. No corrective click. The
[earlier stock Browse and State control](portal-drift-2026-12-15.md)
also failed on recipient drift. These are different inventories; do not
pool rates. The new lookup distinguishes the simultaneous twins within
one region, which the unscoped label lookup could not do.

## Stable fixture timing

Two ABBA blocks, A = scoped find and act, B = ordinary find, external
`CHECK` via eval, ordinary act. Both used the same `role`, `action` and
`name`, pre-resolved A and pinned independent witnesses. All eight wrote
only A. Medians in milliseconds, four samples per arm; concurrent machine
load, no latency intervention.

| Arm | Find | External check | Full compact act | Find through act |
|---|---:|---:|---:|---:|
| A | 2.43 | — | 265.51 | 267.66 |
| B | 1.58 | 9.97 | 178.25 | 189.03 |

Totals A: 309.53, 293.13, 236.11, 242.18; B: 189.93, 178.87, 188.13,
265.30. Includes MCP round trips and post-action capture, excludes setup
and recipient inspection. Repeated live validation cost more here despite
one fewer MCP call. This is not the isolated preflight timing in the
[rehearsal experiment](portal-rehearsal-2026-12-15.md).

## Public Vue probes

`vue_portals.py` cases and independent `SAMPLE`, refreshed after opening,
then newly resolved controller, scoped find and scoped act. Element Plus:
explicit visible wrapper, 27 lists, 119 options, 14 copies of Option2,
one scoped match. Original field and list retained; `aria-selected` changed
from false to true and remained true on reopening in both trials (pilot
and checked-in runner). Opening the covered
internal trigger directly remains a separate problem.

PrimeVue debug attempts timed out at 85 s before the initial sample and
180 s after the initial sample but before an opening result. A separate
release build reached the initial sample but no opening result in 165 s.
None establishes a scoped lookup outcome. The earlier unscoped successes are
[separate observations](vue-portals-2026-12-15.md).

Reproduce the debug routes after `cargo build -p state-harness`:

```sh
python3 benchmarks/runners/vue_portals.py element --wrapper --scoped
python3 benchmarks/runners/vue_portals.py prime --scoped
```
