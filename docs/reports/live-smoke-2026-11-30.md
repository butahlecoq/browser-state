# Live MCP smoke baseline — 2026-11-30

> **Not matrix evidence.** Every task below navigated to a URL that already
> encoded the search or landed on a city page. The run measured the pipe, not
> the main-page flow, and it is not H4/H5 evidence. The no-shortcut comparison
> against a native browser surface is
> [#42](https://github.com/butahlecoq/browser-state/issues/42).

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
OpenCode session, and a fresh browser. Two independent checks are recorded:

1. **Grounding** — every reported name must occur in the tool output the model
   actually received. This rejects an answer taken from model prior knowledge.
2. **Page match** — every reported name must occur in a separate headless
   Chromium capture of the same URL. This rejects a hallucinated name that the
   state surface invented.

Both are required for success. No property is pre-annotated.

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
| booking.com | 3/3 | 18,014 / **18,045** / 19,325 | 27.3 s | 2–4 |
| trip.com | 3/3 | 6,269 / **8,055** / 8,751 | 38.1 s | 3–4 |

Total model tokens: 78,459. All six answers were state-grounded and matched the
independently captured page. The reference title was stable before and after
every attempt.

The Booking max (19,325) still leaves only ~675 tokens of headroom under the
20,000 limit; one retry or a second observation crosses it. Trip.com retried
once because the MCP server did not expose tools on the first try; the retry
cost is included in the totals.

## How the names actually reach the model

This matters more than the 6/6 score, and it is why the result does not show
results-list coverage.

- **Booking.com** — names come from title-link `<a>` entities
  (`href` → `/hotel/...`, name from the `h3` inside the link). Prices,
  cancellation labels, and ratings are not facts on any entity.
- **Trip.com** — names come only from `role="group"` regions named
  `Photo gallery for <hotel>`. The hotel card itself is a `div` with no entity
  root, so the name leaks through the image-carousel label. A snapshot of the
  Tokyo list exposes 12 such labels but no card entities, no price, and no
  sort/filter control.

So the current surface answers "name three hotels" incidentally and cannot
answer "cheapest hotel" or "free cancellation" from state. Treat the 6/6 as a
plumbing result, not as list coverage.

## What worked

- Navigation, capture, projection, and the MCP tool loop run end to end on both
  live sites, with no raw CDP, selectors, or page-text fallback.
- Duplicate AX ids from live pages no longer reject the capture. The adapter
  keeps the first occurrence and records `DuplicateAxNode` (26 repeats on the
  Trip.com list).
- The bridge returns a dirty state explicitly instead of failing, with
  `dirty_scopes` in the snapshot. This run had no dirty scopes.
- Out-of-process iframes on Trip.com are reported as `UnsupportedFrame` issues
  instead of silently disappearing.

## What did not

- Booking sits at the token boundary: median 18,045, max 19,325. Any second
  observation or retry crosses 20,000.
- One Booking `state_navigate` timed out and the agent recovered with
  `state_snapshot`; the navigate path should return the reached state with a
  timeout note instead of a bare error.
- Some built-in OpenCode tools (`generate_image`, session rename/move, subagent)
  were still reachable and are counted in the tokens. The agent permission deny
  list is not complete; `generate_image` is not covered by the current entries.
- At the time of this run the projection had no results-list entity for either
  site and no price, cancellation, or sort fact. Follow-up work in #39 added
  structural card entities, `price`/`prices`, short `labels`, and actionable
  combobox/option controls; this baseline was not re-run after that change, so
  its token numbers describe the earlier surface.
- Direct Booking search URLs redirected to city landing pages, so dates and
  guests in the URL were not applied. The planned matrix needs an in-page
  search flow or a stable results URL.
- Trip.com's hotel list is client-rendered; the first capture after navigation
  sometimes contains only the navigation shell. The gallery labels appear a few
  seconds later. A task can therefore succeed or fail on capture timing.

## Decision

- Shallow name-listing worked 6/6 at the time of the run, but only through
  incidental link/gallery labels. The #39 card projection came after and is
  checked separately with `scripts/live_probe.py`.
- Booking is at the token boundary; Trip.com has headroom but no list facts.
- This is **insufficient data** for H4/H5. The default observation mode does not
  change.
- The next useful steps are #39 (results-list facts), #30 (projection modes),
  #32 (real live tasks), and #33 (paired runner).

## Evidence

- `docs/reports/live-smoke.json` — every attempt, tokens, tools, answer,
  grounding, page match.
- `scripts/live_smoke.py` — operator script.
- `docs/live/smoke-tasks.json` — task inputs.
