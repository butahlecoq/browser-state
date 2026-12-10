# Combined v3, post-projection run

Date 2026-12-10. Suite `live-feedback-combined-v3`, SHA-256
`c5a4b156b9dda8def5117f396cef161d67a117188882876902824eb58fc41210`.
Product commit `733e9c1`. Complete valid pairing: 22/22 cells.

This is the same suite after the A1 keyed-index projection change. It is a new
series, not a replacement of the previous v3 run.

## Result

**11/11 both arms.** State is still slower and heavier.

| Metric | State | Browse | State / browse |
|---|---:|---:|---:|
| Pass | 11/11 | 11/11 | equal |
| Wall | 290.1 s | 237.3 s | 1.22× |
| Recorded tokens | 257,926 | 174,158 | 1.48× |
| Tool calls | 59 | 56 | 1.05× |

| Task | State wall / browse | State tokens / browse | Calls state / browse |
|---|---:|---:|---:|
| LF1 | 22.3 / 19.9 s | 26.5 / 16.7 k | 4 / 5 |
| LF2 | 18.6 / 23.4 s | 44.4 / 15.2 k | 3 / 4 |
| LF3 | 15.9 / 17.2 s | 20.9 / 16.9 k | 3 / 5 |
| LF4 | 13.8 / 16.9 s | 19.5 / 15.2 k | 2 / 4 |
| LF5 | 47.5 / 21.1 s | 74.2 / 16.1 k | 8 / 5 |
| LF6 | 17.6 / 18.8 s | 20.9 / 15.8 k | 2 / 4 |
| HF1 | 36.0 / 26.9 s | 11.9 / 15.6 k | 8 / 6 |
| HF2 | 18.9 / 21.1 s | 6.6 / 14.5 k | 5 / 4 |
| HF3 | 31.3 / 16.6 s | 11.6 / 14.9 k | 9 / 5 |
| HF4 | 15.7 / 17.8 s | 5.8 / 14.9 k | 4 / 5 |
| HF5 | 52.4 / 37.6 s | 15.6 / 18.4 k | 11 / 9 |

## What the projection fix changed

The previous v3 run was state 308.8 s / 259,458 / 55 versus browse
261.4 s / 176,532 / 66.

LF5 state fell from 90.2 s to 47.5 s. The projection change removed repeated
linear scans; on the standalone 36k-node example Flat projection fell from
14.5 s to 0.14 s. Capture is now the dominant LF5 cost: about 5.8 s per full
capture in the same example, and LF5 state still uses eight calls.

This is real progress on Path A, but not an overtake. State remains 1.22× slower
and 1.48× heavier overall; the remaining gap is capture (full DOM/AX rebuild)
and the agent's call pattern on large/interactive pages.

## Caveats

- Browser/model runs are stochastic; browse also changed between the two v3
  runs (261.4 s / 66 calls to 237.3 s / 56 calls).
- The projection fix is measured on the standalone example and on LF5; the
  suite run is the end-to-end check.
- No valid failure was replaced or retried.

## Evidence

- Run directory: `~/.cache/opencode-tmp/opencode/lf-combined-v3-2026-12-10d/`.
- Manifest: product commit `733e9c1`, suite SHA above, same 420 s / 60 turns /
  1M token limits, model `opencode-go/deepseek-v4.1-flash`.
- Projection profile: `docs/reports/lf5-stage-profile-2026-12-10.md`.
- CI for the projection commit: `48539650941` green.
