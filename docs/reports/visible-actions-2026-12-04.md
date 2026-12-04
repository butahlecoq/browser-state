# Visible actions, free done, and B1

Issue: [#76 S6.46](https://github.com/butahlecoq/browser-state/issues/76)

## Hypothesis

The generic B1 loop on actions 24/38/86 was not a model failure. The harness
accepted action ids from the full snapshot even when the current bounded
observation did not display them. The model reused an id from earlier
conversation history, and the harness executed it.

Hypotheses:

- **H-A**: data invisibility blocks the answer; a generic data preview fixes it.
- **H-B**: the task-shaped stop gate is necessary; without it the model never
  answers.
- **H-C**: a no-effect repeat guard alone stops the loop.
- **H-D**: the missing contract is observation-visible action ids: an action
  hidden from the current observation must not be admissible without expansion.

## Change

`structured_probe` now:

- parses the action ids displayed in the current observation;
- accepts only those ids in `resolve_action`;
- returns “not in the current observation; expand the region or choose a listed
  action” for a hidden/stale id;
- keeps the generic `DATA:` preview and `entities`/`expand` decisions;
- accepts `answer`/`give_up` without a task-shaped page gate;
- refuses an exact repeat of an action that produced no visible change.

The model still owns the stop condition. The harness only enforces that the
model acts on what it can currently see.

## Results

| Run | Wall | Actions | Tokens | Outcome |
|---|---:|---:|---:|---|
| Task-shaped, earlier | 97.5 s | 7 | 108,164 | success |
| Generic + preview, before visible guard | 127.8 s | 9 | 66,367 | timeout |
| Visible guard, rep 1 | 120.1 s | 8 | 66,209 | **success** |
| Visible guard, rep 2 | 154.3 s | 8 | 114,178 | timeout |
| Visible guard, rep 3 | 129.5 s | 9 | 64,691 | timeout |
| Visible guard, 300 s | 177.0 s | 11 | 95,767 | **success** |

B1 pass@3 at 120 s: **1/3**. The 300 s check succeeded at 177 s.

Raw records:

- `docs/reports/decision-b1-visible-1-2026-12-04.json`
- `docs/reports/decision-b1-visible-2-2026-12-04.json`
- `docs/reports/decision-b1-visible-3-2026-12-04.json`
- `docs/reports/decision-b1-visible-300-2026-12-04.json`

## What the experiment says

- **H-A supported**: the data preview made the hotel cards and prices visible at
  the district page.
- **H-B rejected**: a task-shaped “ready” gate is not required. Once the action
  contract was fixed, the model answered on its own.
- **H-C insufficient**: the no-effect guard changed the loop but did not make
  the model answer.
- **H-D supported**: the stale/hidden id was the concrete context bug. Enforcing
  “visible actions are the only admissible actions” produced the first clean,
  generic B1 success.

This is a tool/contract failure, not a state failure. The state had the cards;
the observation hid the actions; the harness let the model act outside its
observation.

## Freedom, not control

The harness does not encode the task or the stop condition. It does not force an
answer or hide exploration. It enforces one consistency rule: **an action the
model cannot see is not an action it can take without expanding first**. That is
not a totalitarian control machine; it is the same rule a human follows when
looking at a page.

## Remaining

- 120 s reliability is 1/3; the successful generic run is at the edge of the
  cap, and the 300 s run succeeds at 177 s.
- Repeat the visible-action harness on AB1/AB2 and on B1 with more repetitions.
- The next context experiment is a soft done/no-effect policy that helps the
  model stop without hard-coding task pages.
