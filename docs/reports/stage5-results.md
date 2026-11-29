# Stage 5 results (scripted baseline)

Status: **insufficient live data for H4–H7**. This report records the runs the
repository can execute today. It is not a model comparison and does not claim a
task-quality advantage.

## Scope

- Task: `stage1-orders` (approve order 1042, then reset verification).
- Adapter: direct CDP, local Chromium.
- Executor and success oracle: identical in every mode.
- Model: none; the policy is the scripted baseline.
- Runs: one per mode, O0–O4.
- Manifest: the run trace pins adapter, Chromium, model (`none`), transport,
  projection, and policy. A full live manifest still requires the model, base
  instructions, viewport, locale, input profile, capture profile, budgets,
  retained versions, refresh policy, compaction threshold, and tradeoff.

Reproduce with:

```bash
mise exec -- cargo test -p state-eval --test stage5_modes -- --nocapture
```

## Per-mode results

| Mode | Success | Tokens | Reads | Expansions | Queries | Patches | Lost bases | Resyncs |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| O0 full | 1/1 | 0 (no lazy delivery) | 0 | 0 | 0 | 0 | 0 | 0 |
| O1 overview+expand | 1/1 | 1118 | 3 | 2 | 0 | 0 | 0 | 0 |
| O2 entity/query | 1/1 | 1849 | 3 | 0 | 1 | 0 | 0 | 0 |
| O3 delta | 1/1 | 2956 | 4 | 0 | 1 | 1 | 0 | 0 |
| O4 delta+lazy | 1/1 | 2225 | 4 | 2 | 0 | 1 | 0 | 0 |

All modes reached the same oracle and reset verification. O3/O4 applied one
patch with zero desync and zero lost bases. O0 reports zero delivery tokens
because it bypasses the lazy delivery layer; its comparison is therefore a
lower bound on O0 cost, not a like-for-like token count.

## Raw per-run outcomes

Each row is one task outcome; none is averaged into a success rate:

| Mode | Task | Success | Tokens | Reads | LLM rounds | Grounding errors | Missed facts | Wrong args |
|---|---|---|---:|---:|---:|---:|---:|---:|
| O0 | stage1-orders | yes | 0 | 0 | 0 | 0 | 0 | 0 |
| O1 | stage1-orders | yes | 1118 | 3 | 0 | 0 | 0 | 0 |
| O2 | stage1-orders | yes | 1849 | 3 | 0 | 0 | 0 | 0 |
| O3 | stage1-orders | yes | 2956 | 4 | 0 | 0 | 0 | 0 |
| O4 | stage1-orders | yes | 2225 | 4 | 0 | 0 | 0 | 0 |

## Hypothesis verdicts

| Hypothesis | Verdict | n | Basis |
|---|---|---:|---|
| H4 compact semantics keep needed facts | insufficient data | 5 | the scripted policy does not exercise model decisions |
| H5 entities/actions improve decisions | insufficient data | 5 | no wrong-target or grounding comparison exists |
| H6 deltas beat repeated full observations | insufficient data | 5 | one task; O3 used more tokens than O2 here, but no live pair |
| H7 lazy observation improves outcomes | insufficient data | 5 | no model outcome comparison |

H1–H3 are covered by the replay comparison (`crates/eval/src/replay.rs`), not by
this report.

## Default mode

**Default: O0 full.** The choice is a conservative insufficient-data decision,
not a quality win. No live task set supports switching to O1–O4, and a cheaper
mode that loses one task is a regression. Unsupported optimizations are not
enabled by default. O3/O4 remain available for evaluation.

## What is still blocked

Live H4–H7 results require the user-supplied task set with success oracles,
reset procedures, and a model/agent harness. Without them this report cannot
justify a different default by task quality.
