# 600 s diversity sweep and guided QA

Issue: [#78 S6.48](https://github.com/butahlecoq/browser-state/issues/78)

## Protocol

- State arm, one attempt per runnable task, 600 s cap, 10M-token and 1000-action
  caps.
- B1/B3/AB1 used the persistent profile; AB2 used a fresh profile after the
  profile lock was cleared.
- Tasks: B1, B3, AB1, AB2, AB3, AB4.
- A run is valid only if it called a `browser_state_*` tool. The new
  `used_surface` guard marks a run with no browser-state call as
  `no_browser_surface` / `shortcut`, even if the oracle answer is correct.

## Valid state runs

| Task | Wall | Steps | Tokens | Outcome |
|---|---:|---:|---:|---|
| B1 | 240.2 s | 33 | 86,332 | success |
| B3 | 610.7 s | 75 | 153,385 | timeout, reached Kyoto station page |
| AB1 | 342.1 s | 65 | 154,826 | fail, answered `0%` |
| AB2 | 352.9 s | 82 | 149,289 | fail, answered `40%` |
| **Total** | | | | **1/4 valid tasks** |

Raw records:

- `docs/reports/sweep-600-state-2026-12-04.json` (contains the original
  attempts; AB2/AB3/AB4 there are no-surface and excluded)
- `docs/reports/sweep-600-ab2-valid-2026-12-04.json`
- `docs/reports/sweep-600-valid-2026-12-04.json`

## Invalid runs: parametric / no surface

AB3 and AB4 answered without any `browser_state_*` call:

| Task | Calls | Answer | Status |
|---|---|---|---|
| AB3 | `read` 3 | release-101 URL | no browser surface |
| AB4 | `read` 5 | three board names | no browser surface |

AB2 also produced an early 7-step / 14k-token answer without `browser_state_*`
in the first sweep; that attempt is excluded. The valid AB2 run used the state
surface and answered `40%` (fail).

This is a real arm-validity issue: a model can answer stable benchmark questions
from parametric knowledge. A success without the arm's tool is not a state
result. The new `used_surface` guard now flags it.

## Guided QA: Q1

`docs/live/tasks/Q1/qa.md` contains the ideal steps and expected observations.
The agent followed six steps and **gave up with a concrete mismatch**:

- reached `booking.com/district/jp/tokyo/ginza.html`;
- the date control read `Check-in date — Check-out date` (empty,
  `aria-expanded=true`) instead of `Mon, Dec 7 – Mon, Dec 21`;
- it refused to report the visible card prices as confirmed 14-night totals.

Metrics: 6 actions, 73,551 tokens, 116.0 s.

Raw: `docs/reports/decision-q1-600-2026-12-04.json`.

The guided scenario did its job: it separated “the agent chose the wrong step”
from “the expected state was not visible after the step”. The latter is a
surface/observation issue: the district page has multiple date controls, and the
empty one looked authoritative.

## What the sweep says

- The 600 s cap does not make the system universal. B1 succeeds; B3, AB1, and
  AB2 still fail or time out.
- B3 reached a Kyoto station page and kept acting past 600 s. AB1 still returns
  0%, AB2 40%.
- The no-surface guard is essential: without it, AB3/AB4 would look like
  successes driven by model knowledge, not browser state.
- The guided QA scenario found a real date-control ambiguity on the district
  page. That is a better lead than adding task-shaped guards.

## Next

1. Fix the observation of duplicate form controls: show which date control is
   visible/active and its value; do not add a Booking-specific rule.
2. Re-run Q1 after that fix; pass means the ideal path is verifiable.
3. Re-run AB3/AB4 with the surface-required guard and a clean MCP server.
4. Investigate B3's 600 s loop and AB2's persistent 40% reading separately; do
   not pool them into a single “state failed” claim.
