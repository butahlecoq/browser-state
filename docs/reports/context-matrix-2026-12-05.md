# Context-policy matrix after visible-control capture

Issue: [#89 S6.59](https://github.com/butahlecoq/browser-state/issues/89)

This reruns the B1 matrix after #80 made capture request `display` and
`visibility` and after #88 stopped orphaning Chromium. Hidden-calendar actions
are gone, so the size and shape of an observation changed enough that the
previous matrix no longer applies.

## One attempt per cell

240 s cap, fresh profile, current `state-harness` at `5c91e55`.

| Variant | Observation | Verify | Plan | Success | Wall | Actions | Tokens | Turns |
|---|---|---|---:|---:|---|---:|---:|---:|---:|
| full | 120/220 | no | no | **yes** | 229.6 s | 15 | 129,536 | 16 |
| full_verify | 120/220 | yes | no | **yes** | 183.2 s | 11 | 102,907 | 11 |
| full_plan_verify | 120/220 | yes | yes | no | 254.7 s | 15 | 128,909 | 15 |
| compact | 32/40 | no | no | **yes** | 113.6 s | 10 | 38,180 | 14 |
| compact_verify | 32/40 | yes | no | no | 255.3 s | 18 | 56,685 | 18 |
| compact_plan_verify | 32/40 | yes | yes | no | 268.7 s | 19 | 65,993 | 20 |
| ondemand | 32/0 | no | no | no | 248.9 s | 15 | 72,995 | 27 |
| ondemand_verify | 32/0 | yes | no | no | 245.0 s | 16 | 90,379 | 34 |
| ondemand_plan_verify | 32/0 | yes | yes | no | 244.6 s | 15 | 88,357 | 30 |

Raw cells: `docs/reports/context-matrix-2026-12-05/oneshot/`.

## Repetitions

Three repetitions each for the cell that won on success and wall, plus the old
reliability default and its verifier variant.

| Variant | Run 1 | Run 2 | Run 3 | Pass@3 | Wall range | Token range |
|---|---|---:|---:|---:|---|---|
| compact | **success**, 113.5 s / 26,875 | **success**, 153.7 s / 45,737 | **success**, 194.2 s / 53,768 | **3/3** | 114–194 s | 27k–54k |
| full | timeout, 246.1 s / 127,691 | timeout, 246.6 s / 137,618 | timeout, 247.4 s / 123,855 | 0/3 | — | — |
| full_verify | success, 298.1 s / 155,441 | timeout, 288.7 s / 135,367 | timeout, 262.3 s / 162,247 | 1/3 | 298 s | 155k |

Raw cells: `docs/reports/context-matrix-2026-12-05/reps/`.

The one `full_verify` "success" finished at 298 s. The 240 s cap is checked
between turns, so a slow model call can land after it; for a 240 s budget this
cell is not a win.

## Findings

1. **`compact` (32/40) is the only repeatable cell.** 3/3, 114–194 s, 27k–54k
   tokens. It is already the CLI default; the matrix now supports keeping it.
2. **`full` is not the reliable default any more.** It succeeded once at
   229.6 s and then timed out 3/3 at ~246 s. The extra 220-action expansion
   gives the model more to read and more ways to wander.
3. **Verification and planning do not pay on B1.** `compact_verify` rejected a
   valid-looking answer at turn 10, kept the model working, and timed out at
   255 s; all three plan cells timed out. The one verified success exceeded the
   cap.
4. **No auto-expand is not enough.** `ondemand` (32/0) timed out in all four
   runs with 25–34 turns: the model has to discover the form region and expand
   it before it can set dates. Auto-expanding the form region is the useful
   part of the compact policy, not the raw action cap.
5. **The old conclusion was an artifact of hidden actions.** Before #80 the
   small observations lost reliability because the model could click phantom
   calendar cells; full observation accidentally looked safer. Removing the
   phantom actions makes the small observation both faster and reliable.

## Recommendation

- Keep `--observe-cap 32 --expand-cap 40` as the default.
- Do not add the verifier or delegated plan to the default path for B1; keep
  them available for tasks whose answers need coverage checks.
- Next evidence should be cross-task, not more B1 cells. B3 was attempted in
  `docs/reports/b3-compact-2026-12-05.md`; its first 3/3 was a sort-gate false
  positive and the corrected result is 0/3. Compact alone also timed out on B3.
- The next delivery lever is viewport/main-first plus an offscreen index only
  if it beats 3/3 on a second task. The current data does not justify the
  added machinery.

## Caveats

- One task, one model, 240 s budget; `compact` passes 3/3 but wall varies by
  80 s across runs.
- The 240 s cap is enforced between turns, so a slow call can exceed it. Rows
  with wall > 240 s are marked as over-budget in the findings.
- No orphaned `browser-state-cdp-*` Chromium process remained after either the
  one-shot series or the repetitions.
