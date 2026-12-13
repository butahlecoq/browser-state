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
