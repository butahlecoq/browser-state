# Live task bundles

Nine operator-owned bundles cover the shallow matrix in `docs/plan.md`: B1–B3
for Booking.com, T1–T3 for Trip.com, and S1–S3 for shashlikovich.ru. The S
block is an extension outside the travel 18-pair claim; it tests whether the
same surface works on a menu-listing site.

Each directory contains:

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

The S bundles use the same `answer` shape and extend `page` with:

```js
{ location, section, items: [{ name, price, section }] }
```

`section` is the menu section the agent ended on; `items` are the visible menu
entries in page order. Prices are the rendered strings, for example `540 Р`.

| Family | Additional check |
|---|---|
| `search` | Three distinct reported names are visible cards; reported prices match when both sides have one. |
| `free_cancellation` | Each reported card carries an observed `free cancellation` label. |
| `price_sort` | The page reports ascending price sort and the three reported names are the three lowest visible card prices. |
| `category_list` | The page is on the named section; three reported names are visible items with matching prices. |
| `price_min` | The reported item is the lowest-priced visible item in the section. |
| `price_filter` | Up to three reported items are visible in the section and at or below the named price. |

## Coverage status

| Bundle | Family | Status | Why |
|---|---|---|---|
| B1 / T1 | search | measurable | Listing names and prices are projected. |
| B2 / T2 | free_cancellation | blocked | Neither reachable results page renders a per-card cancellation badge; the projection cannot preserve a fact the page never shows. |
| B3 / T3 | price_sort | measurable | Sort controls and prices are projected. |
| S1 | category_list | blocked | shashlikovich.ru does not answer TCP 80/443 from the runner network (VPN egress); content is reachable only through a public reader. |
| S2 | price_min | blocked | Same reachability failure. |
| S3 | price_filter | blocked | Same reachability failure. |

A blocked bundle still loads so the report can name the family and the missing
fact, but it is not runnable and must not enter a success comparison.

## Consent seed

Both arms start each Booking attempt from the same recorded consent state.
`docs/live/consent/booking.json` holds the two OneTrust cookies copied from the
paired browse profile. The state browser receives the file through
`BROWSER_STATE_COOKIE_SEED`; the paired browse profile already contains the same
values. Only those cookies are seeded: the rest of the profile and a fresh agent
session stay unshared. The seed is part of the attempt record, not agent
context.

## Result surfaces

Booking currently routes a district selection to `/district/<country>/<city>/<
district>.html` and a landmark selection to `/landmark/...`. Those pages count
as the result surface only when both dates are set and at least three priced
cards are visible; a hotel detail page never counts. The same rule applies to
both arms. Names and prices still have to be visible on the reached page.

## Reset

`reset.js` checks that the fresh context reached the site origin and the
document completed. The runner must still start a fresh browser profile and a
fresh agent session for every attempt; the expression verifies reachability, not
model history.

## Relative dates

Goals say "next Monday" or "next Friday". The runner resolves them at execution
time in `Asia/Tokyo` and records the resolved dates in `page.dates`. A bundle
does not contain a fixed date.
