# Real-task attempts — 2026-12-02

Issue: [#48 S6.19 Run the state arm as a normal OpenCode session with workspace tools](https://github.com/butahlecoq/browser-state/issues/48)

These are real Booking.com attempts from the site root, not fixtures and not a
paired browse comparison. They record limit/failure evidence; they do **not**
claim a task success or an oracle outcome.

## Setup

- Normal-session runner: `scripts/live_compare.py --backend state`, fresh
  temporary browser profile, `--fact-set decision`.
- Decision-picker probe: `scripts/structured_probe.py --task B1`.
- Model: `opencode-go/deepseek-v4.1-flash`.
- Task limits in the normal-session attempts: 12 browser actions, 300 s,
  20,000 tokens. The runner records an exceeded limit but does not hard-stop the
  session; the 600 s run is explicitly research-only.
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

- No B1/B3 success, win, or loss against a native browse arm.
- No `oracle.js` outcome; `live_compare.py` uses a grounded-name smoke check,
  and no answer was produced.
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
