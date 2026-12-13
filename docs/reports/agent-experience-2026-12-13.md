# M5 — action contracts and agent friction

Issues #203 and #205. Product `81ad5f1`; runner `e5838a7`.

## What changed

The [historical v1 run](qa-cursors-2026-12-13.md) had two missing fill
values, an unsupported batch operation, a repeated action ID, a missing
evaluation state ID and ambiguous expand arguments. Structured actions
and bounded surfaces now expose required input. Single and batch schemas
share the same operation and value instructions. Stale handles point to
stored-state recovery.

The new dispatch probe failed before the change: `operation: false` on
the second batch item silently selected the default and sent input.
Malformed operation types now reject the whole request before dispatch.
The check also covers null, integer and unsupported string variants.
Normal per-item preparation failures still permit partial execution.

Chromium reproduced `observed_value: null` for a fill inside a list item
containing two fields. Verification was using facts on the owning entity.
The regression now checks the original node, including an unchanged sibling.
On the public HF2 number input, the same private-browser probe as in
[M4](mirror-2026-12-13.md) now reports `42`, `satisfied`, `value changed`
and partial page coverage. An independent live property read returned
`42`. Duplicate AX nodes still limit page coverage.

## Measurement protocol

QA v2 uses 24 tasks on eight hosts; state and browse alternate first
position on one dedicated Chromium endpoint. The model sees only the
natural-language goal and answer shape. The runner checks the submitted
answer and the retained browser page independently of the agent. This
does not verify all intermediate steps. The browse relay has a local
origin-allowlist patch, so this is not evidence for untouched stock browse.

Three admission attempts stopped before any agent ran: the W3C page
for QA20 twice and QA19 once did not produce the required initial control.
A later independent probe found the expected control. The runner now
allows one additional double check of unavailable sources after the full
sweep, preserving the original invalid admission. Valid passes and failures
cannot be replaced by recovery.

Count recorded input + output + reasoning, excluding cache reads. Tool
errors are calls with error status, not necessarily argument errors.
Follow-up reads are adjacent action → read/observe/eval pairs as defined
in `benchmarks/runners/qa_release.py`; a read can be useful. Internal JS
operations are not individual MCP calls.

## Historical controls

Recomputed from frozen `8eb7b14` v1 cells with the same counters. Restrict
historical comparisons to the eleven unchanged task definitions (QA1–7,
QA9–12); QA8 changed. Order, browser conditions, model variability and all
product changes since the baseline confound attribution.

| v1 unchanged tasks | Pass | Wall s | Recorded tokens | Calls | Tool errors | Eval | Follow-up reads |
|---|---:|---:|---:|---:|---:|---:|---:|
| state | 11/11 | 258.266 | 176,970 | 79 | 5 | 20 | 15 |
| browse | 11/11 | 307.862 | 314,095 | 107 | 1 | 21 | 22 |

| v2 unchanged tasks | Pass | Wall s | Recorded tokens | Calls | Tool errors | Eval | Follow-up reads |
|---|---:|---:|---:|---:|---:|---:|---:|
| state | 11/11 | 276.956 | 189,284 | 77 | 2 | 15 | 11 |
| browse | 11/11 | 380.671 | 328,446 | 111 | 0 | 22 | 26 |

State had fewer errors and follow-up reads on the unchanged subset but
used more time and tokens than the historical run.

## Full QA v2 result

[Per-cell measurements and hashes](agent-experience-2026-12-13.json).
Local paired run on `e5838a7`, model `opencode-go/deepseek-v4.1-flash`.
QA20 passed both fresh source checks on its second admission. All 48
attempts were scored once. No invalid cells or unsupported passes on
replay. The local run is separate from the pending dedicated CI run.

| Arm | Strict pass | Wall s | Recorded tokens | Calls | Tool errors | Eval | Follow-up reads |
|---|---:|---:|---:|---:|---:|---:|---:|
| state | 21/24 | 723.079 | 499,139 | 219 | 5 | 44 | 41 |
| browse | 21/24 | 814.396 | 731,280 | 240 | 4 | 53 | 59 |

State was faster in 18 pairs. Median task wall was 27.086 vs 32.741 s;
the 21 shared passes took 609.977 vs 710.361 s. The full-series wall
sum was 11.2% lower and recorded tokens 31.7% lower for state. These
are sample differences, not an estimate of a general speed advantage.
Wall sums exclude admission, reset and operator evidence collection.

Both arms failed the same exact-answer checks despite matching retained
final browser evidence. QA13 returned the full counter label rather than
the requested extracted digit. QA14 and QA23 returned a string rather
than a JSON number. The runner presents string placeholders even for
numeric count fields. Correct the shape in a new series; do not rescore v2.

Remaining state errors: two invalid operation overrides (QA15, QA18),
missing select/fill values (QA3, QA4) and missing eval state ID (QA22).
The hints did not eliminate these errors. They remain useful test cases
for reducing the choices an agent must make.
