# Observation budget: from 786 KB to 130k tokens

Date 2026-12-11. Suite `live-feedback-combined-v3`, SHA-256
`c5a4b156b9dda8def5117f396cef161d67a117188882876902824eb58fc41210`.
Product commit `531234e`. Complete valid pairing: 22/22 cells.

This is the Path C0 slice from `docs/state-directions-2026-12-10.md`: bound the
observation before changing capture. Issues #104 and #105.

## Result

**11/11 both arms.** State now uses 27% fewer recorded tokens than browse and
the same number of calls; wall is still 1.13x.

| Metric | State | Browse | State / browse |
|---|---:|---:|---:|
| Pass | 11/11 | 11/11 | equal |
| Wall | 250.4 s | 220.7 s | 1.13x |
| Recorded tokens | 129,997 | 177,428 | **0.73x** |
| Tool calls | 53 | 53 | 1.00x |

Previous post-projection run on `733e9c1`: state 290.1 s / 257,926 / 59 versus
browse 237.3 s / 174,158 / 56. Tokens fell 50% and wall 14%.

| Task | State wall / browse | State tokens / browse | Calls state / browse |
|---|---:|---:|---:|
| LF1 | 15.8 / 13.9 s | 27.5 / 16.2 k | 4 / 4 |
| LF2 | 18.2 / 20.1 s | 16.4 / 15.4 k | 4 / 4 |
| LF3 | 18.2 / 15.5 s | 8.4 / 15.3 k | 4 / 4 |
| LF4 | 15.4 / 15.1 s | 7.2 / 14.8 k | 2 / 3 |
| LF5 | 33.9 / 25.2 s | 10.9 / 20.1 k | 5 / 5 |
| LF6 | 19.3 / 13.7 s | 9.8 / 19.3 k | 4 / 2 |
| HF1 | 34.1 / 23.5 s | 9.8 / 15.0 k | 9 / 6 |
| HF2 | 13.5 / 22.3 s | 4.9 / 15.2 k | 3 / 6 |
| HF3 | 28.7 / 16.7 s | 9.0 / 14.0 k | 8 / 4 |
| HF4 | 23.1 / 16.4 s | 9.8 / 14.9 k | 7 / 5 |
| HF5 | 30.3 / 38.5 s | 16.2 / 17.3 k | 3 / 10 |

State wins tokens on 9 of 11 tasks, loses on LF1 and LF2. Wall is mixed: state
wins HF2, HF5, LF2, and ties LF4; the loss is concentrated in call-heavy tasks
(HF1, HF3, HF4, LF6).

## What changed

1. `95e5153` — entity action lists capped at 24 with `actions_omitted` and a
   `state_expand` fetch path; computed names clipped at 200 characters.
2. `1d6dfcd` — omission ledgers above 24 entries grouped by kind and reason with
   preserved counts and query relevance.
3. `3af2f1e` — action search ignores label/text fields above 400 characters, so
   a page container cannot make every descendant action match.
4. `8479f01` — term entities get a bounded 400-character section digest from the
   nearest `section`/`article`/`details`, computed once per section.
5. `531234e` — the section digest is not repeated on action lines.

## LF5 progression

| Stage | Wall | Tokens | Calls | Evals |
|---|---:|---:|---:|---:|
| v3 post-projection | 47.5 s | 74.2 k | 8 | 3 |
| action cap + name clip | 57.5 s | 52.1 k | 11 | 8 |
| ledger aggregation | 48.7 s | 46.2 k | 6 | 0 |
| search field bound | 74.2 s | 25.2 k | 16 | 6 |
| section digest | 54.5 s | 26.9 k | 11 | 0 |
| full suite (`531234e`) | 33.9 s | 10.9 k | 5 | 0 |

The first measurement found the real payload bomb: a page-level entity returned
2,969 actions (786 KB of JSON) and one computed name reached 236,926 characters.
The client truncated the response at 50 KB, the next model step reported 40,413
input tokens, and the agent fell back to DOM evals. The compact navigate ledger
alone was 489,669 bytes.

## Caveats

- Wall is model- and host-sensitive. The same browse arm ranged 21–38 s across
  LF5 runs; do not read a single wall delta as a product effect.
- The first full-suite attempt (`lf-combined-v3-c6-2026-12-11`) stopped at
  admission because the first Wikipedia probe for LF6 returned an error page;
  no cell started. The rerun is the recorded series.
- LF1 still spends 27.5k tokens against 16.2k browse and is the next token
  target.
- HF1/HF3/HF4/LF6 still use more calls than browse; live AX control state
  (#106) is the next experiment.

## Evidence

- Run: `~/.cache/opencode-tmp/opencode/lf-combined-v3-c6b-2026-12-11/`.
- Manifest: product commit `531234e`, suite SHA above, model
  `opencode-go/deepseek-v4.1-flash`, 420 s / 60 turns / 1M tokens.
- CI for `531234e`: `48651192781` green.
- Admission invalid: `lf-combined-v3-c6-2026-12-11/admission.json`.

## Follow-up: live AX state, effect verification, and variance

After the recorded series:

- `d6e0e6b` projects live AX `checked`/`selected`/`expanded`/`pressed`/`value` into entity facts (#106).
- `5d8e87e` verifies a stateful control change after dispatch and reports `effect: satisfied` with `checked false -> true` (#108).
- `fb3e142` made compact navigation the default (#107). The `c8` suite regressed
  state to 302.0 s / 160.6k tokens / 66 calls (LF2 16.4k → 42.6k, LF1 4 → 8
  calls), so it was reverted in `43e10e4`.

The `c9` suite on `43e10e4` (C7 + C9, no C8) is 11/11 state and 10/11 browse
(HF5 browse failed its own structured answer):

| Metric | State | Browse |
|---|---:|---:|
| Wall | 267.5 s | 199.4 s |
| Recorded tokens | 165,165 | 168,856 |
| Calls | 63 | 49 |

The aggregate did not improve, but the per-task effect of live AX state is
clear where it applies:

| Task | Before (`c6b`) | After (`c9`) |
|---|---:|---:|
| HF4 | 23.1 s / 9.8k / 7 calls / 3 evals | **12.7 s / 9.0k / 3 calls / 0 evals** |
| HF1 | 34.1 s / 9.8k / 9 calls / 4 evals | 25.9 s / 6.9k / 6 calls / 3 evals |
| HF3 | 28.7 s / 9.0k / 8 calls | 27.6 s / 8.2k / 8 calls |

The rest is model-path variance, not a product effect. A targeted repeat on the
same `43e10e4` binary gave LF2 **20.1 s / 16.8k / 4 calls**, versus 40.5 s /
31.4k / 10 calls in the `c9` suite; LF5 gave 30.2 s / 26.7k / 6 versus 30.2 s /
19.3k / 5. One run per configuration is not enough to attribute 10–30% aggregate
deltas. The `c6b` token result (0.73× browse) and the `c9` parity result are both
within that uncertainty until the suite is repeated.

Next: repeat the suite on a fixed commit and report means; then target the
remaining verification evals (HF1 3, HF5 5), not the projection.

## Repeat run and the honest comparison

`c10` is a second full run of the same `43e10e4` configuration:

| Run | State wall / tokens / calls | Browse wall / tokens / calls | Quality |
|---|---:|---:|---|
| `c6b` (`531234e`) | 250.4 s / 130.0k / 53 | 220.7 s / 177.4k / 53 | 11/11 both |
| `c9` (`43e10e4`) | 267.5 s / 165.2k / 63 | 199.4 s / 168.9k / 49 | state 11/11, browse 10/11 |
| `c10` (`24c77b4`, same binary) | 238.5 s / 155.5k / 61 | 190.1 s / 174.1k / 46 | state 11/11, browse 9/11 |

Means: state **253.0 s / 160.3k / 62**, browse **203.4 s / 173.5k / 49**.
State uses 0.92× browse tokens and has not lost a cell in these runs; browse
failed LF1 and HF5 in two of the last three runs. State is still 1.24× slower
and makes 1.26× more calls.

`c6b` remains the best token run (0.73×) but is one sample; the repeat mean is
the honest figure. The remaining gap is call count on action tasks, not
projection or capture: HF3 10 vs 4, HF5 11 vs 5, LF6 4 vs 2 in `c10`. The agent
still evals to confirm select and flash state, and the select action path
(fill/first attempt/End key) is inefficient.

No overtake is claimed. Next experiments: make the select action accept a label
or value in one call and return the observed domain; make the post-submit flash
text a first-class text result; then repeat the suite.

## Batch entity read

`state_read` now accepts `entity_ids` (1..32). On LF6 the agent replaced three
reads with one:

| LF6 | Wall | Tokens | Calls |
|---|---:|---:|---:|
| `c10` | 18.5 s | 23,872 | 4 |
| batch read (`2db0f31`) | 17.4 s | **9,866** | **2** |

This matches browse's two calls and removes 14k tokens from the task.

## Final series: bounded full snapshot and definition terms

`c18` on `b75bc5c` is the best recorded series:

| Metric | State | Browse | Ratio |
|---|---:|---:|---:|
| Pass | **11/11** | 10/11 (LF1 failed) | state better |
| Wall | 238.6 s | 235.7 s | **1.01×** |
| Recorded tokens | **130,826** | 177,731 | **0.74×** |
| Calls | **59** | 62 | **0.95×** |

State matches browse wall within 1.2%, uses 26% fewer tokens and 5% fewer
calls, and passes every cell while browse failed LF1 on a structured answer.

Changes in this series:

- `a195986` — the full compatibility snapshot bounds `entities` and `actions`
  at the requested cap and each entity action-id list at `MAX_ENTITY_ACTIONS`,
  with explicit omitted counts and a fetch hint (#111).
- `9cddfa8` — `dt` is an entity root and carries a bounded `definition` fact
  from the next sibling `dd` (#110).
- `b75bc5c` — a `dt` signature keeps the identifier as `label`/`text` and puts
  the parameter list in a separate searchable `signature` fact; this fixed LF1
  returning `tomllib.load(fp, ...)` instead of `tomllib.load`.

LF1 now passes at 18.4 s / 17.3k / 5 calls in `c18` (browse failed the cell).
The remaining per-task wall losses are HF3 (24.7 vs 18.4), LF2 (23.6 vs 16.2),
LF5 (28.4 vs 15.1), and HF1 (23.8 vs 19.8); the wins are HF2, HF4, HF5, LF1,
LF3, LF4, and LF6.

One run remains one sample; the earlier repeat mean (state 253.0 s / 160.3k /
62 versus browse 203.4 s / 173.5k / 49) is the conservative comparison. `c18`
shows the current configuration can reach wall parity while staying below
browse tokens and calls.

## Repeat statistics (four full runs)

The final configuration was run four times: `c18` plus `stats-r1`, `stats-r2`,
`stats-r3`. All are the same code (`b75bc5c`; later commits are docs/tests only).

| Run | State pass | State wall | State tokens | State calls | Browse pass | Browse wall | Browse tokens | Browse calls |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| c18 | 11/11 | 238.6 s | 130,826 | 59 | 10/11 | 235.7 s | 177,731 | 62 |
| r1 | 11/11 | 269.1 s | 139,122 | 55 | 11/11 | 309.7 s | 180,965 | 66 |
| r2 | 11/11 | 307.9 s | 148,236 | 64 | 10/11 | 272.5 s | 175,318 | 68 |
| r3 | 11/11 | 297.6 s | 134,691 | 48 | 11/11 | 254.3 s | 187,549 | 56 |

| Mean | State | Browse | State / browse |
|---|---:|---:|---:|
| Pass | **44/44** | 42/44 | state better |
| Wall | 278.3 s | 268.0 s | **1.04×** |
| Tokens | **138,219** | 180,391 | **0.77×** |
| Calls | **56.5** | 63.0 | **0.90×** |

Median wall: state 283.3 s, browse 263.4 s (1.08×). State won wall in one of
four runs (r1: 269 vs 310); the ranges overlap (state 239–308, browse 236–310).
Browse failed LF1 in two runs; state lost no cell.

The stable result is **quality, tokens, and calls**: state never exceeded 148k
tokens while browse never went below 175k, and state used fewer calls in the
mean. Wall is a statistical tie with a small state penalty, not the earlier
1.2–1.3× gap. Four runs are enough to stop claiming a token win from one lucky
sample; a paired per-task breakdown would be needed to claim a wall win.
