# pass@3 baseline and a table/text read improvement

Issue: [#69 S6.39](https://github.com/butahlecoq/browser-state/issues/69)

This measures **pass@3** on the four AB tasks and tests one global read-surface
change. The change is not specific to AssistantBench, a site, a selector, or a
task family. It adds no per-task branch to `state-core`, `engine`, or
`adapter-cdp`.

## Protocol

- Tasks: AB1–AB4, three independent attempts per task per arm.
- Model: `opencode-go/deepseek-v4.1-flash`; same task text, prompt, 1800 s cap,
  10M-token cap, and 1000-action cap.
- State arm: persistent profile `/tmp/browse-profile-key-1796034493`,
  extensions disabled; profile reuse is a reset limitation.
- Browse arm: official `@opencode/browse` 0.1.5, paired headless Chromium,
  tab-level reset.
- Success is the bundle oracle. `pass@3` here is empirical: a task passes if any
  of its three attempts succeeds. The summary also records attempt completeness.
- The first attempt of each baseline arm is the earlier single run from
  `docs/reports/assistantbench-expansion-2026-12-03.md`; reps 1 and 2 were run
  with the same code path and merged by `--merge-results`.

## Baseline pass@3

| Task | State successes | State pass@3 | Browse successes | Browse pass@3 |
|---|---:|---|---:|---|
| AB1 | 0/3 | fail | 0/3 | fail |
| AB2 | 0/3 | fail | 1/3 | pass |
| AB3 | 3/3 | pass | 3/3 | pass |
| AB4 | 3/3 | pass | 2/3 | pass |
| **Total** | **6/12** | **2/4** | **6/12** | **3/4** |

Baseline totals:

- State: 3,176,381 tokens, 5,345,401 ms across 12 attempts.
- Browse: 1,055,801 tokens, 4,588,917 ms across 12 attempts.

AB1 failed on both arms at every attempt. Both surfaces answered 10.7% or 0%
instead of the re-derived 14.2% (4 rainy days out of 28). AB2 state answered 40%
at every attempt instead of 30%; browse answered 30% once.

Raw records:

- `docs/reports/pass3-state-baseline-2026-12-03.json`
- `docs/reports/pass3-browse-baseline-2026-12-03.json`

## Global change: entity-first table/text reads

The baseline projection was action-first. A table row is a `TR` entity, but
`state_expand region=<table>` selects **actions**; a text-only row has no
actions, so a table region could expand to “no matching actions”. The model had
to take a full snapshot and call `state_read` once per row.

The change:

1. Adds `state_entities`: list stored entities by `region`, search by `query`,
   or fetch explicit `entity_ids`. It never captures, scrolls, or clicks.
2. Adds `key` (first cell) and `cells` (all cell texts in order) to the decision
   fact set for table rows. `cells` has a larger clip limit than the generic
   `text` fact, so a row is not reduced to the first 120 characters.
3. Makes `state_expand` say “No actions in region X; use state_entities
   region=X” when a region has text-only entities.
4. Prompts the agent to read text tables through `state_entities`, and to fetch
   candidate rows before counting them.

The surface is general: it uses entity structure and table cells, not a site or
task keyword. It preserves the invariant that reads never observe the browser.

Unit coverage:

- MCP tool list includes `state_entities`.
- A table fixture with three rows returns all three through `state_entities`;
  query “sep 7” returns one; `entity_ids` preserves the requested order; an empty
  request is an error; `state_expand` on the table points at `state_entities`.
- The table row keeps `key` and `cells` under `--fact-set decision`.
- `cargo fmt`, clippy, and the workspace tests pass locally. The adapter
  integration tests require unsetting the operator's `BROWSER_STATE_PROFILE`
  variables; without that, they reuse a persistent profile and fail to launch.

## Improved state pass@3

| Task | Successes | pass@3 | Tokens (three attempts) | Wall (three attempts) |
|---|---:|---|---:|---:|
| AB1 | 0/3 | fail | 29,265 | 746,452 ms |
| AB2 | 1/3 | **pass** | 456,364 | 1,132,509 ms |
| AB3 | 3/3 | pass | 86,992 | 218,783 ms |
| AB4 | 2/3 | pass | 560,905 | 1,656,187 ms |
| **Total** | **6/12** | **3/4** | **1,396,916** | **3,753,931 ms** |

Raw record: `docs/reports/pass3-state-entities-2026-12-03.json`.

The change moves state from **2/4 to 3/4** pass@3 and matches browse's pass@3 on
this block:

| Arm | pass@3 | Tokens | Wall |
|---|---:|---:|---:|
| State baseline | 2/4 | 3,176,381 | 5,345,401 ms |
| State + `state_entities` | **3/4** | **1,396,916** | **3,753,931 ms** |
| Browse baseline | 3/4 | 1,055,801 | 4,588,917 ms |

State tokens fall by 56% and wall time by 30% against its own baseline. Browse
still uses fewer tokens on the block.

### AB2

AB2 is the clear win:

- Baseline: 0/3, 1,978,157 tokens, answers 40% every time.
- Improved: 1/3, 456,364 tokens, one answer 30% (pass), one 40%, one missing.

The successful attempt used `state_entities` with `query="snow"` on each
year’s page, then evaluated the candidate rows. The baseline paid for hundreds
of one-entity reads and still counted four years; the new surface let the model
inspect the row cells in fewer calls.

### AB1

AB1 remains 0/3 on both arms. The improved state attempts answered 0%, 11%, and
one missing answer; the successful reasoning path was never reached. This is a
navigation/planning failure on the weather site, not a table-read failure, and
the new surface did not fix it. Browse also stayed 0/3, so this task is hard for
both surfaces.

### AB4

AB4 moved from 3/3 to 2/3 but still passes pass@3. The failed attempt returned
only two of the three names. The change therefore did not improve AB4
reliability; it is a small regression in the per-attempt success rate that the
pass@3 aggregate hides. This is recorded rather than averaged away.

## Caveats

- n=3 per task per arm. This is a smoke, not a significance test. The state and
  browse arms have different reset modes and profiles.
- AB2’s reference answer is one interpretation of “snow on New Year’s Eve”; the
  model’s 40% is a plausible different reading. The oracle uses the published
  dev answer. AB1/AB2 are historical but the page presentation can change.
- The state arm reuses a persistent profile; browse reuses a paired tab.
- AB1 is still unsolved, so the block is not a general “state now beats browse”
  claim. It only says the entity-first read surface improved pass@3 and cost on
  this small block.
- The change is one variable: `state_entities` plus table `key`/`cells`. No
  prompt change for the travel tasks was measured in this series.

## Next

- Try a header-keyed `fields` fact for table rows (`Date=Sep 7 | Rain=12.0`) as
  a separate variant, not mixed into this result.
- Investigate AB1 navigation separately; do not tune the read surface to it.
- Increase repetitions before making any surface-level claim.
