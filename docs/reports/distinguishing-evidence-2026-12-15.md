# Pair separation is not answer fidelity (#94)

Hypothesis: a minimum-cost subset of fact columns preserving all observable
pair distinctions improves over greedy selection enough to justify the search.
First formalize the limit: [Distinguish.lean](../../specs/paired/Distinguish.lean)
proves that a covering sublist preserves exactly the separable pairs, missing
cells cannot witness a difference, and exhaustive include/exclude search from
a valid incumbent returns a valid result no more costly than any valid sublist.
These are model properties, not a proof of the Python implementation.

## Frozen diagnostic

Run `python3 benchmarks/runners/distinguish.py <inventory-directory> ...`
on the six historical `6fab842` directories with their private summary and
event files. Only multi-row State `find` and `entities` arrays are counted.
One i18n result unavailable, no prefix recovery. This is an offline comparison
of compact UTF-8 JSON bytes of delivered **arrays**, not full messages, fresh
site captures, token counts, timings, or model outcomes.

| Inventory | Arrays | Rows | Original | Lossless | Greedy | Exact | Unresolved pairs | Dropped varying columns unlike label |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| goals-domains-v1 | 6 | 94 | 93203 | 71266 | 67829 | 67829 | 30 | 3 |
| live-feedback-combined-v3 | 2 | 6 | 4326 | 4052 | 3968 | 3968 | 0 | 0 |
| qa-combined-v2 | 6 | 30 | 14740 | 12525 | 10968 | 10968 | 1 | 5 |
| qa-domains-v1 | 7 | 51 | 35887 | 31916 | 31165 | 31165 | 3 | 2 |
| qa-i18n-v1 | 13 | 94 | 78959 | 69080 | 66617 | 66617 | 22 | 2 |
| qa-zh-v1 | 3 | 32 | 21839 | 19359 | 17036 | 17036 | 2 | 1 |

Keep all non-fact row fields, including addresses, actions and omission
metadata. Lossless moves facts into positional columns, factoring equal
constants and distinguishing absent cells from typed unknowns. Decode
and compare with the original on every sample. All 37 round-tripped.

For lossy variants use role, label and known, unclipped text/boolean facts
as evidence, never opaque IDs. Retain all incomplete or non-scalar columns.
Each optional complete scalar column covers pairs not yet distinguished by
mandatory evidence. Cost is the added bytes over a null column marker.
Weighted greedy chooses lowest bytes per newly covered pair; exact enumerates
subsets of at most 18 useful columns (reject larger searches). Unresolved
means no witness in these fields, not identical controls. The solver is
restricted to delivered rows, not a basis for action validation.

## Decision

No sample favored exact search over greedy in bytes, despite a synthetic
counterexample in the tests. Both can discard useful varying facts, including
`value` and `visibility`. Knowing rows differ does not answer which value
they contain. Keep the experiment outside MCP. Compare lossless delivery
with explicit required facts on independent tasks before changing the wire
format. Historical calls cannot measure decisions the model would have made.
