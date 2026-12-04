# Context-policy matrix on B1

Issue: [#87 S6.57](https://github.com/butahlecoq/browser-state/issues/87)

## Matrix

One B1 attempt per cell, 240 s cap, fresh browser, generic observation and
visible-action contract. `full` = 120 action lines + form expand 220;
`compact` = 32 + expand 40; `ondemand` = 32 + no auto-expand.

| Variant | Observation | Verify | Plan | Success | Wall | Actions | Tokens | Turns |
|---|---|---|---:|---:|---|---:|---:|---:|---:|
| full | 120/220 | no | no | **yes** | 176.0 s | 12 | 109,452 | 14 |
| full_verify | 120/220 | yes | no | no | 315.3 s | 13 | 100,635 | 12 |
| full_plan_verify | 120/220 | yes | yes | no | 285.5 s | 12 | 98,101 | 11 |
| compact | 32/40 | no | no | no | 242.0 s | 8 | 21,364 | 8 |
| compact_verify | 32/40 | yes | no | **yes** | 250.5 s | 10 | 30,832 | 10 |
| compact_plan_verify | 32/40 | yes | yes | no | 244.4 s | 15 | 52,613 | 17 |
| ondemand | 32/0 | no | no | no | 245.0 s | 7 | 23,777 | 9 |
| ondemand_verify | 32/0 | yes | no | **yes** | 170.9 s | 10 | 47,007 | 20 |
| ondemand_plan_verify | 32/0 | yes | yes | no (exit 1) | 259.2 s | — | — | — |

**Superseded:** the capture change in #80 (requesting `display`/`visibility`)
removes hidden actions and changes every observation, so these cells no longer
describe the current delivery. Superseded by
`docs/reports/context-matrix-2026-12-05.md`.

Raw cells: `docs/reports/context-matrix-cells/`.
Summary: `docs/reports/context-matrix-2026-12-04.json`.

## Repeat checks

The one-shot matrix is not enough, and the repeats changed the picture:

- **full** (no verify): 3/3 at 240 s in the earlier series; this matrix cell is
  consistent with that. It is the only reliable 240 s success here.
- **ondemand_verify**: first run success at 170.9 s / 47k; repeat timed out at
  246.7 s / 33.9k without an answer. So **1/2**, not reliable.
- **compact_verify**: first run success at 250.5 s / 31k; the second run did not
  finish inside the matrix wrapper's 420 s bound. It is not established as
  reliable.

## What the matrix says

1. **Full observation is reliable but expensive.** 109k tokens for a 176 s B1.
2. **Small observations cut tokens 3–5x but lose reliability.** compact and
   ondemand without verification time out; compact/ondemand with verification
   sometimes succeed and sometimes time out.
3. **Verification is not a free add-on.** full_verify timed out, ondemand_verify
   was 1/2, and the verifier adds a model call and can reject an answer the
   executor cannot repair in time.
4. **Delegated planning did not help B1 in this matrix.** full/compact plan
   variants timed out; ondemand_plan_verify exited 1.
5. **Token-only wins are not task wins.** The 21–31k cells are attractive, but
   at 240 s the only configuration that repeats is full observation.

## Recommendation

- Keep **full observation as the reliability default** until a smaller policy
  proves pass@3 at 240 s.
- Do not choose compact/ondemand from a single success.
- Measure the next policies with repetitions, not one cell:
  1. full 3 reps (already 3/3);
  2. ondemand_verify 3 reps;
  3. compact_verify 3 reps.
- The next real lever is not the 3×3 knob matrix; it is **viewport/main-first +
  offscreen index + conversation compaction**, tested with pass@3.

## Caveats

- One task, one model, 240 s; the repeat cells are still small.
- `ondemand_verify`'s matrix row shows a stale prior-turn error in
  `reported_error`; the final verifier verdict was valid. The repeat is the
  cleaner evidence.
- The plan variants hit a harness error/limit; they are not evidence that
  planning is useless, only that this implementation did not help B1 here.
