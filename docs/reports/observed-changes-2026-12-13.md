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
