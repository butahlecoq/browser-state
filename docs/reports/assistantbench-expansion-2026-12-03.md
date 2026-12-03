# AssistantBench expansion: four hard tasks, first native-vs-state pass

Issue: [#68 S6.38](https://github.com/butahlecoq/browser-state/issues/68)

This adds four hard information-synthesis tasks from the AssistantBench dev
split, so the measured matrix is six travel tasks plus four benchmark tasks:
**10 tasks total**. It is a separate block, not an official AssistantBench
score and not part of the travel 18-pair claim.

## Why AssistantBench

WebVoyager is widely solved and mostly shallow. AssistantBench's published
results put the best system at 25.2% accuracy, and its tasks require planning
across several pages and combining facts. The dev split publishes reference
answers and gold URLs, so a deterministic operator oracle is possible without
putting the answer in the agent context.

The tasks are adapted in three ways only: the start URL is a named site root,
the answer is normalized to `{ "answer": ... }`, and the oracle is deterministic.
The task text stays close to the published dev task.

## Task set

| Id | Source | Start | Question | Oracle |
|---|---|---|---|---|
| AB1 | `2aa5dd83…` | `https://www.wunderground.com` | Seattle first-week-of-September rain probability, 2020–2023 | 14.2% |
| AB2 | `e2dc3a6b…` | `https://www.wunderground.com` | Chicago New Year's Eve snow likelihood, 2014–2023 | 30% |
| AB3 | `291b53e6…` | `https://ftp.ensembl.org/pub/` | Most recent beluga GFF3 link on 20/10/2020 | release-101 GFF3 URL |
| AB4 | `cca4776d…` | `https://www.apple.com/leadership/` | Apple board members without C-suite roles when they joined | Wanda Austin, Ron Sugar, Sue Wagner |

The hidden answers live in each `oracle.js`; the agent sees only `task.json`'s
goal. The bundle loader test checks that the oracle is not serialized into the
agent-facing spec.

## Setup

- **State arm:** `scripts/live_compare.py --backend state`, persistent profile
  `/tmp/browse-profile-key-1796034493`, extensions disabled. Profile reuse is a
  reset limitation, not a fresh context.
- **Browse arm:** official `@opencode/browse` 0.1.5, paired headless Chromium,
  tab-level reset. No local browse patches.
- Same model (`opencode-go/deepseek-v4.1-flash`), same task text, 1800 s cap,
  10M-token and 1000-action operator limits.
- Success is the bundle oracle, not the travel grounded-name smoke.
- Each task was run once per arm. This is a smoke, not a paired series.

## Results

| Task | Arm | Wall | Steps | Actions | Tokens | Answer | Oracle |
|---|---|---:|---:|---:|---:|---|---|
| AB1 | state | 153.2 s | 22 | 8 | 65,132 | `10.7%` | fail |
| AB1 | browse | 797.9 s | 148 | 79 | 152,330 | `10.7%` | fail |
| AB2 | state | 491.7 s | 77 | 32 | 224,006 | `40%` | fail |
| AB2 | browse | 621.1 s | 163 | 87 | 116,521 | `30%` | pass |
| AB3 | state | 168.0 s | 20 | 8 | 40,269 | release-101 GFF3 URL | pass |
| AB3 | browse | 118.1 s | 36 | 17 | 66,126 | release-101 GFF3 URL | pass |
| AB4 | state | 638.5 s | 71 | 23 | 214,985 | Wanda Austin, Ron Sugar, Sue Wagner | pass |
| AB4 | browse | 366.9 s | 50 | 20 | 67,399 | Wanda Austin, Ron Sugar, Sue Wagner | pass |

Raw records:

- `docs/reports/assistantbench-ab1-state-2026-12-03.json`
- `docs/reports/assistantbench-ab1-browse-2026-12-03.json`
- `docs/reports/assistantbench-ab2-state-2026-12-03.json`
- `docs/reports/assistantbench-ab2-browse-2026-12-03.json`
- `docs/reports/assistantbench-ab3-state-2026-12-03.json`
- `docs/reports/assistantbench-ab3-browse-2026-12-03.json`
- `docs/reports/assistantbench-ab4-state-2026-12-03.json`
- `docs/reports/assistantbench-ab4-browse-2026-12-03.json`

## Oracle checks

The AB1 and AB2 reference values were re-derived from the Wunderground daily
tables, not just copied from the benchmark:

- AB1: 4 rainy days out of 28 (2022-09-03, 2023-09-03, 2023-09-04,
  2023-09-07), `4 / 28 = 14.29%`, recorded as 14.2.
- AB2: snow conditions on 2015-12-31, 2019-12-31, and 2023-12-31,
  `3 / 10 = 30%`.

The oracle evaluator was also checked with wrong, partial, and missing answers:
`14.2%` passes AB1 while `15.0%` and no answer fail; `30%` passes AB2 while
`31.67` fails; the release-101 URL passes AB3 while release-102 fails; all three
Apple names pass AB4 while the two-name list fails. These checks are operator
side only; the oracle text never enters the session.

## What this shows

- The four tasks are runnable on both surfaces, but they are genuinely harder:
  two weather-synthesis tasks require reading many daily/monthly rows; the
  archive task requires date/version reasoning; the Apple task requires
  joining board membership with career histories.
- Browse completed **3/4** tasks and state **2/4**. On the two tasks state
  missed, the failure was reasoning/coverage, not a harness crash: AB1 both
  arms missed the 2023-09-07 snow/rain row; AB2 state counted 4 snow years
  instead of 3.
- On the two tasks both arms solved, browse was faster on AB4 (367 s vs 639 s)
  and AB3 (118 s vs 168 s), and used fewer tokens on AB4 (67k vs 215k); state
  used fewer tokens on AB3 (40k vs 66k).
- The expansion validates the earlier operational pattern on harder tasks:
  browse is more economical and more reliable on this small sample, while state
  can still solve multi-page synthesis tasks when the facts are projected.

## Caveats

- n=1 per task per arm; no paired order, no repetition, no statistical claim.
- The state arm reused a persistent profile; browse reused a paired tab. Both
  are reset limitations.
- Headless browse extension + CDP pairing is not the normal desktop flow.
- AB1/AB2 are historical but the site presentation can change; the oracle values
  were re-derived on 2026-12-03.
- AB3 and AB4 reference answers come from the AssistantBench dev split; the
  harness and oracle are ours, so this is not an official AssistantBench score.
- The final-page text is not used for AB success; the oracle trusts the reported
  answer. A model that guesses the expected value would pass. The travel
  grounded-name check is stricter on that axis.

## Next

1. Run a second repetition and alternate arm order for AB1–AB4.
2. Add a page-grounded check for AB3/AB4 so an ungrounded answer cannot pass.
3. Add one more AB task only if a named uncertainty remains; do not add tasks
   just to grow the matrix.
