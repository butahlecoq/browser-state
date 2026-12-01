# Native browser vs browser-state — main-page smoke, 2026-11-30

This is an operator smoke, not H4/H5 and not the 18-pair series. It asks a narrow
question: starting from each site's main page, with the same model and the same
budget, how do OpenCode's native browsing surface and the `browser_state` MCP
bridge compare on the shallow search task?

The earlier `live-smoke-2026-11-30.md` used URLs that already encoded the search.
Those results are **not** matrix evidence and are not compared here.

## Surfaces

| Arm | Surface | Browser |
|---|---|---|
| Native | `browse` MCP 0.1.5, plain tools (`navigate`, `snapshot`, `click`, `type`, `eval`, ...) | Headless Chromium 155.0.8059.84 with the browse extension 0.1.5 |
| State | `state-harness` MCP over direct CDP (`state_navigate`, `state_snapshot`, `state_read`, `state_act`) | Headless Chromium, fresh process per attempt |

**Browser presentation is held constant.** Booking's destination picker ignores
a suggestion click under the default `HeadlessChrome` user agent. Both arms now
advertise the same desktop UA, `Chrome/155.0.0.0` on Linux, so the surface is the
only variable:

- native: the paired Chromium is relaunched with
  `--user-agent="Mozilla/5.0 (X11; Linux x86_64) ... Chrome/155.0.0.0 Safari/537.36"`
  and the extension reconnects to the relay;
- state: the MCP server inherits `BROWSER_STATE_USER_AGENT` and the adapter
  passes it to Chromium (`0d92cc5`, `0bca1ed`).

The browse relay must keep that Chromium running; a relay-managed relaunch
without the flag restarts the headline headless UA and voids the pairing.

The browse extension was loaded unpacked from the Web Store CRX with the
official public key, so the relay accepted its origin. It was paired once with
`browse pair` and a code entered in the extension settings page. The relay runs
at `http://127.0.0.1:19988`.

Both arms:

- model `opencode-go/deepseek-v4.1-flash`;
- one fresh OpenCode workspace per attempt;
- only the arm's own tools allowed, everything else denied;
- same goal and JSON answer contract;
- start at the site root, never a URL that encodes the search.

## Tasks

| Id | Site | Root | Search |
|---|---|---|---|
| B1 | Booking.com | `https://www.booking.com` | Ginza, 2026-12-07 → 2026-12-21, 2 adults |
| T1 | Trip.com | `https://us.trip.com` | Ginza, 2026-12-07 → 2026-12-21, 2 adults |

Success requires three reported names that are grounded in the tool output and
appear in a separately captured version of the page the agent reached. No
property is pre-annotated.

## Step budget correction

The first smoke set the OpenCode agent's `steps: 12`. That field is the maximum
number of **model turns**, not browser actions. On the final turn OpenCode
removes tools and asks the model to summarize, which is why both arms ended with
a summary and no answer.

The bundle's `action_limit: 12` is a separate budget for mutating browser
actions. The first smoke conflated the two. In those 12 turns:

| Arm | Task | Tool calls | Mutating actions |
|---|---|---|---|
| Native | B1 | 11 | 2 (`navigate`, `click`) |
| State | B1 | 11 | 8 (`navigate` + 7 `act`) |
| Native | T1 | 11 | 4 (`click`, `type`, ...) |
| State | T1 | 14 | 6 (`navigate` + `act`) |

Most of the budget went to observation, not actions. The corrected runs use
`steps: 150` and keep `action_limit: 12` unless a capability run says otherwise.

## Results

### Initial 12-turn smoke

One attempt per cell. Tokens are input + output + reasoning summed across steps;
cache reads are in the JSON.

| Arm | Task | Success | Tokens | Wall | Turns | Shortcut | Reached |
|---|---|---|---|---|---|---|---|
| Native | B1 | 0/1 | 31,610 | 55.1 s | 12 | no | root |
| State | B1 | 0/1 | 131,227 | 82.4 s | 12 | no | root/acts |
| Native | T1 | 0/1 | 23,118 | 74.6 s | 12 | no | root |
| State | T1 | 0/1 | 54,680 | 68.7 s | 12 | no | root/acts |

Neither surface reached a results page or produced an answer within 12 turns. No
attempt used a search-encoded URL.

### 150-turn re-run on T1

| Arm | Limits | Success | Tokens | Wall | Turns | Actions | Reached |
|---|---|---|---|---|---|---|---|
| Native | 150 turns, 12 actions, 300 s, 20k | 0/1 | 59,015 | 207 s | 40 | 16 | Trip results URL |
| State | 150 turns, 150 actions, 600 s, 200k | 0/1 | 158,499 | 603 s | 40 | 22 | `/hotels/`, no results |

The native arm reached
`https://us.trip.com/hotels/list?city=0&...&checkIn=2026-12-07&checkOut=2026-12-21&adult=2`
through the page controls, then stopped at 40 turns without an answer. It
exceeded the 12-action and 20k-token budgets.

The state arm used the full 600 s, reached only `https://us.trip.com/hotels/`,
and was still reading and acting when the timeout hit. It did not reach the
results list.

The earlier state run at 300 s timed out with no partial data. The harness now
parses partial stdout on timeout, so later timeouts keep their turns, tokens, and
actions.

## Operator findings

- **150 turns alone is not the fix.** The native model stopped at 40 turns by
  itself; raising the ceiling does not force more work. The state arm is limited
  by wall time and per-step cost, not by the turn ceiling.
- The native surface is cheaper per turn and can reach the Trip results page.
  It still did not produce the three-name answer.
- The state surface is much slower per turn on these pages: 40 turns took 603 s
  and 158k tokens, with 2.5M cache reads. `state_read` and `state_snapshot`
  dominate. It did not reach results even with 150 actions, 600 s, and 200k
  tokens.
- `opencode run --standalone` did not expose the workspace MCP catalog; the
  model wrote DeepSeek DSML markup as text. Running without `--standalone`
  (with `--archived`) fixed it. This is a harness bug, not a result.
- Stale `state_id`/`action_id` pairs caused repeated acts in the state arm.

## Root causes found after the smoke

The two no-answer runs were not only a budget problem. Live probes on the state
arm's own Chromium found four projection/capture defects and two protocol
defects:

1. **Placeholder-only fields had no name.** On `us.trip.com` the destination and
   both date inputs carry only `placeholder` (`Where to?`, `Select date`) and no
   `aria-label`, `<label for>`, or ancestor label. The projection delivered
   `label: null` and a fill action named `""`, so a name-based decision could not
   address them. Fixed: `computed_name` and the adapter's material-name mirror
   now fall back to the placeholder of an `input` or `textarea` ([#43]).
2. **DOMSnapshot empty attribute values were dropped.** Chromium encodes an
   empty attribute value (every boolean attribute, e.g. `readonly=""`) as string
   index `-1`; the parser treated that as missing. Fixed: `-1` maps to `""`
   ([#44]).
3. **Readonly text entries were offered as fills.** The date inputs are
   `readonly`; the projected action was `fill`, which cannot change them, and
   the click that opens the picker was not offered. Fixed: a readonly text entry
   projects as `click` ([#44]).
4. **The state arm did not use the decision fact set.** `scripts/live_compare.py`
   started `state-harness` without `--fact-set decision`. Fixed; the flag now
   reaches the server.
5. **`state_snapshot` ignores the fact set.** It still returns 283 entities /
   ~39.5k characters on the Trip.com root; `--fact-set` only trims `state_read`.
   So the "reduced" arm delivered a larger surface than the native outline
   (~3.5k characters) and could not fit a 20k-token budget. Open.
6. **The oracle is not wired into the smoke.** `capture_page` returns only
   `title`/`text`; the bundles' `oracle.js` expects `page.cards`, `page.location`,
   `page.dates`, and `page.guests`, so evaluating it would always fail. The smoke
   uses a name-in-text check instead. This is [#41] work, not a result.

Evidence for the fixes:

- `https://us.trip.com` live probe: `Where to?` and `Select date` entities are
  named, `state_act` fill on the destination no longer fails material
  validation, the date action is a click, and the click exposes 61 day actions
  (for example `Monday, December 7, 2026, Select the start date you want`).
- An operator sequence (click check-in, click Dec 7, click Dec 21, fill
  destination, click Search) reached
  `https://us.trip.com/hotels/list?...checkIn=2026-12-07&checkOut=2026-12-21&adult=2`.

### Trip.com destination is externally broken in headless Chromium

In both arms the destination field accepts text but never renders a suggestion,
and clicking Search sends `searchValue=___` (the placeholder token) while the
input still displays the typed text:

- state arm: `state_read` shows `value: "Ginza, Tokyo"`; the result URL has
  `searchValue=___`.
- native arm: `browse type` with real key events and `--submit` produced no
  suggestion; clicking Search sent the same `searchValue=___`.

A CDP DOM probe of the state arm found no visible `role=option`/`listbox`
elements and no element containing `Ginza` after typing. This blocks T1/T2/T3 on
the live site for both surfaces; it is an external failure, not a projection
result. It must be recorded as `insufficient data` for Trip.com until the site
behaves in headless Chromium.

### B1 at 300 s after the fixes

| Arm | Limits | Success | Tokens | Wall | Turns | Actions | Reached |
|---|---|---|---|---|---|---|---|
| Native | 150 turns, 20 actions, 300 s, 200k | 0/1 | 37,705 | 307 s | 39 | 19 | root, still in the date picker |
| State | 150 turns, 20 actions, 300 s, 200k | 0/1 | 245,628 | 311 s | 36 | 19 | `/district/jp/tokyo/ginza.html` |

The state arm now reaches the Ginza district page through the page's own
controls (`shortcut: false`). It still does not produce an answer: 11
`state_read` calls had no `entity_id`, and repeated destination fills/actions
with stale ids consumed the time. The native arm spent the attempt fighting the
Booking date picker and never reached results.

### B1 capability probes at 900 s

The 300 s budget was raised to 900 s, 150 turns, 30 actions, 200k tokens to test
whether either arm finishes when time is not the constraint.

| Arm | Success | Tokens | Wall | Turns | Actions | Reached |
|---|---|---|---|---|---|---|
| Native | 0/1 | 77,120 | 901 s | 121 | 106 | `/district/jp/tokyo/shinjuku.html` |
| State (free tool loop) | 0/1 | 231,329 | 901 s | 89 | 42 | root page, no answer |

The native arm spent 106 actions and still ended on a district landing page
without an answer. The free state loop repeated `state_read`/`state_act` and
paid 231k tokens for the same outcome. Neither failure is a time-limit failure:
both ran out of turns, not seconds.

### Structured decision driver (operator spike)

`scripts/structured_probe.py` replaces the free tool loop for the spike. The
model receives one compact observation per turn, answers with one JSON decision,
and the runner resolves the action id, checks that the action exists in the
current state, and counts actions/tokens/time in one place.

Fourteen structured-driver B1 runs on the state surface:

| Run | Actions | Tokens | Wall | Outcome |
|---|---|---|---|---|
| 1 | 11 | 11,801 | 94 s | `give_up`: date picker did not register |
| 2 | 12 | 11,242 | 150 s | action limit |
| 3 | 12 | 12,172 | 137 s | action limit, root page |
| 4 | 12 | 10,793 | 87 s | action limit, root page |
| 5 | 12 | 13,721 | 160 s | action limit, reached Ginza district |
| 6 | 11 | 11,895 | 119 s | answered on the district page, dates unset |
| 7 | 12 | 15,012 | 317 s | answer rejected as not a results page, then timeout |
| 8 | 8 | 9,828 | 104 s | gave up after Search opened the things-to-do page |
| 9 | 12 | 17,863 | 259 s | district page, both dates set, Search looped back |

Runs 4–5 exposed a driver defect: it accepted an answer while the URL was still
`/district/jp/tokyo/ginza.html` and the form still said
`Check-in date — Check-out date`. The observation now carries a `FORM` line and
`results_ready` rejects an answer unless the URL is a results page, both dates
are set, and at least three priced entities are visible. Run 5 shows the gate
working: the answer was rejected, the model clicked Search again, and the
attempt then hit the 300 s ceiling.

### Retries with a desktop UA

Runs 10–12 start from the same fresh-profile flow with the desktop UA. Run 12
briefly sent `mouseMoved` before `mousePressed`; that was reverted because the
hover can open a tooltip over the control before the press, and the date
control stopped opening in that run.

| Run | Actions | Tokens | Wall | Outcome |
|---|---|---|---|---|
| 10 | 12 | 11,955 | 102 s | district page; Search after both dates still left the search form |
| 11 | 12 | 11,189 | 129 s | district page; completed dates no longer offered as day cells |
| 12 | 12 | 12,108 | 170 s | district page; pointer move before press reverted |
| 13 | 12 | 13,830 | 133 s | district page; a covered click was retried after dismissal |
| 14 | 12 | 13,950 | 129 s | district page; no hover, covered click still retried |

Run 11 fixed the driver's own mistake: once FORM reports both dates, the day
cells are removed from the observation and the `CALENDAR` line says to click
Search. The model followed it at turn 7 and clicked the region-correct Search
with both dates set and `Ginza, Tokyo, Tokyo-to, Japan` in the destination
field. Booking still returned `/district/jp/tokyo/ginza.html` with an unset
form, so the destination suggestion was applied as text without a committed
`dest_id`.

The native arm was retried once under the same desktop UA with the measured
limits:

| Arm | Success | Tokens | Wall | Turns | Actions | Reached |
|---|---|---|---|---|---|---|
| Native | 0/1 | 65,282 | 301 s | 65 | 43 | root page, date picker |

It exceeded the 12-action and 20k-token budgets before reaching results, and its
last navigations went to bare `searchresults.html` and `index.html`. This row is
a budget failure, not an oracle pass.

### 2026-12-01: consent-seeded reset and B1 completion

The reset asymmetry is now fixed for consent. `docs/live/consent/booking.json`
records the two OneTrust cookies from the paired browse profile
(`OptanonAlertBoxClosed`, `OptanonConsent`). When
`BROWSER_STATE_COOKIE_SEED` names that file, the state adapter applies it to the
first page target before the first navigation; the browse profile already holds
the same values. The rest of the profile and the agent session stay fresh.
After seeding, the state page exposes the hero `Select dates` and `Search`
controls and reports no consent actions; the unseeded page covered them with
`#onetrust-banner-sdk` at 1440x757.

The driver also accepts the site's current result surfaces. Booking routes a
district selection to `/district/<country>/<city>/<district>.html` and a
landmark selection to `/landmark/...`; those pages render the same date-filtered
card list as `/searchresults`. The answer gate accepts them only when FORM
reports both dates and at least three priced cards; hotel detail pages do not
count. This is a site-behavior correction applied to both arms, not a lower
quality bar: the names, dates, and prices still have to come from the page the
attempt reached.

B1 under 12 actions / 300 s / 20k, sequential attempts:

| Arm | Success | Actions | Tokens | Wall | Reached |
|---|---|---|---|---|---|
| State | 3/3 | 8, 7, 6 | 12,834 / 11,822 / 12,071 | 102 / 96 / 158 s | district result page |
| Native | 0/3 | 35, 33, 42 | 44,760 / 43,798 / 52,151 | 300 s (timeout) | root or district |

**This row is a task-shaped driver result, not evidence for the general
surface.** The driver's action whitelist, result-route knowledge, "how to
search" prompt, and READY gate are all built around this task; see the
generality check below. The row shows what the model can do when the driver
hands it the right controls, not what the state surface does on an arbitrary
page.

All three state answers named the same three priced Ginza cards (MUJI HOTEL
GINZA, THE BLOSSOM HIBIYA, Imperial Hotel Tokyo) and passed the driver gate.
A fourth state run (6 actions, 12,304 tokens, 121 s) was kept so the bundle
oracle could be evaluated after the attempt: `docs/live/tasks/B1/oracle.js`
returns `true` against its answer and page, recorded in
`docs/reports/b1-oracle-2026-12-01.json`. A separate 6-action run (11,963
tokens, 105 s) records the full action chain in
`docs/reports/b1-trace-2026-12-01.json`: fill the destination, click the Ginza
suggestion, click 7 December, click Search, then re-select 7–21 December on the
district page and answer. The native attempts ran out of wall clock and budget
while still snapshotting and navigating; none produced an answer. This is the
first completed B1 on either arm.

Two concurrent state runs hit the 20k ceiling at 25,103 and 24,999 tokens and
are recorded but excluded from the sequential n=3; the model route is
stochastic and concurrency is not part of the protocol. One native attempt hit
an offline browse extension and is recorded as invalid, not as a surface
result.

### Duplicate AX probe (#45)

A debug capture on the seeded root page printed 21 duplicate `ax_id` pairs. Every
pair was an `InlineTextBox` with `backend=None` on both the kept and the dropped
side; no actionable node was duplicated. The fill failure seen in the same run
was not a duplicate either: the Black Friday promo left the page content under
an `[inert]` ancestor, so `DOM.focus` rejected an otherwise visible
`input[name=ss]`. Clicking `Close sheet` removed the dialog and the same fill
succeeded.

Decision: keep the first occurrence for backend-less text duplicates. Actions
resolve through backend ids, so a dropped text copy cannot move the target. The
no-effect receipts stay `effect: inconclusive`; the driver verifies the next
state through FORM and URL instead of treating the receipt as success. If a
future capture duplicates an actionable node, the rule must be revisited. The
unit test now documents that the kept backend id is the one an action resolves
to.

### Generality check: the engine is general, the driver is not

The adapter and projection do not name a site; `crates/eval/tests/no_site_specific.rs`
guards that. The measured driver does not share that property:

- `scripts/structured_probe.py::wanted()` keeps a hand-written keyword list
  (`destination`, `dates`, `guests`, `Search`, `close`, ...). On the district
  page it sees **258 actions, passes 72, and delivers 9**. Among the hidden
  controls are `#106 'Lowest Price First'`, `#107 'Star rating and price'`, and
  the currency selectors. A B3 price-sort run would therefore fail because the
  driver never shows the sort control, not because the model cannot use it.
- `RESULT_PAGE_MARKERS` knows `/district/` and `/landmark/`; `READY` tells the
  model when to answer; the system prompt tells it to use the destination, the
  date control, the district Search, and when a page counts as results.
- `docs/live/consent/booking.json` is a site-specific reset. It is legitimate as
  a recorded measurement seed, but it is not part of a general browser
  solution.
- The answer gate checks only that the dates are non-empty, not that they are
  the requested 7–21 December range; the oracle has the same looseness.

So the B1 row above is a **task-shaped driver result**. It is useful as a
baseline for "smart model + hand-shaped observation", but it is not evidence
that the state surface is general or that it beats native browsing on an
arbitrary page. The general contract must deliver a structural, on-demand view
(regions, counts, obstructing dialogs, a bounded slice, and an explicit
expansion request the model chooses) with no task keywords, no site routes, no
READY nudge, and no automatic overlay handling. The model must be allowed to
notice a closed calendar or a covered control from the observation and act on
it; the harness records what happened afterwards.

### What still blocks completion on Booking

The consent cover and the district URL gate above are no longer blockers for a
seeded, current-site run. The remaining defects still apply to an unseeded
profile and to other pages.

- Headless Booking serves the AI-search hero (`Search in your own words`) plus
  three stacked dialogs: Black Friday, a sign-in promo, and cookie settings.
  Close/Decline/Dismiss clicks frequently fail with `point is covered by a
  different node`; the dialogs can reappear after input, and a fill can report
  `CDP DOM.focus failed: Element is not focusable`. On a fresh profile the
  OneTrust banner is sometimes inert: even a programmatic click on
  `#onetrust-reject-all-handler` leaves `#onetrust-banner-sdk` in the DOM, and
  the banner covers the hero date and Search controls at 1440x757. The native
  arm reuses a profile where the banner was dismissed earlier, so it does not
  pay this cost.
- Searching for a district name redirects to
  `/district/jp/tokyo/ginza.html`, which renders a fresh, unset date control.
  Dates chosen before that Search are lost and must be re-applied; a district
  landing page's own Search then redirects back to itself.
- The state arm's suggestion click applies the label as text but does not commit
  the destination. After clicking `Ginza Tokyo, Tokyo-to, Japan`, the input reads
  `Ginza, Tokyo, Tokyo-to, Japan` and the form carries only
  `ss`/`map`/`efdco`; it has no `dest_id`. A following Search with both dates set
  still lands on the district page. The same page reaches
  `/searchresults.html?...dest_id=1685` in a plain CDP flow, so the site can
  resolve the selection; the state surface's activation of the option does not.
  A trusted press at the option's box centre does not reproduce the page's own
  `li.click()`: in the harness it sets the text without the selection, in a
  plain browser it leaves the value unchanged.
- The date control is sometimes a no-op. `state_act` on `Select dates` can
  return `acknowledged / inconclusive` and leave
  `document.querySelectorAll('[role=checkbox]').length == 0`, while the same
  action opens 31 projected day cells in another run. The result does not tell
  the driver which happened.
- The district page exposes several same-named `Search` buttons. The last one
  submits the Activities tab and lands on
  `/things-to-do/city/jp/tokyo.html`; the stays form is the `Search` in region
  `Hotels in Ginza, Tokyo`.
- `state_snapshot` reports
  `DuplicateAxNode: target 1 AX tree repeated 71 node ids; the first occurrence
  is kept`. A click can therefore resolve to an offscreen duplicate, which fits
  the observed `dispatch: acknowledged / effect: inconclusive` with no visible
  change.
- A region-correct Search with both dates set did not produce
  `/searchresults` in any of the twelve state attempts or the native retry.
  Until it does, B1 is **not completed**, not a projection loss.

### Fresh-profile challenge, and what a completable flow looks like

Every fresh profile's first navigation to the root lands on
`https://www.booking.com/?chal_t=...&force_referer=`. A second navigation in the
same profile lands on the clean `https://www.booking.com/`. The native arm
reuses one profile, so it is already past this; the state arm creates a new
profile per attempt and starts on the challenge page.

A plain CDP session on the clean page completes the flow through the site's own
controls: fill `Ginza, Tokyo`, pick the `Ginza` suggestion, set 7–21 December,
click Search. It reaches

```
/searchresults.html?...dest_id=1685&dest_type=district
  &checkin=2026-12-07&checkout=2026-12-21&group_adults=2...
```

with 15 `property-card` nodes and the date control reading
`Mon, Dec 7 — Mon, Dec 21`. So B1 is completable; the failures are startup
state and overlay handling, not the task or the projection.

The state surface on the same clean page is still fragile: a destination fill
can report `CDP DOM.focus failed: Element is not focusable`, and date clicks can
return acknowledged/inconclusive while the calendar stays closed. When the
dialogs are closed in the order Close sheet → Decline, the date picker does
open (31 day cells), so overlay order matters. A region-and-role-resolved
Search is then required; the model picked the Activities Search otherwise.

The suggestion click updates the field text to `Ginza, Tokyo, Tokyo-to, Japan`,
and the FORM line shows both dates set, but the following Search still redirects
to the district page. A plain CDP click on the same option produces a search URL
with `dest_id=1685&dest_type=district` and 15 cards. The application's selection
state, not the visible label, decides where the submit goes, so the driver must
verify the selection took effect and not only that the field text changed.

The protocol fix is a reload: after the first navigation, if the reached URL
carries a query string that the requested root did not, navigate once more to
the same root. That is a reload, not a search-encoded URL, and it matches what a
returning user sees.

## Limits

- The consent-seeded cells are n=3 per arm on B1 only; the other travel cells
  are not measured. No variance or significance claim is made.
- The consent seed removes the cookie-banner reset asymmetry, but the browse arm
  still reuses one paired profile while the state arm starts a fresh browser.
  Promo sheets (Black Friday, sign-in) and the `?chal_t=` first-navigation
  challenge are still per-attempt events on the state side and are dismissed by
  the driver.
- The state arm runs the structured one-decision driver, whose system prompt
  carries task strategy (destination, dates, result surface) and whose
  `wanted()` whitelist hides controls the task does not mention (for example
  `Lowest Price First`). The native arm runs its free tool loop with the shorter
  shared prompt. That difference is part of the surface being compared, but it
  is not a controlled prompt, and the state row is not a general-surface result.
- Prices on the district result page are the labels the page renders. The
  report does not establish that they are 14-night totals rather than displayed
  nightly or promotional prices; the page's own date control says
  `Mon, Dec 7 — Mon, Dec 21`.
- The model is small and the same in both arms. A different model may change the
  outcome.
- The 150-turn state run changed the action, time, and token budgets. It is a
  capability probe, not a spec-compliant 12-action attempt.
- This is a surface comparison, not H4 (full vs reduced projection) or H5
  (facts vs entity/action form). It does not justify a default-mode change.

## Evidence

- `docs/reports/native-compare-2026-11-30.json` — every attempt, run label,
  tool calls, token detail, wall time, answer, reached URL.
- `scripts/live_compare.py` — operator script for both backends; supports
  `--steps`, `--action-limit`, `--max-seconds`, and `--token-budget`.
- `scripts/structured_probe.py` — one-observation/one-JSON-decision spike with
  the `FORM` gate and per-turn transcripts.
- `docs/reports/native-compare-2026-11-30-runs.json` — compact record of the
  900 s capability runs and every structured-driver run, including the
  desktop-UA retries and the consent-seeded B1 batch (actions, tokens, wall,
  reached URL, failure; answers are not oracle-evaluated).
- `docs/live/consent/booking.json` — the recorded consent seed shared by both
  arms. `scripts/structured_probe.py --consent-seed` passes it to the state
  browser; the paired browse profile holds the same two cookies.
- `docs/reports/b1-oracle-2026-12-01.json` — one B1 answer and final page with
  the `oracle.js` result. This is operator evidence, not agent context.
- `docs/reports/b1-trace-2026-12-01.json` — the full action chain of one
  successful 6-action B1 run: decisions, resolved actions, receipts, and the
  observation after each action.
- Previous URL-shortcut smoke: `docs/reports/live-smoke-2026-11-30.md` (not
  matrix evidence).
- B1 post-fix runs: `/tmp/b1-state-fix.json`, `/tmp/b1-browse-fix.json`
  (operator transcripts; not committed).
- B1 900 s runs: `/tmp/b1-browse-900.json`, `/tmp/b1-state-900.json`.
- Structured driver runs: `/tmp/structured-b1.json` through
  `/tmp/structured-b1h.json`.

[#41]: https://github.com/butahlecoq/browser-state/issues/41
[#43]: https://github.com/butahlecoq/browser-state/issues/43
[#44]: https://github.com/butahlecoq/browser-state/issues/44
[#45]: https://github.com/butahlecoq/browser-state/issues/45

## Next

The structured driver removes the free-loop defects: no stale ids, no
argument-less `state_read`, and one compact observation per turn. It costs
11–15k tokens per B1 attempt, so a 20k per-task ceiling is viable on the state
side. The native arm still needs 37.7–77k, so the manifest must record separate
ceilings or a per-observation limit.

The reload, region-aware actions, the completed-dates observation, the consent
seed, and the district/landmark result gate are in place (`7776ebd`, `903eb07`,
`ccf8822`, and this change). What remains:

1. Suggestion activation is **not** a lost `dest_id` in the current site. A
   plain Playwright run that types the district, clicks the suggestion, and
   clicks Search also lands on `/district/...`; a hotel suggestion lands on
   `/searchresults.html?dest_type=hotel`. The district page is the site's result
   surface for a district, which is why the gate accepts it. The earlier
   `dest_id=1685` observation described a different page variant. The activation
   result is still `acknowledged / inconclusive`, so the tool does not say what
   changed; that remains part of
   [#45](https://github.com/butahlecoq/browser-state/issues/45).
2. The date control and the overlay dismissals can return acknowledged/
   inconclusive with no visible change, and the tool result does not separate
   "dispatched, no effect" from "dispatched, effect unknown". That is the other
   half of #45. The promo `Close sheet` click works in the seeded runs, but a
   sign-in sheet without a matching close control still leaves the page inert
   and the destination fill fails with `DOM.focus: Element is not focusable`.
3. B1 now has 3/3 completed state attempts inside 12 actions / 20k tokens /
   300 s, and 0/3 native attempts inside the same limits. Those state attempts
   used a task-shaped driver (see the generality check), so the next step is a
   general-mode observation: structural regions and counts, a bounded slice, and
   an explicit expansion request, with no keyword whitelist, route markers,
   READY nudge, or automatic overlay handling. Re-run B1 and B3 under that mode
   before calling the result a property of the state surface. The next travel
   cells are B3 (price sort) and T1/T3; B2/T2 remain blocked on a per-card
   cancellation fact the page does not render. A first B1 pair set can be
   reported, but it is a surface result, not H4: the native arm still has no
   completed attempt, so a 3-pair series would mostly measure its budget
   failure.
4. The S1–S3 menu block was withdrawn by the operator on 2026-11-30 after the
   origin stayed unreachable behind the Latvia VPN. The bundles and checked
   oracles remain in `docs/live/tasks/`, but no S run was made and the block is
   not part of any result.

Do not report the travel matrix as a full 18-pair comparison. Report it per
site and family: B1 has a measured, consent-seeded state/native pair set; B3 and
the T cells are unmeasured; B2/T2 are blocked; S is withdrawn.
