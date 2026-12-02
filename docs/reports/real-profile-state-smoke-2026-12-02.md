# Real-profile state smoke — 2026-12-02

Issue: [#48 S6.19 Run the state arm as a normal OpenCode session with workspace tools](https://github.com/butahlecoq/browser-state/issues/48)

This is an operator smoke, not a paired series and not an oracle run. It exists
to check that the normal-session state arm now reaches real Booking content in a
persistent browser profile, instead of the anti-bot challenge that stopped the
fresh-profile arm.

## Setup

- Runner: `scripts/live_compare.py --backend state`.
- Browser: `BROWSER_STATE_PROFILE=/tmp/browse-profile-key-1796034493`, extensions
  disabled, desktop user agent, same model and task text as the other arm.
- Reset: profile reuse. Cookies and clearance carry over; this is not a
  fresh-context result.
- Limits: 12 browser actions, 300 s, 20k tokens. The smoke records an exceeded
  limit but does not hard-stop the session.
- The browse arm was not run because the paired browse browser was not
  connected. There is no paired delta here.

## Results

| Task | Reached | Steps | Browser actions | Tokens | Wall time | Outcome |
|---|---|---|---|---|---|---|
| B1 | `https://www.booking.com/searchresults.html` | 61 | 38 | 121,849 | 301.8 s | timeout, no answer |
| B3 | `https://www.booking.com/city/jp/kyoto.html` | 51 | 29 | 99,845 | 301.5 s | timeout, no answer |

Raw records:

- `docs/reports/real-profile-b1-smoke-2026-12-02.json`
- `docs/reports/real-profile-b3-smoke-2026-12-02.json`

Both attempts called `state_navigate` (compact), `state_observe`,
`state_expand`, `state_read`, and `state_act` (compact). Neither used a direct
fetch, a native browse tool, or a search-encoded URL; `shortcut` is false in both
records. The browser blocker is therefore resolved: the state arm sees the real
site, not the challenge page.

## Where it stalled

The tool trace shows repeated action cycles rather than a single blocking page:

- B1 alternated destination fills and date selections, returned to
  `index.html` and `searchresults.html`, and used `execute` to search the MCP
  tool catalog. It reached the results URL but never reported three hotel names
  and prices.
- B3 reached the Kyoto city page with date controls and kept cycling through
  date and action ids. It did not reach a priced results list with three names.

The smoke record stores tool inputs, not tool outputs or model reasoning, so this
report does not claim a specific root cause. What it does establish is that the
old "0 actions / challenge page" blocker is gone, and that both tasks exceeded
the action and time limits before producing an answer.

## What is not claimed

- No B1/B3 success, loss, or win against the browse arm.
- No oracle.js outcome; this runner does not evaluate the oracle.
- No H4 sample. A paired comparison needs the browse browser connected and a
  fresh-context or explicitly marked profile-reuse reset.
- No claim that profile reuse is equivalent to a fresh browser.
