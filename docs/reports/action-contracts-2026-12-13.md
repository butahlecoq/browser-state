# P0.1 — checked action kinds (#229)

Hypothesis: some rejected calls express exactly the default action with
redundant syntax. Check that syntax against the observed capability rather
than letting it override the target. Preserve all prior retry and validation
guards. Success requires no false dispatch, no duplicate send, and no lost
completion. Compare tool errors and subsequent work descriptively.

## Trace audit

Across the five preceding QA-ZH runs (`a34526f`, `d76bb49`, `59f81ea`,
`3c3c72c`, `c102f1a`), four state calls were schema-rejected for `fill`
or `select`. In a separate audit of QA v2 `e5838a7`, two such calls were
rejected. All six next action calls completed after omitting `operation`
with identical state ID, action ID and value. These are candidates, not
six proven saved model steps. Missing arguments and wrong targets are
different failure modes.

## Controlled verification

On Chromium 155 an asserted select on a checkbox in slot two left the
page at `starting`; the corrected batch verified both values, and an
asserted click changed the title to `checked:true`. The adapter probe
counted zero dispatches on mismatched assertion and input combinations.
The existing 4,608 retry schedules passed, plus 96 directed checks
(16 first calls × two spelling directions × three uniform reply types,
failed final capture, batch retry). Bypassing the journal in an isolated
checkout produced two sends instead of one on a lost fill in both checks.
Restoring the lookup returned both to green.

## Frozen QA-ZH repeat

Clean `f8d2bcd`, same suite hash, model and relay setup as the
[prior run](selection-evidence-2026-12-13.md). All six cells passed
`qa_release.check_cell` with complete usage and retained page evidence.

| Task | Arm | Wall ms | Recorded tokens | Calls | Steps | Eval | Adjacent reads | Tool errors |
|---|---|---:|---:|---:|---:|---:|---:|---:|
| ZH1 | state | 42753 | 24126 | 10 | 9 | 1 | 2 | 0 |
| ZH1 | browse | 38246 | 32909 | 9 | 10 | 2 | 2 | 0 |
| ZH2 | state | 36171 | 21431 | 12 | 11 | 2 | 2 | 0 |
| ZH2 | browse | 60062 | 38869 | 14 | 15 | 6 | 2 | 0 |
| ZH3 | state | 58239 | 35638 | 15 | 12 | 3 | 2 | 0 |
| ZH3 | browse | 68482 | 38442 | 17 | 18 | 5 | 4 | 2 |

All seven state actions used checked assertions (two fills, four selects
and one click). Zero tool errors vs two in the prior state run. Total
state vs browse: 137.163 vs 166.790 s, 81,195 vs 110,220 recorded tokens,
32 vs 43 completed steps. Against prior state, tokens increased from
68,713 and evals from three to six. Keep the checked contract for actual
accepted inputs and safety, not a claim of causal speed or token savings.
