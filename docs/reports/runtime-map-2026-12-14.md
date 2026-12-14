# Runtime failure map: first passive panel (#279)

**A page's capture health depended on which document the same tab had
previously displayed.** This was reproducible in the adapter itself, not
just variation in a model trajectory. The other observations below are
counterexamples to heuristics, not demonstrated unsafe clicks.

## Same destination, different history

Run `python3 benchmarks/runners/runtime_map.py --history --binary BINARY`.
One fresh managed Chromium per route. Open the public Selenium web form
(QA15) directly or after `the-internet.herokuapp.com/iframe` or
`/nested_frames` in the same target. Record navigation delivery and five
immediate refreshes. All destination samples had 28 projected actions,
zero direct child frames and `readyState=complete`.

| Route | Detached issues per receipt before | After | Four-choice preview before → after |
|---|---:|---:|---:|
| Direct | 0 | 0 | 6/6 → 6/6 |
| Via iframe | 1 | 0 | 0/6 → 6/6 |
| Via nested frames | 5 | 0 | 0/6 → 6/6 |

These are repeated observations, not independent trials. Before the fix,
even five refreshes did not restore the choices. `capture_frames` reported
every historical detached frame as a current gap on every capture.
The adapter now invalidates old refs immediately, reports a still-absent
frame once on the next full inventory, then retains only its detached
identity for validation. A snapshot document missing from the current
inventory is unsupported even if the ID is known. The first adapter capture
and first delivered MCP view can differ. The direct Chromium adapter test
failed before the fix and passed afterward: first capture reports loss,
next capture recovers, both old child and main refs remain invalid.

## Real roots

Run `python3 benchmarks/runners/runtime_map.py --binary BINARY` once per
build. Six samples per root, no artificial wait, edits, clicks or model.
Use private output directories: diagnostics include page titles. Both
builds used Chromium on the same host. Before: `32b8944` checkout, binary
`36d7867c5ed1e5f59840c35d7050e2862c161398e6427468a20fd95ba8922239`.
After: `842c5c9395956ee6ab058ec17473b676fa05fc509c1d673bc6327a0c53d77f32`.

After each MCP view, an isolated-world probe samples the **original**
first 512 main-document `a[href],button,input,textarea,select,[role=button]`
objects, not rediscovered lookalikes. Signature = connection, bounding
rectangle, `:disabled`, center in viewport and center hit on self or
descendant. A center miss does not establish that no point is clickable.
DOM samples and MCP captures are not atomic; the cohort is not a join to
projected actions. It excludes later additions, shadow trees and subframes.
No inference about AX correctness from DOM differences.

| Root | Tracked | In-view centers / misses at start | Signatures changed | Projected actions first → last | Median refresh ms | Detached counts across captures |
|---|---:|---:|---:|---:|---:|---|
| FINANCE | 454 | 24 / 11 | 0 | 113 → 116 | 395 | 3,0,2,0,0,0 |
| RECIPES | 305 | 99 / 2 | 0 | 239 → 239 | 412 | 8,0,0,0,0,0 |
| MAPS | 232 | 34 / 0 | 0 | 110 → 110 | 281 | all 0 |
| VIDEO | 168 | 54 / 5 | 0 | 118 → 370 | 516 | 2,1,0,0,0,0 |
| QA15 | 18 | 17 / 0 | 0 | 28 → 28 | 32 | all 0 |
| QA22 | 82 | 26 / 0 | 0 | 96 → 98 | 289 | all 0 |
| ZH3 | 154 | 35 / 5 | 151 | 159 → 159 | 217 | all 0 |
| LF1 | 317 | 29 / 1 | 0 | 581 → 581 | 632 | all 0 |
| LF2 | 512 | 86 / 39 | 0 | 292 → 653 | 911 | all 0 |

Table: after build. Median of five host refresh durations, excluding the
separate JS measurement. The regional roots are `GOAL-*`. Two additional
roots **not admitted** on either build: RAIL stayed on a redirect and
LF6 returned a Wikimedia error at the requested URL. Both reported
complete scope on the captured document. This is not a source verdict.

- MDN LF2: both builds showed 292 → 571 → 653 actions even with complete
  scope and a complete ready state. Growth is not evidence that the earlier
  capture missed actions already present.
- ZH3: same action count despite signature changes on 151 nodes. In the
  initial instrumentation pilot those changes came *after* two equal
  samples. In both final runs they were visible at the second sample.
  Five pilot cells were unreadable due to oversized JS returns; a separate
  512-row calibration confirmed truncation at 8000 characters. Final runs
  used compact flags for every root. No claim about a fixed lifetime.
- No baseline hit was observed lost and no cohort node was observed
  disconnected on the nine retained roots in either final run. No bound
  on changes between samples. On FINANCE and RECIPES the detach counts
  stopped accumulating; current `UnsupportedFrame` and `DuplicateAxNode`
  issues still prevented complete aggregate coverage at the last sample.

## Archived context

`runtime_map.py --archive DIR` counts State sessions with at least one
parseable issue-bearing view, not unique detaches. Pair with the [local
action audit](temporal-qa-2026-12-14.md) for the same frozen QA streams.
In `6fab842`, FrameDetached appeared in 4/5 ordinary regional, 4/5 regional
QA, 2/23 QA v2, 0/11 locale, 0/3 Chinese and 0/11 combined feedback sessions.
Every inventory also reported UnsupportedFrame in every session; these
runs predate [foreign-frame isolation](link-evidence-2026-12-14.md).
The historical logs cannot identify which gaps were stale. Do not turn
these frequencies into an expected recovery rate or a speed claim.
