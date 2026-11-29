# Live MCP smoke baseline — 2026-11-30

This is a **today** baseline, not H4/H5 and not the planned Booking/Trip matrix.
It answers one narrow question: can the current pipe do a very shallow task on a
live travel site?

## Setup

| Field | Value |
|---|---|
| Model | `opencode-go/deepseek-v4.1-flash` |
| Harness | OpenCode session with the `browser_state` MCP server |
| Bridge | `state-harness` over direct CDP |
| Browser | headless Chromium, fresh process per attempt |
| Agent tools | `browser_state_state_navigate`, `state_snapshot`, `state_read` |
| Limits | 12 actions, 5 minutes, 20,000 tokens |

Three repetitions per task. Each attempt gets a fresh workspace, a fresh
OpenCode session, and a fresh browser. The oracle captures the same URL with a
separate headless Chromium process and checks that each reported hotel name
appears in that page. No property is pre-annotated.

## Tasks

| Id | Site | URL | Goal |
|---|---|---|---|
| `trip-tokyo-listing` | trip.com | Tokyo list, 2026-11-30 → 2026-12-04, 2 adults | Report three hotel names visible in the results list |
| `booking-tokyo-listing` | booking.com | Tokyo city page | Report three hotel names visible on the page |

The Booking URL resolves to a city landing page. It does not apply the planned
14-night dates. This is a listing task, not a date-specific search.

## Results

| Site | Success | Tokens (min / median / max) | Wall time median | Steps |
|---|---|---|---|---|
| booking.com | 3/3 | 18,087 / **19,546** / 20,082 | 27.3 s | 3 |
| trip.com | 3/3 | 6,405 / **8,360** / 9,025 | 41.9 s | 4 |

Total model tokens: 81,505. Every reported name matched the independently
captured page. The reference title was stable before and after every attempt.

The Trip.com median wall time includes two infrastructure retries (the MCP
server did not expose tools on the first try). The retry cost is included in the
token totals.

## What worked

- Navigation, capture, projection, and the MCP tool loop run end to end on both
  live sites.
- The model used only the project state surface for the answer. It did not need
  raw CDP, selectors, or a page-text fallback.
- Duplicate AX ids from live pages no longer reject the capture. The adapter
  keeps the first occurrence and records `DuplicateAxNode`.
- The bridge returns a dirty state explicitly instead of failing, with
  `dirty_scopes` in the snapshot. This run had no dirty scopes.

## What did not

- Booking sits at the 20,000-token ceiling: median 19,546, max 20,082. Any
  second observation or a retry crosses the budget.
- One Booking `state_navigate` timed out. The agent recovered with
  `state_snapshot`, but the navigate tool should retry once or return the
  current state with a timeout note.
- Some built-in OpenCode tools (`generate_image`, session rename/move, subagent)
  were still reachable and added tokens. The deny list is not complete.
- The projection exposes hotel names through region/entity labels, but not
  prices, free-cancellation labels, or sort controls. The filter and sort
  families cannot be measured today. See issue #39.
- Direct Booking search URLs redirected to city landing pages, so the dates and
  guests in the URL were not applied. The planned matrix needs an in-page search
  flow or a stable results URL.

## Decision

- Shallow listing works 6/6 today.
- Booking is at the token boundary; Trip.com has headroom.
- This is **insufficient data** for H4/H5. The default observation mode does not
  change.
- The next useful steps are #30 (projection modes), #39 (results-list facts),
  #32 (real live tasks), and #33 (paired runner).

## Evidence

- `docs/reports/live-smoke.json` — every attempt, tokens, tools, answer, oracle.
- `scripts/live_smoke.py` — operator script.
- `docs/live/smoke-tasks.json` — task inputs.
