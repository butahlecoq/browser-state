# Live feedback v1: first paired baseline

Tracked in #94. Six real public sites; no local substitute applications.
**State 5/6, browse 6/6.** Twelve valid effective cells, including one preserved
state failure. One earlier infrastructure-invalid state attempt is recorded
separately, not hidden or retroactively promoted.

## Per-task result

Time/token columns are state / browse. Tokens are recorded input + output +
reasoning, excluding cache-read. Time is summed agent-attempt wall, not the
complete operator admission/reset/collection runtime.

| Task | State | Browse | Wall, seconds | Recorded tokens |
|---|---|---|---:|---:|
| LF1 Python 3.13 tomllib definitions | Pass | Pass | 22.053 / 15.709 | 21,374 / 17,415 |
| LF2 MDN status/header | Pass | Pass | 20.964 / 18.966 | 22,368 / 17,079 |
| LF3 Ensembl primary annotation file | Pass | Pass | 12.564 / 14.811 | 7,330 / 17,376 |
| LF4 PostgreSQL aggregate table | Pass | Pass | 13.303 / 11.630 | 9,352 / 16,236 |
| LF5 Rust 1.85 Vec methods | **Fail: state MCP process panic** | Pass | 17.202 / 18.280 | 7,212 / 16,962 |
| LF6 Wikipedia ranked mountain names | Pass | Pass | 20.631 / 12.340 | 11,435 / 17,163 |

Every pass was rechecked against its original answer and **retained actual final
page**, plus independent primary-source evidence. No claimed URL was reopened and
treated as the reached state. No manual pass overrides were needed.

## Actionable failure: LF5

State navigates successfully to the Rust `std::vec` module. Its next
`state_navigate` to the large `struct.Vec.html` page fails because the MCP
process exits with code 101:

```text
tungstenite-0.30.0/src/protocol/frame/mod.rs:236:9
assertion failed: self.in_buffer.capacity() > len
```

The final page remains reachable and the independent collector extracts `push`,
`pop`, `len`. Browse passes that same task. The model's following text says the
MCP server crashed and emits unexecuted tool-call markup rather than a final JSON
answer. The automatic reason is therefore “missing, malformed or conflicting
answer”; the retained tool error establishes the underlying process panic.

This is a **valid product-stack failure**, not website unavailability, an oracle
dispute or a success-format false negative. It was not retried. The stack trace
locates the failure in the WebSocket framing dependency; packet size, buffering
configuration and precise causation still require a minimized product-level
regression. Do not claim an identified dependency assertion is already a root-cause
fix, or add a Rust-documentation-specific workaround.

## Recorded costs

| Across the six effective attempts per arm | State | Browse |
|---|---:|---:|
| Agent wall sum | 106.717 s | 91.736 s |
| Recorded non-cache tokens | 79,071 | 102,231 |
| Cache-read tokens | 160,896 | 356,352 |
| MCP calls including errors | 21 | 23 |

The shorter state failure is included, so these totals are not a fair
successful-work efficiency ranking. On the five shared successes, state records
71,859 versus 85,269 non-cache tokens, and 89.515 versus 73.456 seconds.
One attempt per task remains a stochastic baseline, not a significance claim.

The extra invalid LF4 state attempt adds **18.878 seconds, 12,455 non-cache
tokens, 20,224 cache-read tokens and five calls**. Including that overhead, state
totals are 125.595 seconds, 91,526 non-cache tokens and 26 calls. The invalid
attempt's original evidence and usage are retained.

These are observed usage metrics, not billing totals. Site/operator probe time
and model in-flight usage are not inferred from missing data.

## Infrastructure repair and recovery

Initial series: `fce9626`; readiness/recovery repair: `a04e445`.
The original product executable is copied unchanged into recovery:
SHA-256 `71194466dd68fa1518ec07141538c04ff6b83fd0af271f3b2794000d51d2cd3a`.
Both run manifests record clean working trees, the same suite, model, limits and
shared runner helper. The runner repair itself is explicitly recorded, not
presented as an unchanged evaluator.

The first series completed seven valid cells before LF4 state was marked
invalid: its root availability probe accepted a null body before DOM readiness.
A staged-DOM regression reproduced the bug. Corrected probes require complete
document loading and body/heading evidence. Three live PostgreSQL checks then
returned the full 5,083-character chapter instead of 0/125-character captures.

Explicit recovery **retained all seven valid outcomes without model reruns**,
retried only the invalid LF4 state cell, and ran the four unstarted LF5/LF6
cells. The invalid original remains separate. LF5's genuine failure was never
replaced or retried.

## Evidence and how to use this baseline

Public: `benchmarks/results/live-feedback-v1-baseline/` contains the exact
scoreboard, version/hash manifest, curated final-page values and raw SHA/size
receipts for both original directories. Private originals remain ignored.
Publication is reproducible with `benchmarks/runners/publish_live_feedback.py`.

The active workflow and admission contract are in
[`benchmarks/live-feedback-v1.md`](../../benchmarks/live-feedback-v1.md).
The new gate is intentionally narrower than the historical travel/menu/purchase
suite: read-only reference navigation and extraction. **Do not compare these
scores or token ratios to the previous 14-task series as a product improvement**;
the tasks changed and the product binary did not.

The immediate next iteration has a concrete target: reproduce the general
WebSocket process panic offline, fix it without site rules, run LF5 as a fast
paired signal, then rerun the complete frozen gate as a separately labeled series.
Complex forms, transactional boundaries and broad real-world transfer remain
unmeasured here; adding them requires equally verifiable admission.
