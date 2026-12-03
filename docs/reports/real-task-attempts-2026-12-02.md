# Real-task attempts — 2026-12-02

Issue: [#48 S6.19 Run the state arm as a normal OpenCode session with workspace tools](https://github.com/butahlecoq/browser-state/issues/48)

These are real Booking.com and Trip.com attempts from the site root, not
fixtures and not a paired browse comparison. The 20k runs record limit/failure
evidence; the higher-budget decision-picker probes are research-only. No
`oracle.js` evaluation was run.

## Setup

- Normal-session runner: `scripts/live_compare.py --backend state`, fresh
  temporary browser profile, `--fact-set decision`.
- Decision-picker probe: `scripts/structured_probe.py --task B1`.
- Model: `opencode-go/deepseek-v4.1-flash`.
- Task limits in the recorded normal-session attempts: 12 browser actions,
  300 s, 20,000 tokens. The runner records an exceeded limit but does not
  hard-stop the session; the 600 s run is explicitly research-only. The
  operator defaults have since been changed to a 2-minute target with no
  token/action cap; `TaskSpec` still owns the formal limits.
- The paired browse arm was not run: the browse browser is not connected and
  there is no display.
- Every attempt reports `shortcut: false`; none used a search-encoded URL, a
  direct fetch, or a native browse tool.

## Results

| Run | Task | Limit | Steps | Actions | Tokens | Wall | Reached | Outcome |
|---|---|---:|---:|---:|---:|---:|---|---|
| `real-task-b1-state` | B1 | 300 s / 12 / 20k | 50 | 24 | 117,834 | 303.2 s | `booking.com/things-to-do/city/jp/tokyo.html` | timeout, no answer |
| `real-task-b3-state` | B3 | 300 s / 12 / 20k | 54 | 29 | 103,488 | 301.5 s | `booking.com/searchresults.html` | timeout, no answer |
| `real-task-b3-state-long` | B3 | 600 s / 12 / 300k | 78 | 42 | 212,356 | 600.2 s | `booking.com/region/jp/kyoto.html` | timeout, no answer; research-only |
| `real-task-b1-probe` | B1 | 300 s / 12 / 20k | 3 | 3 | 26,957 | 62.1 s | `booking.com/` | `token_budget`, no answer |

Raw records:

- `docs/reports/real-task-b1-state-2026-12-02.json`
- `docs/reports/real-task-b3-state-2026-12-02.json`
- `docs/reports/real-task-b3-state-long-2026-12-02.json`
- `docs/reports/real-task-b1-probe-2026-12-02.json`

## Positive B1 result with limits removed

After removing the operator limits for a state-only diagnostic, the normal
OpenCode session completed B1 from the site root:

```text
success: true
failure: null
shortcut: false
steps: 99
actions: 50
tokens: 243,953
wall: 611.0 s
reached: https://www.booking.com/district/jp/tokyo/ginza.html
page title: The best hotels in Ginza, Tokyo, Japan
```

Answer:

```json
{"properties":[
  {"name":"MUJI HOTEL GINZA","total_price":"€436.78"},
  {"name":"THE BLOSSOM HIBIYA","total_price":"€303.12"},
  {"name":"Imperial Hotel Tokyo","total_price":"€493.22"}
]}
```

The grounded-name check found all three names on the reached page
(`grounded: 3`, `matched: 3`). The run used the persistent profile
`/tmp/browse-profile-key-1796034493` with extensions disabled, so it is a
profile-reuse reset limitation, not a fresh-context result.

The prompt was also given one generic stop rule: after producing the answer, do
not call more tools or navigate again. Without it, the previous run answered
correctly but navigated back to the home page, so the final-page check missed the
names. This is not a site-specific hint.

Command shape:

```bash
python3 scripts/live_compare.py --backend state --tasks B1 --repetitions 1 \
  --max-seconds 1800 --token-budget 10000000 --action-limit 1000 --steps 300 \
  --state-profile /tmp/browse-profile-key-1796034493 --state-disable-extensions \
  --out /tmp/b1-state-unlimited2.json
```

Raw record: `docs/reports/real-task-b1-state-unlimited-2026-12-02.json`.

This is a **real task success** under the grounded-name smoke check, but it is
**outside the 12-action/300s/20k-token task limits** and is **not** an
`oracle.js` evaluation. It shows that the earlier failures were limit-bound, not
a missing ability to complete B1.

### Fresh-profile repeat

A fresh temporary profile with the same removed limits produced the same three
names but failed the final-page check:

```text
success: false
failure: page_missing_name
steps: 54
actions: 26
tokens: 189,585
wall: 388.8 s
reached: https://www.booking.com/city/jp/tokyo.html
page: 10 Best Tokyo Hotels, Japan (From € 37)
grounded: 3 / matched: 2
```

Answer names were MUJI HOTEL GINZA, THE BLOSSOM HIBIYA, and Imperial Hotel
Tokyo. This is a near-success with no shortcut: the answer was produced, but one
name was not on the final page. The persistent-profile run above is the
grounded-name success.

Raw record: `docs/reports/real-task-b1-state-unlimited-fresh-2026-12-02.json`.

## Two-minute optimization attempts

After the positive 611 s run, the prompt was tightened with generic efficiency
rules: small caps, expand by query, check the form after each action, do not
re-click an open date control, and answer immediately on a results page.

| Run | Task | Steps | Actions | Tokens | Wall | Reached | Outcome |
|---|---|---:|---:|---:|---:|---|---|
| `real-task-b1-2min-a` | B1 | 34 | 16 | 103,996 | 180.2 s | `booking.com/landmark/jp/ginza-station.html` | timeout, no answer |
| `real-task-b1-2min-b` | B1 | 27 | 21 | 125,592 | 180.2 s | `booking.com/` | timeout, no answer |

Both runs reached real Booking pages and used the state tools, but the normal
session still did not produce an answer inside the 2-minute target. The first
reached a Ginza landmark page with hotels, then navigated back to the home page
and restarted. The second returned home twice.

The decision-picker B1 run above is the only measured real-task path that fits
2 minutes: 7 actions, 97.0 s, 67,766 tokens, real three-property answer. It is a
bounded decision loop, not the normal workspace-agent session.

Raw records:

- `docs/reports/real-task-b1-2min-a-2026-12-03.json`
- `docs/reports/real-task-b1-2min-b-2026-12-03.json`

## Higher-budget decision-picker probes

The same `structured_probe.py` decision path was also run with a 200k token
budget to separate task feasibility from the 20k limit. These are
**research-only** runs; they are not valid 20k task results.

| Run | Task | Actions | Tokens | Wall | Reached | Outcome |
|---|---|---:|---:|---:|---|---|
| `real-task-b1-probe-long` | B1 | 7 | 67,766 | 97.0 s | `booking.com/district/jp/tokyo/ginza.html` | answer with three priced properties |
| `real-task-t1-probe-long` | T1 | 12 | 28,688 | 133.6 s | `us.trip.com/hotels/list?...searchValue=**` | action limit, no answer |

B1 answer:

```json
{"properties":[
  {"name":"MUJI HOTEL GINZA","total_price":"€357.13"},
  {"name":"THE BLOSSOM HIBIYA","total_price":"€301.01"},
  {"name":"Imperial Hotel Tokyo","total_price":"€340.59"}
]}
```

The B1 page after the answer reported check-in `Mon, Dec 7`, check-out
`Mon, Dec 21`, and ten priced cards. This is real task success on the site, but
at 67,766 tokens it is **outside the 20k limit**. T1 reached a Trip.com list URL
but exhausted 12 actions; its `searchValue=**` shows the search control is still
not usable in this probe.

Raw records:

- `docs/reports/real-task-b1-probe-long-2026-12-02.json`
- `docs/reports/real-task-t1-probe-long-2026-12-02.json`

## What the traces show

- The normal session used `state_navigate` (compact), `state_observe`,
  `state_expand`, `state_read`, and `state_act` (compact). The model-tool path
  works; this is not a missing-tool failure.
- B1 and B3 both exceeded 12 actions and 20k tokens before an answer. The
  extended B3 run still exceeded 12 actions and spent 212k tokens in 600 s.
- The tool traces contain repeated date/action cycles. The state surface changed
  and the model re-observed, but it did not converge on three priced properties
  and never produced an answer object.
- The decision-picker probe reached the Booking home page and spent 26,957
  tokens after two decisions. Its observation contained a very large homepage
  link list (hundreds of city links) plus a region expansion; the 20k token
  budget was exhausted before search. This is a compact-surface token-cost
  issue, not a browser launch issue.
- Fresh-profile anti-bot was not the blocker in these attempts: B1 and B3
  reached real Booking content.

## What is not claimed

- No B1/B3 win or loss against a native browse arm.
- No `oracle.js` outcome; `live_compare.py` uses a grounded-name smoke check,
  and the decision-picker probe does not evaluate `oracle.js`.
- The B1 decision-picker answer is a real task answer but is not a valid 20k
  result; it used 67,766 tokens.
- The positive B1 normal-session run used 243,953 tokens and a reused profile;
  it is not a valid 20k or fresh-context result. The fresh-profile repeat
  produced an answer but matched only two names on its final page.
- No H4/H5 sample. This is not a paired projection comparison.
- No claim that the 600 s / 300k B3 run is a valid task result; it is
  research-only and outside the declared limits.
- No model reasoning output was captured, only tool inputs/outputs and counters.

## Next evidence needed

- Reduce compact-observation token cost on link-heavy homepages so a 20k budget
  can reach the search controls.
- Make date/action state easier to read, or record which repeated action cycle
  blocked the agent, before changing the agent prompt.
- Run the paired browse arm only when the native surface is verified and
  connected; otherwise record `insufficient data`.
