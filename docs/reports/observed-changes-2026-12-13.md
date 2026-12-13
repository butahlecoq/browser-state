# P1.2 — observed entity changes (#232)

Hypothesis: callers asking for a delta can inspect a bounded summary
even when the patch is unsafe. Keep ordinary replies free of the added
payload. The [P1.1 baseline](predicate-waits-2026-12-13.md) had seven
adjacent state reads and five browse reads.

## Controlled measurements

On the Chromium `/delta` fixture, renaming a button produced `updated`
and removing it produced `removed`. The serialized summary alone added
385 and 242 bytes respectively, excluding the enclosing key. Before this
change the summary was absent. A temporary debug probe ran 1,000
`black_box(ChangeSummary::compare(before, after))` calls per pinned pair
without serialization or browser access. Mean times were 35.457 and
11.710 µs respectively for three initial entities. A mock 19-to-3 case
with omissions took 18.317 µs. The probe was removed before freezing.
These small samples do not predict large-page cost.

The mock paired a replacement with an independent reparenting and a
live value change. With complete coverage the replacement produced
two records. With partial coverage neither membership assertion was
made; two owners were unresolved. The positive witnesses survived.
Stale, dirty, overflow and cross-document cases suppress the summary.
TLC rejected partial membership claims and a dropped omission count.

## Frozen QA-ZH (`44fced2`)

Clean manifest, unchanged QA-ZH v1, `opencode-go/deepseek-v4.1-flash`.
All six cells passed `qa_release.check_cell` with complete usage.

| Task | Arm | Wall ms | Recorded tokens | Calls | Steps | Eval | Adjacent reads | Errors |
|---|---|---:|---:|---:|---:|---:|---:|---:|
| ZH1 | state | 39913 | 20253 | 10 | 8 | 0 | 1 | 0 |
| ZH1 | browse | 57623 | 40542 | 14 | 15 | 5 | 2 | 0 |
| ZH2 | state | 35152 | 20184 | 9 | 8 | 1 | 1 | 0 |
| ZH2 | browse | 55500 | 35250 | 11 | 12 | 5 | 2 | 1 |
| ZH3 | state | 34528 | 27127 | 10 | 11 | 2 | 3 | 1 |
| ZH3 | browse | 63237 | 38797 | 13 | 14 | 3 | 3 | 1 |

Both passed 3/3. State vs browse: 109.593 vs 176.360 s, 67,564 vs
114,589 tokens, 27 vs 41 completed steps, five vs seven adjacent reads.
ZH3 rejected a select assertion on a click target. None of the 29
state calls requested `base_observation_id`. Neither the time difference
nor the reduction from seven baseline reads can be credited to summaries.
