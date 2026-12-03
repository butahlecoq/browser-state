# Native browse vs browser-state — first comparative evidence

Issue: [#42 S6.13](https://github.com/butahlecoq/browser-state/issues/42)

This is a paired-surface smoke, not a causal win/loss or an `oracle.js` run.
Both arms use the same model (`opencode-go/deepseek-v4.1-flash`), the same B1/B3
goal text, and no artificial token/action/time cut for the long runs.

## Setup

- **Browse:** official `@opencode/browse` 0.1.5 from `anomalyco/browse`,
  untouched, loaded as a headless Chromium extension with remote debugging and
  paired to the relay. Tab-level reset; reused paired profile.
- **State:** `scripts/live_compare.py --backend state`, persistent profile
  `/tmp/browse-profile-key-1796034493`, extensions disabled; profile reuse, not
  a fresh context.
- **Decision-picker:** `scripts/structured_probe.py`, the bounded JSON loop.
- The state arm answers through `browser_state_*`; browse uses
  `browse_click/type/fill/navigate/eval/snapshot`.
- Success is the existing grounded-name smoke check: three names reported,
  three present in tool output, three on the final page. It is not `oracle.js`.
- The final-page check is strict. A state run that answers from a result page
  and then navigates away can be marked `page_missing_name` even when the answer
  itself is plausible. That is a real limitation of the current checker.

## Results

| Task | Arm | Wall | Steps | Actions | Tokens | Final page | Outcome |
|---|---|---:|---:|---:|---:|---|---|
| B1 | browse | 258.9 s | 63 | 29 | 82,248 | `searchresults.html?...Ginza...` | success, 3/3 matched |
| B1 | state | 611.0 s | 99 | 50 | 243,953 | `district/jp/tokyo/ginza.html` | success, 3/3 matched |
| B1 | state rep 2 | 1,020.3 s | 166 | 106 | 254,909 | `things-to-do/city/jp/tokyo.html` | `page_missing_name`; answer produced |
| B3 | browse | 548.6 s | 101 | 37 | 93,310 | `searchresults.html?...Kyoto...order=price` | success, 3/3 matched |
| B3 | state | 1,012.8 s | 164 | 100 | 246,028 | `searchresults.html` | `page_missing_name`; answer names not on final page |
| B1 | decision-picker | 97.0 s | — | 7 | 67,766 | `district/jp/tokyo/ginza.html` | success, 3/3 matched |

Raw records:

- `docs/reports/native-vs-state-b1-browse-2026-12-03.json`
- `docs/reports/native-vs-state-b1-state-rep2-2026-12-03.json`
- `docs/reports/native-vs-state-b3-browse-2026-12-03.json`
- `docs/reports/native-vs-state-b3-state-2026-12-03.json`
- `docs/reports/real-task-b1-state-unlimited-2026-12-02.json` (state B1 success)

## What the evidence says

- Browse completed both B1 and B3 and ended on the result page with all reported
  names present. It used roughly **2–4x less wall time and 2–3x fewer tokens**
  than the successful state normal-session runs.
- State has one confirmed B1 success but is unstable: a repeat produced a
  plausible answer from a different page and failed the final-page check. B3
  produced a plausible answer but the final page was not the result page.
- The state **decision-picker** is faster than browse (97 s vs 259 s on B1) but
  is a bounded JSON loop, not the normal workspace-agent session. It is not the
  same harness as the browse arm.
- The browse advantage observed here is operational: fewer steps, less context,
  and it stays on the results page. It is not a statistically supported
  surface win: n=1 per task, different tool prompts, different reset modes, and
  the state checker penalizes post-answer navigation.

## Caveats

- Headless browse extension + CDP pairing is not the normal desktop flow.
- Browse uses a paired profile with tab-level reset; state uses a persistent
  profile with extensions disabled. Both are profile reuse, not fresh contexts.
- No `oracle.js`; no B2/T1/T3; no repeated paired series.
- The final-page check is sensitive to navigation after the answer. A better
  checker would capture the page at the answer turn.
- The state decision-picker result is not a normal-session result.

## Next measurement

1. Capture the page at the answer turn (or freeze navigation after the answer)
   so the state checker does not fail a valid answer.
2. Run B1/B3 repeated pairs with the same profile/reset policy and record
   variance.
3. Add T1 and B2; keep B2 blocked and named.
4. Only then decide whether browse has a durable native advantage or the result
   is harness/task-specific.
