# P3.1 — predicate wait progress (#243)

The [21 paired tasks](post-roadmap-qa-2026-12-13.md) included 75
captures over three waits consuming 21 s. None of the three proves
that a future sample cannot satisfy the predicate: QA7 had partial
coverage, QA11 a currently unavailable target, QA9 a false comparison.
Do not count those 21 s as removable. Two `contains` requests passed
`text` and one `state_read` mixed selectors with `expect`. Clarify the
forms without silently changing the requested predicate.

## Controlled Chromium comparison

Hypothesis: distinguish immutable gaps from transient observations
before spending the full wait budget. Compare the `84aaa09` harness
with the new wait logic, using the same two-second deadline on a data
page with a live text input and button. Times are `wait.elapsed_ms`
and exclude dispatch and setup. One measurement per case, no model.

| Case | Old captures / ms | New captures / ms | Both statuses |
|---|---:|---:|---|
| Enabled, ID absent at baseline | 10 / 2000 | 1 / 6 | inconclusive |
| Changed, original checked fact absent | 11 / 2000 | 1 / 5 | inconclusive |
| Original input detached by click | 11 / 2000 | 8 / 2000 | inconclusive |
| Known value differs from requested value | 11 / 2000 | 11 / 2000 | timeout |
| Same input reattached after 800 ms | 7 / 936 | 6 / 816 | satisfied |

The reattachment timing depends on sampling phase. Backoff can miss
shorter transients or detect them later. No speed claim from that row.
The committed Chromium test also changes the reattached input under an
OR with an impossible alternative. The unknown branch does not block
the positive witness. MCP tests reject malformed requests before input.
Lean checks polarity propagation; TLC rejects both premature stopping
and needless polling of immutable gaps.

## Frozen QA-ZH (`e960990`)

Clean manifest, verified suite and binary digests, same QA-ZH v1 and
`opencode-go/deepseek-v4.1-flash`. Independent `qa_release.check_cell`
replay passed all six cells.

| Task | Arm | Wall ms | Recorded tokens | Calls | Steps | Eval | Adjacent reads | Errors |
|---|---|---:|---:|---:|---:|---:|---:|---:|
| ZH1 | state | 56094 | 18000 | 10 | 8 | 0 | 1 | 1 |
| ZH1 | browse | 61100 | 35217 | 13 | 14 | 4 | 2 | 0 |
| ZH2 | state | 33498 | 25026 | 9 | 9 | 3 | 2 | 0 |
| ZH2 | browse | 53150 | 22362 | 15 | unknown | 7 | 2 | 2 |
| ZH3 | state | 46647 | 37480 | 14 | 13 | 2 | 2 | 1 |
| ZH3 | browse | 85272 | 43089 | 9 | 10 | 2 | 1 | 0 |

State vs browse: 136.239 vs 199.522 s and 33 vs 37 calls. ZH2 browse
had a retry between two step starts. `qa_steps.measurements` rejected
the unpaired markers; token totals may omit retry work. Do not compare
aggregate steps. State took longer than the previous 124.151 s run.
Three one-shot assertions held, no waits were requested. This provides
no causal evidence of live wait savings.

ZH3 rejected a select assertion on a click target. ZH1 submitted
`contains` with only `value`, missing the original hint for `text`.
After freezing, the same correction hint was extended to all malformed
top-level `contains` requests. Both shapes are checked in MCP tests,
with no change to dispatch or the accepted grammar.
