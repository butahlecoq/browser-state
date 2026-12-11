# QA benchmark baseline

Date 2026-12-11. Suite `qa-combined-v1`, run
`~/.cache/opencode-tmp/opencode/qa-baseline4-2026-12-11/`.

## Suite

12 QA scenarios on live public demo apps, 5–15 explicit semantic steps each.
The run is separate from `live-feedback-combined-v3`:

```bash
python3 benchmarks/runners/live_feedback.py run \
  --out <dir> --suite benchmarks/tasks/qa-combined-v1.json
```

Families: login/logout, wrong password, dropdown, number input, dynamic
controls, add/remove count, dynamic loading, redirect, table sort, text-box
form, shop sort, shop checkout. Each task carries `qa_steps`; the runner renders
them in the agent prompt. The verdict is the final observable state; no hard
per-step assertions.

## Result

**12/12 both arms.** State is slower on wall (one redirect outlier), cheaper in
tokens and calls.

| Metric | State | Browse | State / browse |
|---|---:|---:|---:|
| Pass | 12/12 | 12/12 | equal |
| Wall | 523.5 s | 403.4 s | 1.30× |
| Recorded tokens | **172,539** | 211,965 | **0.81×** |
| Calls | **92** | 104 | **0.88×** |

| Task | State wall / tokens / calls | Browse wall / tokens / calls |
|---|---|---:|
| QA1 login/logout | 17.7 s / 6.7k / 3 | 39.0 s / 16.0k / 9 |
| QA2 wrong password | 24.9 / 7.9k / 5 | 26.0 / 15.8k / 7 |
| QA3 dropdown | 62.7 / 13.7k / 16 | 27.4 / 15.2k / 7 |
| QA4 number input | 34.7 / 7.4k / 6 | 37.2 / 16.6k / 10 |
| QA5 dynamic controls | 40.8 / 14.1k / 10 | 34.2 / 31.1k / 10 |
| QA6 add/remove | 22.9 / 12.3k / 5 | 33.3 / 16.7k / 11 |
| QA7 dynamic loading | 27.5 / 7.3k / 5 | 27.9 / 14.7k / 6 |
| QA8 redirect | 181.1 / 38.5k / 16 | 38.9 / 17.7k / 7 |
| QA9 table sort | 15.5 / 9.7k / 3 | 22.2 / 16.2k / 5 |
| QA10 text box | 30.7 / 15.0k / 6 | 22.6 / 15.2k / 5 |
| QA11 shop sort | 26.6 / 17.7k / 7 | 29.7 / 16.0k / 7 |
| QA12 checkout | 38.4 / 22.3k / 10 | 64.9 / 20.7k / 20 |

Excluding the QA8 redirect outlier, state wall is ~342 s, close to browse 403 s.
The two worst state cells (QA3, QA8) are the select path: the agent reads the
options, tries the visible label, the engine rejects it because only the value
is accepted, and the agent falls back to evals and key presses.

## Fixes before the baseline

- `c745b06` — QA10 oracle: demoqa renders `Name:QA Bot`, not a bare value.
- The admission probe no longer requires an `h1`–`h3`; several demo pages have
  none. A matching admit field is the readiness evidence.

## Caveats

- The apps are live public demos, not static fixtures; network and JS are real.
  No synthetic latency, bandwidth limit, or fault injection yet. That is a
  separate realism profile, not this baseline.
- One run per arm; QA8 is a large state outlier, so the aggregate is not stable.
- The verdict is final-state completion; step validation is not a gate.

## Next

`380ce3b` accepts a visible option label in select actions (issue #114). Measure
QA3/QA8 after that, then the full QA suite.

## Post-select full run

After `380ce3b` (select label) and `c745b06` (QA10 oracle), the full suite
(`qa-final`) is 12/12 on both arms:

| Metric | State | Browse | State / browse |
|---|---:|---:|---:|
| Pass | 12/12 | 12/12 | equal |
| Wall | 440.9 s | 474.1 s | **0.93×** |
| Recorded tokens | **175,465** | 202,205 | **0.87×** |
| Calls | **97** | 109 | **0.89×** |

QA8 (redirect) fell from 181.1 s / 16 calls to 37.7 s / 7; QA3 (dropdown) is
still the state outlier at 70.0 s / 17 calls. QA1 and QA12 show large
model-path variance, not oracle failures. This is the QA baseline to compare
product directions against.

## QA step primitives

Three general primitives landed after the baseline:

- `64928b6` — `state_find` (role/name/region/action to ranked candidates),
  `state_plan` items with an optional `expected`, `state_step` (act against a
  plan item and report `expected_observed`), and an automatic post-action delta.
- `2a7732b` — the automatic delta was reduced to a compact `detail` (control
  delta + URL change); the full patch is opt-in via `base_observation_id`.

The first full run (`qa-primitives`, `64928b6`) is 12/12 but worse than
`qa-final`: state **543.0 s / 214.3k / 108** versus browse 422.8 / 194.0 / 106.
The auto-delta attached an ~8 KB patch to each act, adding tokens and reasoning
without being used; QA8 also took 150.5 s on a model path that skipped the
select. `state_find` was adopted (QA3 70.0 → 36.9 s, 17 → 7 calls), `state_step`
was not used, and the plan expected text was used only as a checklist.

After the compact refinement, targeted QA1/QA5/QA8 are 33.1 / 44.5 / 61.7 s
(state) versus 41.4 / 40.2 / 46.2 s (browse). The full run on `2a7732b` is the
next record.

Conclusion: the primitives are available and low-risk, but they do not yet
produce an aggregate win. `state_find` shows the intended effect; `state_step`
needs adoption or a plan-driven runner before it can help.

## Post-primitive full run (compact)

After `2a7732b` (compact effect detail, opt-in patch) and `512bdce` (test fix),
the full suite (`qa-compact-full`) is 12/12 on both arms:

| Run | State wall / tokens / calls | Browse wall / tokens / calls |
|---|---:|---:|
| `qa-final` (no primitives) | 440.9 s / 175.5k / 97 | 474.1 s / 202.2k / 109 |
| `qa-primitives` (auto-delta) | 543.0 s / 214.3k / 108 | 422.8 s / 194.0k / 106 |
| `qa-compact-full` (compact) | **378.1 s / 178.0k / 89** | 431.3 s / 197.7k / 107 |

Ratios for the compact run: wall **0.88×**, tokens **0.90×**, calls **0.83×**.
The auto-delta regression is gone; the compact primitives improve wall and calls
over `qa-final`, with tokens essentially flat.

Adoption in the compact run:

- `state_find` in QA4, QA7, QA11;
- `state_step` once in QA7;
- plan `expected` used as a checklist.

QA3 (dropdown) fell from 70.0 s / 17 calls in `qa-final` to 37.2 s / 10; QA8
(redirect) is 34.9 s / 5. QA12 checkout is still the token outlier (42.0k) on a
long agent path, not a product failure.

This is the current QA baseline for further work.
