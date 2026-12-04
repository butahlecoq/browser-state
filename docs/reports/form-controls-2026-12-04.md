# Form-control visibility and the Q1 date mismatch

Issue: [#79 S6.49](https://github.com/butahlecoq/browser-state/issues/79)

## Change

`state_observe` now carries a generic `controls` preview: entity, region, role,
name, value, expanded, selected, disabled, and visibility. It is not a date or
Booking-specific section. `structured_probe` renders it as `CONTROLS:`.

This is the universal answer to “show all controls and their values” instead of
trusting one action name.

## Q1 before and after Search

The guided QA run now sees the transition explicitly.

Before Search:

```text
CONTROLS:
- e18 r2 combobox 'Search in your own words' value='Ginza, Tokyo, Tokyo-to, Japan'
- e20 r2 button 'Select dates Mon, Dec 7 — Mon, Dec 21'
- e37 r2 radio 'Exact dates' value='exact' selected=True
```

After Search:

```text
CONTROLS:
- e14 r1 combobox 'Search in your own words' value='Ginza'
- e16 r1 button 'Select dates Check-in date — Check-out date'
- e33 r1 radio 'Exact dates' value='exact' selected=True
```

The district page lost the dates and shortened the destination. The agent gave up
instead of inventing:

- 6 actions, 55,336 tokens, 114.3 s;
- reached `booking.com/district/jp/tokyo/ginza.html`;
- reported the first mismatch: empty date control, and card prices that are
  nightly “from” rates rather than confirmed 14-night totals.

Raw: `docs/reports/decision-q1-controls-2026-12-04.json`.

## Consequence for B1

The earlier task-shaped B1 success (7 actions, 97.5 s) and the normal-session B1
success at 240 s accepted a district page **without visible dates**. Their
oracle/gate checked names and card prices but did not require the visible,
post-navigation date control to retain the requested dates.

So those B1 successes are now **suspect false positives** for the task's total
price requirement. They prove the state can reach a district page; they do not
prove the 14-night total was preserved.

This is a benchmark/evaluation finding, not a state regression. The generic
controls preview made it visible.

## Next

- Tighten B1's `results_ready`/`page_view` to use the visible/active control
  after navigation, not any stale control name.
- Rerun B1 and Q1 after the gate fix. If B1 no longer answers from the district
  page, the next step is a result surface that preserves the search dates (for
  example, the site's own search-results page) rather than accepting a page that
  lost them.
- Do not add a Booking-specific rule to the state; the universal control preview
  is the evidence layer.
