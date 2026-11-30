# Live task bundles

Six operator-owned bundles cover the shallow matrix in `docs/plan.md`: B1–B3
for Booking.com and T1–T3 for Trip.com. Each directory contains:

| File | Visibility | Content |
|---|---|---|
| `task.json` | agent sees `goal` only | id, goal, root URL, reset check reference, oracle reference, limits |
| `live.json` | operator | site, family, locale, timezone, currency, coverage status |
| `oracle.js` | operator | success check over the reported answer and the final page |
| `reset.js` | operator | expression that verifies a fresh context reached the site root |

`allowed_actions_ref` is `agent` for every live bundle. There is no scripted
step list; the agent chooses actions through the MCP bridge. The browser is
opened at the site root, and destination, dates, guests, filters, and sort are
set through the page's own controls. A URL that already encodes the search is a
shortcut and voids the attempt.

## Oracle contract

The runner evaluates `oracle.js` with one object:

```js
{ answer, page }
```

- `answer` is the agent's reported object:
  `{ properties: [{ name, total_price }] }`.
- `page` is the final observed page:
  `{ location, dates: { check_in, check_out }, guests, sort, cards: [{ name, price, cancellation }] }`.

`location`, `dates`, and `guests` are the submitted search values. `cards` are
the visible result cards in page order; `price` and `cancellation` are only the
labels the page actually rendered. The oracle never names an expected property.

| Family | Additional check |
|---|---|
| `search` | Three distinct reported names are visible cards; reported prices match when both sides have one. |
| `free_cancellation` | Each reported card carries an observed `free cancellation` label. |
| `price_sort` | The page reports ascending price sort and the three reported names are the three lowest visible card prices. |

## Coverage status

| Bundle | Family | Status | Why |
|---|---|---|---|
| B1 / T1 | search | measurable | Listing names and prices are projected. |
| B2 / T2 | free_cancellation | blocked | Neither reachable results page renders a per-card cancellation badge; the projection cannot preserve a fact the page never shows. |
| B3 / T3 | price_sort | measurable | Sort controls and prices are projected. |

A blocked bundle still loads so the report can name the family and the missing
fact, but it is not runnable and must not enter a success comparison.

## Reset

`reset.js` checks that the fresh context reached the site origin and the
document completed. The runner must still start a fresh browser profile and a
fresh agent session for every attempt; the expression verifies reachability, not
model history.

## Relative dates

Goals say "next Monday" or "next Friday". The runner resolves them at execution
time in `Asia/Tokyo` and records the resolved dates in `page.dates`. A bundle
does not contain a fixed date.
