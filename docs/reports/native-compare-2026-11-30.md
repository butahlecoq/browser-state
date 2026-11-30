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

## Limits

- n=1 per cell; no variance, no median, no significance claim.
- The browse arm reuses one paired profile and closes tabs between attempts; the
  state arm starts a fresh browser. This reset asymmetry must be removed for a
  measured series.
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
- Previous URL-shortcut smoke: `docs/reports/live-smoke-2026-11-30.md` (not
  matrix evidence).

## Next

The state arm needs the structured-decision driver in
[#41](https://github.com/butahlecoq/browser-state/issues/41), and a faster
observation path before a 5-minute attempt can finish. The full paired series is
[#42](https://github.com/butahlecoq/browser-state/issues/42).
