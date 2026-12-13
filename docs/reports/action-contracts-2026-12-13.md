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
