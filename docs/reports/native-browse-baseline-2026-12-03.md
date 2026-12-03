# Clean official browse baseline — 2026-12-03

Question: can the untouched latest `opencode-browse` from `anomalyco/browse`
run the same real tasks in this environment, without our state additions?

## Setup

- Package: `@opencode/browse` **0.1.5**, repository
  `git+https://github.com/anomalyco/browse.git`; no local patch.
- Extension: the current Chrome Web Store CRX for
  `mfnicocicmmlkpjnaffgihfjhdgjkdjg`, loaded unpacked in headless Chromium.
  The manifest `key` was preserved from the CRX so the store extension id still
  matches the paired browser token.
- Browser: `/usr/bin/chromium --headless=new --remote-debugging-port=9227`,
  profile `/tmp/browse-store-profile2`.
- Pairing: `browse pair`, then the onboarding page's Pairing code field and
  Pair button via CDP. `browse status --json` reports
  `connected: true`, protocol 3, version 0.1.5.
- Runner: `scripts/live_compare.py --backend browse --tasks B1`.
- Model/prompt: same `opencode-go/deepseek-v4.1-flash`, same B1 goal and
  2-minute target as the state runs.

This is a **headless debugging setup**, not the user's normal desktop browse
session. The extension and relay are the official ones; the task wrapper is
ours.

## Result — long run

With the timeout removed (1800 s cap), the clean browse arm solved B1:

| Task | Wall | Steps | Actions | Tokens | Reached | Outcome |
|---|---:|---:|---:|---:|---|---|
| B1 | **258.9 s** | 63 | 29 | 82,248 | `booking.com/searchresults.html?...` | success, 3 grounded / 3 matched |

Answer:

```json
{"properties":[
  {"name":"Hotel GrandBach Tokyo Ginza","total_price":"€6,107"},
  {"name":"Millennium Mitsui Garden Hotel Tokyo - Ginza","total_price":"€5,438"},
  {"name":"Imperial Hotel Tokyo","total_price":"€8,795"}
]}
```

Raw record: `docs/reports/native-browse-b1-long-2026-12-03.json`.

The final URL contains search parameters because the agent submitted the page's
own form; it was not a direct navigation to an encoded URL, so `shortcut` stays
false. The run used `browse_click` (20), `browse_eval` (17), `browse_snapshot`
(8), `browse_navigate` (5), `browse_fill` (4), `browse_wait_for` (4), plus
network/emulation helpers.

## Result — bounded runs

| Task | Wall | Steps | Actions | Tokens | Reached | Outcome |
|---|---:|---:|---:|---:|---|---|
| B1 | 120.3 s | 32 | 11 | 29,102 | `booking.com/` | timeout, no answer |

Raw record: `docs/reports/native-browse-b1-2026-12-03.json`.

`shortcut: false`; the browse-specific tools are the native surface, not a
shortcut. The trace used `browse_snapshot`, `browse_eval`, `browse_click`,
`browse_fill`, `browse_type`, `browse_press`, `browse_screenshot`,
`browse_wait_for`, and `browse_dialog`. It reached the Booking home page and
worked the form, but did not produce three priced properties before the timeout.

An earlier 300 s attempt reached `booking.com/district/jp/tokyo/ginza.html` but
also timed out without an answer (64 steps, 63,281 tokens). Its `shortcut` flag
was falsely true because the old metric counted every `browse_*` tool as a
direct-fetch shortcut; `live_compare.py` now excludes the browse arm's own
tools and counts granular `browse_click`/`type`/`fill`/`press`/`select`/
`navigate` calls as actions.

## Comparison

- Clean browse B1 at 120 s: timeout, 32 steps, 29,102 tokens.
- Clean browse B1 with no timeout: **success, 63 steps, 29 actions, 258.9 s, 82,248 tokens**.
- State B1 at 120 s: timeout, 24 steps, 97,525 tokens.
- State B1 with no timeout: success, 99 steps, 50 actions, 611 s, 243,953 tokens.
- Decision-picker B1: success, 7 actions, 97 s, 67,766 tokens.

In this controlled headless setup, the stock browse surface is technically
runnable but does not solve B1 within two minutes with the same model/prompt.
The earlier claim that browse works well on the operator's own tasks is not
contradicted; this run differs in browser pairing, headless presentation, task,
model and prompt. It does show that "browse" alone is not an automatic 2-minute
success.

## Caveats

- Headless extension load and CDP pairing are not the normal desktop flow.
- The browse chrome profile is reused; no fresh-context claim.
- No `oracle.js` evaluation; the result is the grounded-name smoke check.
- One attempt per arm; no paired delta or win/loss claim.
- The browse arm uses CSS selectors and DOM eval; the state arm uses projected
  actions. They are different surfaces, not a projection-only comparison.
