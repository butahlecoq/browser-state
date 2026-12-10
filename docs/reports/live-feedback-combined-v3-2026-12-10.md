# Combined live feedback v3: 11/11 both, state still heavier

Date 2026-12-10. Suite `live-feedback-combined-v3`, SHA-256
`c5a4b156b9dda8def5117f396cef161d67a117188882876902824eb58fc41210`.
Product commit `546d275`. Complete valid pairing: 22/22 cells, no invalid cells.

## Result

**11/11 for browser-state and 11/11 for OpenCode browse.** Equal completion.
State remains slower and records more tokens, but uses fewer tool calls.

| Metric | State | Browse | State / browse |
|---|---:|---:|---:|
| Pass | 11/11 | 11/11 | equal |
| Wall | 308.8 s | 261.4 s | 1.18× |
| Recorded tokens | 259,458 | 176,532 | 1.47× |
| Tool calls | 55 | 66 | 0.83× |

Per task:

| Task | State wall / browse | State tokens / browse | Calls state / browse |
|---|---:|---:|---:|
| LF1 Python | 21.0 / 16.1 s | 33.4 / 15.7 k | 4 / 4 |
| LF2 MDN | 20.3 / 21.8 s | 43.4 / 15.3 k | 3 / 4 |
| LF3 Ensembl | 13.0 / 19.4 s | 20.2 / 19.1 k | 2 / 6 |
| LF4 PostgreSQL | 11.8 / 29.4 s | 20.4 / 16.4 k | 2 / 7 |
| LF5 Rust (35k nodes) | 90.2 / 28.7 s | 72.4 / 16.7 k | 7 / 8 |
| LF6 Wikipedia | 22.1 / 13.8 s | 22.7 / 15.1 k | 4 / 3 |
| HF1 late content | 18.6 / 20.4 s | 6.1 / 14.8 k | 4 / 5 |
| HF2 number field | 21.0 / 15.3 s | 7.7 / 14.5 k | 4 / 4 |
| HF3 dropdown | 36.4 / 21.1 s | 13.8 / 14.7 k | 10 / 4 |
| HF4 checkbox | 18.9 / 21.2 s | 6.5 / 15.0 k | 6 / 5 |
| HF5 demo login | 35.7 / 54.1 s | 12.9 / 19.3 k | 9 / 16 |

State wins wall on LF3, HF1, HF4 and HF5; browse wins LF5 and HF3 by a wide
margin. State records fewer tokens on LF3, HF1, HF2, HF4 and HF5.

## Change from v2

The v2 11-task series was state 519.1 s / 273,966 tokens / 86 calls versus
browse 270.6 s / 195,793 / 58. v3 state is 308.8 s / 259,458 / 55: wall down
40.5%, calls down 36%, tokens down 5.3%. Browse is 261.4 s / 176,532 / 66.

The main state fix was making `state_eval` capture optional: the v2 LF5 state
arm spent a full recapture after each eval on the 35k-node Rust page and hit the
420 s wall limit. With `observe=false` by default, LF5 state returned to 90.2 s
and passed.

## Suite correction and retained attempts

- v2 HF5 failed for both arms because the visible `#flash` text includes the
  dismiss glyph `×`, while the expected message did not. v3 adds a task opt-in
  that trims a trailing close glyph from the `flash` answer only. Other fields
  are compared exactly.
- The first v2 run (`lf-combined-v2-2026-12-10`) is retained as a superseded
  attempt: state 9/11, browse 10/11. It is not overwritten.
- A first v3 attempt (`lf-combined-v3-2026-12-10b`) was interrupted by a
  benchmark cleanup bug closing an already-vanished target. The runner now
  tolerates that specific error; the attempt is retained, not counted as a
  product result.
- The final v3 run is `lf-combined-v3-2026-12-10c`. No valid failure was
  replaced or retried.

## Verdict

On this mini benchmark, quality is **at parity**: both arms complete every task.
This is a catch-up from the v2 state 9/11, not an overtake. The honest remaining
gap is cost: state is 1.18× slower and records 1.47× tokens, with fewer calls.
The large-page LF5 path is still the dominant state cost.

## Evidence

- Suite: `benchmarks/tasks/live-feedback-combined-v3.json`.
- Run manifest: product commit `546d275`, suite SHA above, binary SHA
  `abc64b3c27f283c82b872fb04981ed090766352e1700a87c2d3c141f1495c025`,
  model `opencode-go/deepseek-v4.1-flash`, 420 s / 60 turns / 1M recorded
  tokens.
- Summaries and per-cell artifacts are under
  `~/.cache/opencode-tmp/opencode/lf-combined-v3-2026-12-10c/`; the manifest
  records the frozen runner, pass1 helper, browser, and competitor versions.
- CI for the product and runner changes is green; the TLA+ job reports 8
  baselines and 29 rejected mutants.
