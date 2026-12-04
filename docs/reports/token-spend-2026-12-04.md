# What is inside the 200k B1 token spend?

Issue: [#85 S6.55](https://github.com/butahlecoq/browser-state/issues/85)

## Reported tokens are not one observation

The `tokens` value in `structured_probe` is cumulative **input + output +
reasoning** across turns. It excludes `cache_read`, and before this analysis it
also excluded the plan and verifier calls.

Instrumented B1 plan+verify at 240 s (auto-expand still on):

| Turn | Input | Output | Reasoning | Cache read | Prompt chars | Observation chars |
|---:|---:|---:|---:|---:|---:|---:|
| 1 | 9,950 | 19 | 144 | 0 | 31,776 | 30,864 |
| 2 | 9,301 | 11 | 62 | 9,856 | 32,038 | 31,126 |
| 3 | 9,290 | 11 | 67 | 19,072 | 30,036 | 29,124 |
| 4 | 9,289 | 11 | 21 | 28,288 | 30,042 | 29,130 |
| 5 | 9,298 | 11 | 18 | 37,504 | 30,049 | 29,137 |
| 6 | 7,227 | 11 | 283 | 46,720 | 22,115 | 21,203 |
| 7 | 7,214 | 11 | 28 | 53,888 | 22,122 | 21,209 |
| 8 | 7,211 | 11 | 81 | 61,056 | 22,129 | 21,216 |
| 9 | 7,232 | 107 | 3,290 | 68,224 | 22,238 | 21,325 |

Totals: **80,209 reported** = 76,012 input + 203 output + 3,994 reasoning;
**324,608 cache-read**. The observation alone is 21–31k characters per turn
(about 5–8k tokens). The 192k plan+verify run at 600 s is the same pattern over
21 turns: roughly 9k reported tokens per turn.

## The dominant cost

1. **Auto-expanding the form/calendar region with cap 220 every turn.** The
   observation is 21–31k chars, mostly action lines from the booking form and
   calendar. It is re-sent on every turn.
2. **A 120-action baseline surface.** Even before the form expansion, the action
   sample is large.
3. **Many turns.** Each turn pays for the current observation plus session
   history; cache-read is large (324k) even when reported input is lower.
4. **Verifier/planner calls.** These were not counted in the 192k total; they
   are model calls too.
5. **Reasoning spikes.** A single turn can add 3.3k reasoning tokens when the
   model tries to answer.

## Expand-on-demand cuts the observation

Same B1 at 240 s with `--expand-cap 0` (no auto-expansion):

| Metric | Auto-expand | On demand |
|---|---:|---:|
| Reported tokens | 80,209 | **29,534** |
| Input | 76,012 | 28,177 |
| Output | 203 | 152 |
| Reasoning | 3,994 | 1,205 |
| Cache read | 324,608 | 150,400 |
| Observation chars | 21–31k | 2.6–3.4k |
| Turns | 9 | 12 |
| Actions | 9 | 8 |
| Outcome | timeout | timeout |

Removing the automatic 220-action form expansion cuts reported tokens by about
**63%** and observation size by about **85%**. The model then uses explicit
`expand` decisions (four times), which raise the observation to ~13.6k chars
only on those turns.

The on-demand run still timed out at 240 s, so this is not yet a task win. It
shows that most of the 200k is **repeated form/calendar delivery**, not the
task's actual evidence.

At 600 s the on-demand run used 117,507 reported tokens over 40 turns (22
actions) and ended at the turn limit without an answer. Auto-expand at 600 s
used 192,080 tokens over 21 turns and timed out. So the auto-expand version
spends more per turn, while the on-demand version spends more turns; neither is
a task-speed win yet.

## What to change

- Default to a small observation and **expand the form/calendar on demand**.
- Keep a compact offscreen index so the model knows what it is missing.
- Count plan and verifier calls in the token total.
- Measure task success and wall time, not bytes. A smaller observation that
  causes more scroll/expand turns may still be slower.

## Turn-limit bug

The 40-turn on-demand run ended with no answer and `error: null`; the loop simply
exhausted `range(1, 41)`. `structured_probe` now reports `turn_limit` when the
loop ends without an answer or a more specific error.

## Note on cache

The reported 200k is already large; the cache-read total is larger. Cache read
reduces price and latency, but it is still context the model must process. Any
claim about token cost must say whether it includes cache.

## Next

- Finish the 600 s on-demand run; if it succeeds, compare wall/tokens against the
  auto-expand 600 s run.
- Then add a viewport-first observation with offscreen counts and on-demand
  expansion; keep full state available.
