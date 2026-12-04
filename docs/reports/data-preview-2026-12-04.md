# Generic data preview: B1 still does not answer

Issue: [#75 S6.45](https://github.com/butahlecoq/browser-state/issues/75)

## Change

Compact delivery now exposes a bounded, goal-independent data preview:

- `RegionDelivery.data_entities` counts entities with `text`, `cells`, `price`,
  or `prices`;
- `state_observe.data` shows up to 12 readable entities, ranked by structured
  facts (`price`/`prices`, then `cells`, then `text`), not page-order nav text;
- `structured_probe` renders the preview as `DATA:` and supports generic
  `entities`/`expand` decisions.

No task name, site selector, or `PRICED ENTITIES` section was added.

## Result

B1 with the generic observation and data preview:

| Run | Wall | Actions | Tokens | Reached | Outcome |
|---|---:|---:|---:|---|---|
| generic, no preview | 127.8 s | 9 | 66,367 | district Ginza | timeout |
| generic + data preview | 134.6 s | 10 | 67,065 | district Ginza | timeout |
| generic + preview + prompt hint | 127.8 s | 9 | 75,250 | district Ginza | timeout |

The preview worked: at the district page it listed the hotel cards and prices,
for example `MUJI HOTEL GINZA: €536.16`, `THE BLOSSOM HIBIYA: €358.35`,
`Imperial Hotel Tokyo: €494.98`. The model still chose another action
(repeatedly a date/search action) instead of answering.

Raw record: `docs/reports/decision-b1-data-preview-2026-12-04.json`.

## Why context engineering kept failing

The experiments now point to four separate failures, not one:

1. **Action-first tools.** `state_observe` showed actions; data entities were
   invisible unless the agent knew to call `state_entities`. The first preview
   was crowded out by nav text because it had no structured-fact ranking.
2. **Task-shaped guards mixed layers.** `FORM`, `CALENDAR`, `PRICED ENTITIES`,
   and `READY` were not state. They encoded task knowledge and the stop
   condition in the observation. Removing them exposed that the generic context
   had no explicit done policy.
3. **No explicit decision contract.** The model had to infer evidence, task
   state, stop condition, and loop handling from a long prompt. It repeated an
   action even when the data was sufficient.
4. **No persistent task state.** The plan tool is optional and was ignored; the
   model had to keep coverage and done criteria in working memory.

Tool design is part of it, but the larger failure is that the harness mixed
**evidence**, **task guidance**, and **stop policy** into one observation. State
can be goal-free; the context needs a separate, explicit task/decision layer.

## Next

- Add a generic `done`/no-effect loop guard to the decision harness: after an
  action produces no visible change, refuse to repeat it; after a result page
  has enough data for the task, require an answer or explicit give-up.
- Keep the data preview; it is a universal state/observation improvement.
- Do not restore task-shaped `PRICED ENTITIES`.
