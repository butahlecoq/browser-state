# P0.2 — bounded local expectations (#230)

Hypothesis: callers checking several known conditions can ask for one
bounded verdict rather than interpreting a full delivered entity or
evaluating JavaScript. Keep the verdict separate from dispatch, effect
and task completion. Compare with [P0.1](action-contracts-2026-12-13.md).

## Controlled probes (`0364ac8`)

On Chromium 155, a stored pre-action value comparison returned `False`.
One selection with seven leaves returned `True` on the existing capture
pair (observations 1 and 2). The independent DOM value was `"2"`.
Replacing the target with a clone gave `Unknown: target_unavailable`.
The MCP tests also cover queue overflow, stale IDs, syntax rejection
before dispatch, and a false expectation alongside a satisfied fill.

On TUNA, two live selects each passed a conjunction of value change,
equality and enabled state. Independent DOM probes confirmed the final
values and enabled states. On a fresh observation, requesting visibility
and enabled state for both version selectors took 200 UTF-8 bytes of
MCP response text, vs 2,592 bytes for one two-entity `state_read`.
Both used one call and the same stored state. The entity view included
unrelated facts and omitted false disabled flags; the assertion used
the observed flags, never the omissions. This measures a narrower answer,
not total model tokens or guaranteed agent adoption.

Lean checks soundness under arbitrary consistent completions of unknown
leaves and the lower-bound rule for count thresholds. The proofs assume
correct observations. Chromium and MCP tests exercise the implementation.

## Frozen QA-ZH

Same inventory, full capture, model and relay setup as P0.1. No changes to
tasks or oracle. Use per-cell `qa_release.check_cell`, not the QA v2 gate.
Recorded tokens exclude cache reads. Reads are immediately adjacent to
actions. Steps count completed agent steps, not provider requests.

| Revision | Task | Arm | Result | Wall ms | Tokens | Calls | Steps | Eval | Reads | Errors |
|---|---|---|---|---:|---:|---:|---:|---:|---:|---:|
| 0364ac8 | ZH1 | state | pass | 113874 | 48897 | 27 | 21 | 2 | 1 | 2 |
| 0364ac8 | ZH1 | browse | pass | 58604 | 42618 | 15 | 16 | 5 | 2 | 0 |
| 0364ac8 | ZH2 | state | pass | 25709 | 20648 | 6 | 7 | 0 | 1 | 1 |
| 0364ac8 | ZH2 | browse | pass | 61439 | 41451 | 16 | 17 | 10 | 2 | 2 |
| 0364ac8 | ZH3 | state | **fail** | 53348 | 30683 | 10 | 10 | 2 | 1 | 1 |
| 0364ac8 | ZH3 | browse | pass | 98821 | 44327 | 18 | 17 | 9 | 2 | 0 |
| ba42a70 | ZH1 | state | pass | 24882 | 14403 | 5 | 6 | 0 | 1 | 0 |
| ba42a70 | ZH1 | browse | pass | 35353 | 33271 | 10 | 11 | 4 | 2 | 0 |
| ba42a70 | ZH2 | state | pass | 41406 | 23787 | 13 | 11 | 3 | 3 | 1 |
| ba42a70 | ZH2 | browse | pass | 55679 | 33897 | 10 | 11 | 4 | 2 | 1 |
| ba42a70 | ZH3 | state | pass | 39247 | 28782 | 8 | 8 | 1 | 1 | 0 |
| ba42a70 | ZH3 | browse | pass | 87133 | 39646 | 15 | 16 | 7 | 3 | 0 |

First run: 2/3 vs 3/3. All three ZH3 edits used `equals`. Two live
values and a checked property were observed under partial coverage.
All three assertions held; the checkbox click still had inconclusive
effect. All retained page values agreed with the independent oracle.
The answer gave the selected scalar rather than the full generated line,
so the strict failure stands. A regular multi-entity read also failed with
a current `state_id` and succeeded after omitting it. This motivated
accepting the ID as an optional guard, with a stale-ID negative test.
The schema now clarifies that a control check does not verify output.

The revised run passed 3/3 on both arms. One ZH3 `equals` checked the
checkbox state. No other expectation was requested. ZH2 rejected an
asserted select on a click target. State vs browse totals were 105.535
vs 178.165 s, 66,972 vs 106,814 recorded tokens, 25 vs 38 steps and
26 vs 35 calls. Both runs had clean manifests and complete usage.
The first state run cost 192.931 s including its failure. The largest
state swing was ZH1 (113.874 to 24.882 s), which used no expectations
in either run. These are different builds and individual samples. Keep
the capability for verified composition; no speedup or average inferred.
