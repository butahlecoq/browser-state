# Native browser vs browser-state — main-page smoke, 2026-11-30

This is an operator smoke, not H4/H5 and not the 18-pair series. It answers one
narrow question: starting from each site's main page, with the same model and
12-step budget, how do OpenCode's native browsing surface and the
`browser_state` MCP bridge compare on the shallow search task?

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
- 12 steps, 300 s cap;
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

## Results

One attempt per cell. Tokens are input + output + reasoning summed across steps;
cache reads are reported separately in the JSON.

| Arm | Task | Success | Tokens | Wall | Steps | Shortcut | Reached |
|---|---|---|---|---|---|---|---|
| Native | B1 | 0/1 | 31,610 | 55.1 s | 12 | no | root |
| State | B1 | 0/1 | 131,227 | 82.4 s | 12 | no | root/acts |
| Native | T1 | 0/1 | 23,118 | 74.6 s | 12 | no | root |
| State | T1 | 0/1 | 54,680 | 68.7 s | 12 | no | root/acts |

Neither surface reached a results page or produced an answer within 12 steps.
No attempt used a search-encoded URL.

Tool usage:

- **Native B1**: `status`, `navigate`, four `snapshot`s, `click`, `screenshot`,
  `scroll`, `eval`. It dismissed the Black Friday sheet, but the snapshot kept
  surfacing promos and never exposed the destination field; the model then took
  screenshots and stopped.
- **State B1**: `navigate`, `snapshot`, repeated `act` and `read`. It did find
  the destination action, but reused stale `state_id`/`action_id` pairs and
  re-filled the same field; the context grew to ~131k tokens.
- **Native T1**: `tabs`, `snapshot`, `click`, `type`, `eval`, `screenshot`.
  It found the destination box and typed, but ran out of steps before dates.
- **State T1**: `navigate`, many `read` calls, `act`, `snapshot`. It spent steps
  reading individual entities and did not reach dates within the budget.

## Operator findings

- `opencode run --standalone` did not expose the workspace MCP catalog to the
  model; the model wrote DeepSeek DSML tool-call markup as text. Running without
  `--standalone` (with `--archived`) fixed the tool channel. This affected both
  surfaces and is a harness bug, not a result.
- The state surface is more expensive per step on these pages: snapshots and
  `state_read` outputs are larger than browse's compact snapshot, and stale
  action ids cause repeated acts.
- The native surface is cheaper but did not complete the main-page search
  either. Its `snapshot` scoped away the Booking search form behind promo
  groups; the model fell back to screenshots.

## Limits

- n=1 per cell; no variance, no median, no significance claim.
- The browse arm reuses one paired profile and closes tabs between attempts; the
  state arm starts a fresh browser. This reset asymmetry is recorded and must be
  removed for a measured series.
- The model is small and the same in both arms. A different model may change the
  outcome.
- This is a surface comparison, not H4 (full vs reduced projection) or H5
  (facts vs entity/action form). It does not justify a default-mode change.

## Evidence

- `docs/reports/native-compare-2026-11-30.json` — every attempt, tool calls,
  token detail, wall time, answer, reached URL.
- `scripts/live_compare.py` — operator script for both backends.
- Previous URL-shortcut smoke: `docs/reports/live-smoke-2026-11-30.md` (not
  matrix evidence).

## Next

The state arm needs the structured-decision driver in
[#41](https://github.com/butahlecoq/browser-state/issues/41), not direct MCP
tool-calling, before the measured comparison. The full paired series is
[#42](https://github.com/butahlecoq/browser-state/issues/42).
