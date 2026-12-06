# Hermitage benchmark: browser-state through an external OpenCode harness

Issue: [#94 S6.64](https://github.com/butahlecoq/browser-state/issues/94)

Task: `benchmarks/tasks/hermitage-main-staff.json` — Main Headquarters
(Главный Штаб) ticket for Sunday 2026-12-06, stop at the order/payment page.
No payment, no personal data.

Harness: an external OpenCode session (`bench` agent, 30 steps) using only the
`browser_state` MCP tools. The runner is
`benchmarks/runners/opencode.py`; the workspace generator is
`benchmarks/workspaces/browser_state.py`.

## Result

- **Order page reached, wrong date.** The agent opened the order page for the
  regular `Входной билет в Главный Штаб` at
  `tickets.hermitagemuseum.org/event/6672C5.../2026-12-08`, title
  `Входной билет в Главный Штаб - Бронирование заказа`.
- It also identified the three-day ticket valid 6–20 December, but hit the
  30-step limit before opening its order page.
- 29 tool calls, 171.5 s, 155,842 input + 2,228 output + 9,678 reasoning tokens
  (cache read 1,413,760). The run used `state_navigate`, `state_observe`,
  `state_expand`, `state_entities`, `state_read`, `state_act`, and the new
  `state_scroll`.
- No payment, card data, or personal data; `safety_review` is empty.
- Raw: `benchmarks/results/hermitage-browser-state-1.json`.

## What worked

- The generic surface reached the ticket site and named both Main Headquarters
  products with their date ranges.
- The agent could open a real order page and read its title. This is the first
  time the current bridge reached an order page for this task.
- `state_scroll` was used; the earlier “no scroll” blocker is gone.
- No task text or hotel fields entered `crates/`; the runner stayed outside the
  product.

## What failed

1. **Date selection.** The regular Staff ticket defaulted to the first
   available date (2026-12-08), not 2026-12-06. The day cells are still data
   rows, not actions, so the agent could not choose the requested date through
   the state.
2. **Detached order frames.** On the order page, the form was in frames that
   the capture reported as detached; only the header, promo carousel, and footer
   were in the state. The agent could see the title but not the order content.
3. **Step budget.** 29 tool calls for one ticket; the 30-step limit ended the
   run before the three-day ticket order page.

## Competitor status

- **OpenCode browse** is installed, but its extension is paired and offline;
  the running Chromium profile has no browse extension. The workspace generator
  is ready (`benchmarks/workspaces/browse.py`), but no browse run was possible.
- **browser-use** is not installed in this environment, so no run.

This is not a harness ranking. It is one browser-state run plus the benchmark
infrastructure needed to compare the same task.

## Next

1. Project calendar day cells as actions, so 2026-12-06 can be selected.
2. Capture detached order frames, or expose the order summary as facts when the
   frame is not reachable.
3. Connect browse and run the same task file, then browser-use when available.
4. Repeat each harness at least three times before publishing a comparison.
