# Generic decision observation: B1 without task-shaped guards

Issue: [#74 S6.44](https://github.com/butahlecoq/browser-state/issues/74)

## Question

The browser state and projection are goal-independent. The task belongs in the
decision context. `structured_probe.py` was adding task-shaped `FORM`,
`CALENDAR`, `PRICED ENTITIES`, and `READY` lines to the model observation. Those
lines are not state; they are context management for the travel task. What
happens to B1 if the observation is generic?

## Change

The model observation now contains only:

- URL and title;
- region kinds and names;
- the bounded action surface and omissions;
- one expanded region chosen structurally as the first region with a fill or
  select control;
- raw form field values.

`results_ready`, `read_cards`, and `page_view` remain operator-only oracle
helpers. They no longer enter the model observation. The system prompt still
contains the task, because the task is allowed in the decision context.

## Results

| Observation | Wall | Actions | Tokens | Reached | Outcome |
|---|---:|---:|---:|---|---|
| Task-shaped, earlier | 97.5 s | 7 | 108,164 | district Ginza | success |
| Generic, 120 s cap | 127.8 s | 9 | 66,367 | district Ginza | timeout, no answer |
| Generic, 300 s cap | 312.6 s | 19 | 140,663 | district Ginza | timeout, no answer |

Raw records:

- `docs/reports/decision-b1-generic-120-2026-12-04.json`
- `docs/reports/decision-b1-generic-300-2026-12-04.json`

## Interpretation

The state surface reached the correct result page. The model still did not
answer because the generic observation did not surface the priced cards, and
the model did not ask for them. The old `PRICED ENTITIES` line was doing the
context management: it told the model that the stop condition was satisfied.

This is evidence for the separation:

- **Browser state**: goal-independent; it can contain the cards and prices.
- **Observation**: goal-independent evidence selected from the state.
- **Decision context**: must connect the task's stop condition to the facts,
  either by a generic data index or by the agent choosing to read the data.

The task-shaped guard was not state and not projection. It was a harness
shortcut that made B1 look better than the general surface.

## Universal next step

Do not restore `PRICED ENTITIES`. Add a goal-independent data index instead:

1. `state_observe` reports, per region, how many entities carry readable data
   (`text`, `cells`, `price`, `prices`) even when they have no action.
2. The decision harness accepts generic `expand` and `entities` decisions, so
   the model can read a data region on demand.
3. The agent's task context decides when the data is sufficient; the state does
   not.

That preserves the separation and tests whether the general surface can replace
the task-shaped guard.

## Caveats

- One task, one model, one browser profile. This is a smoke, not a series.
- The generic harness still has a travel-specific system prompt; only the
  observation was made generic.
- The model reached the district page in both generic runs, so navigation was
  not the failure; answer recognition was.
