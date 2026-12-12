# State-first default — full QA run

Measured 2026-12-12 on `qa-combined-v1` (12 natural-language tasks), both arms,
same model, Chromium, limits, and oracles. Product commit `d0345d3`. The unified
server ran **without** `--browse-compat`, so the catalog was state-first.
Raw rows: [`qa-state-first-2026-12-12.json`](qa-state-first-2026-12-12.json).

```bash
python3 benchmarks/runners/live_feedback.py run \
  --suite benchmarks/tasks/qa-combined-v1.json
```

## Result

| Arm | Pass | Wall | Input tokens | Calls | Tool surface |
|---|---|---|---|---|---|
| browser-state (state-first) | **12/12** | 273.8 s | 143 079 | **70** | 70 state, 0 browse |
| browse | **12/12** | 510.0 s | 204 328 | 120 | browse only |

24/24 valid cells, `complete_valid_pairing: true`, no lost task.

The state-first arm is **1.86× faster**, uses **30% fewer input tokens**, and
makes **42% fewer tool calls**. Every call was a `state_*` call:
`state_navigate`, `state_observe`, `state_find`, `state_act`,
`state_act_batch`, `state_expand`, `state_entities`, `state_read`, `state_wait`,
`state_eval`, `state_snapshot`. Zero `browse_*` calls.

That is the behavioural requirement: the agent works like browser-state, not
like browse. The browse-shaped surface still exists, but only behind
`--browse-compat`.

## Per task

| Task | State | Wall | Calls | Browse | Wall |
|---|---|---|---|---|---|
| QA1 login/logout | pass | 19.7 s | 7 | pass | 32.3 s |
| QA2 wrong password | pass | 14.8 s | 3 | pass | 23.7 s |
| QA3 dropdown | pass | 16.7 s | 5 | pass | 34.1 s |
| QA4 number field | pass | 25.3 s | 6 | pass | 32.4 s |
| QA5 enable/disable | pass | 29.5 s | 8 | pass | 34.8 s |
| QA6 add/remove | pass | 20.2 s | 6 | pass | 34.6 s |
| QA7 dynamic load | pass | 24.1 s | 6 | pass | 32.6 s |
| QA8 redirect | pass | 28.1 s | 6 | pass | 157.4 s |
| QA9 table sort | pass | 14.9 s | 3 | pass | 31.5 s |
| QA10 text-box form | pass | 16.2 s | 3 | pass | 22.3 s |
| QA11 shop sort | pass | 23.8 s | 6 | pass | 26.2 s |
| QA12 shop checkout | pass | 40.6 s | 11 | pass | 48.0 s |

## What changed since the previous run

The previous full run exposed both surfaces and the agent chose browse-shaped
calls for 77/144 calls. That was the wrong behaviour. This run:

- default catalog is `state_*` only;
- `browse_*` requires `--browse-compat` and is a thin map over `state_*`;
- the agent used 70 state calls and no browse calls;
- completion is unchanged (12/12) and cost is lower.

The earlier report is kept as history:
[`qa-merge-2026-12-12.md`](qa-merge-2026-12-12.md).

## Regression evidence

- `cargo test --workspace` — green.
- `cargo clippy --workspace --all-targets -- -D warnings` — green.
- `cargo fmt --all --check` — green.
- `scenarios` — 14/14, including `one_engine_owns_separate_tabs` and the
  opt-in compat scenario.

## Boundaries

- One 12-task suite is not a universal ranking.
- Same-tab simultaneous attach is a swap, not a coexist.
- The stock browse `execute` sandbox is not in the default surface; the granular
  compat catalog is opt-in.
- The browse fork is a plan (ADR 0005), not a claim that upstream browse already
  runs the state engine.
