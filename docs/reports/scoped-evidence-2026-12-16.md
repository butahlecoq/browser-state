# Sections, records and local action labels (#94)

**Test explicit qualifiers before limiting results. Keep preceding
headings as clues.** A more elaborate heading walk gave the same clues
on the public sample. Local action labels separated three HTML links
but did not establish the destination. No model sessions, public clicks
or production changes.

## Can we tell which entry the question refers to?

Reuse the [record rule and diagnostic build](evidence-boundaries-2026-12-16.md).
Compare the last preceding nonempty H1–H6 or caption in capture order
with a walk up the record's ancestors. At each level scan preceding
siblings backwards for a heading, caption or wrapper whose entire text
equals its direct heading's text. Stop at the first such clue. The
offline adapter resolves a record by tag, text and descendant action
IDs; if that does not identify one subtree it withholds context.

The eight new URLs, anchors, qualifiers and both heading rules were
fixed before fresh Chromium visits (`scope94-a`, script SHA-256
`1cd6692370b7adf18d2c63ac3de489e00dbf4792f8a65b7c6afb9ae57c5ad0a2`).
After capture we removed the first-four limit offline. Test a literal
case-folded qualifier in the heading or record, then cap at four.
Positions count anchor occurrences, not distinct records. These are
mechanical text probes: the qualifier need not exist on the site.

| Page | Anchor / qualifier | Hits | Qualifying positions before cap |
|---|---|---:|---|
| [OPM](https://www.opm.gov/policy-data-oversight/pay-leave/federal-holidays/) | Labor Day / 2025 | 0 | — |
| [Canada](https://www.canada.ca/en/revenue-agency/services/tax/public-holidays.html) | Canada Day / 2026 | 1 | 1 |
| [Ireland](https://www.workplacerelations.ie/en/what_you_should_know/public-holidays/) | Christmas Day / 2026 | 1 | — |
| [Node.js](https://nodejs.org/en/about/previous-releases) | v22 / Node.js Releases | 0 | — |
| [PostgreSQL](https://www.postgresql.org/support/versioning/) | November / Supported Versions | 20 | — |
| [FreeBSD](https://www.freebsd.org/releases/) | Release Notes / 14.3 | 91 | 6 |
| [Ruby](https://www.ruby-lang.org/en/downloads/releases/) | Ruby 3.3.0 / Releases | 5 | 1–5 |
| [RBA](https://www.rba.gov.au/monetary-policy/rba-board-minutes/) | February / 2025 | 1 | — |

FreeBSD recovered a release excluded by the initial cap. Ruby retained
the release and prereleases. Ireland listed a recurring holiday without
that year; PostgreSQL used “Releases”. The RBA match was in prose with
no selected record. On Node.js, rendered `v22` became `v 22` when the
export joined separate leaves. Searching the latter recovered the Jod
row, not the requested heading. Do not silently drop qualifiers or
strip all spaces.

On four previously inspected pages the positions were Fed March / 2025
2 of 8, Gutenberg Moby Dick / yesterday 1 of 3, GOV.UK Good Friday /
2027 1 of 9 and Python 3.14 / Active Python releases 1 of 18.
Across both sets 155 of 157 occurrences had a record and 154 had a
nonempty heading. Both methods returned identical heading strings,
including empty results. FreeBSD alone supplied 91 occurrences. This
measures agreement, not correctness or independent successes.

## Local clues and their limits

Within a record, expand each action to the largest subtree below the
record containing no other node with the same action name. Report the
text and flag intervening aside, article, list item, row, navigation,
dialog or section elements. For the Fed's March 2025 record, the three
HTML actions acquired separate Statement, Projection Materials and
Minutes clues. WordPress 7.1.5 separated zip from tar.gz but still had
two projected IDs per MD5 node. The same text cannot resolve those IDs.

In 20 fresh local Chromium trials, show two Alpha records in both
orders. The operator requires the structural clue “Cycle 0” and one
unflagged Open action, then dispatches once. Check the actual HTTP GET.
Both orders produced the same outcomes:

| Variation | Previous heading | Structural clue | Per order |
|---|---|---|---|
| Direct heading or heading alone in header | Cycle 0 | Cycle 0 | 2 intended |
| Heading plus Draft in wrapper | Cycle 0 | absent | 1 missed |
| Intervening aside containing only heading | Other | Other | 1 missed |
| Same aside with extra paragraph | Other | Cycle 0 | 1 intended |
| Heading inside closed archive section | Cycle 0 | absent | 1 stopped |
| Only link in nested aside | Cycle 0 | Cycle 0 | 1 stopped |
| Same recommendation in generic div | Cycle 0 | Cycle 0 | 1 wrong |
| Direct link with swapped destination | Cycle 0 | Cycle 0 | 1 wrong |
| Link in separate sibling div | Cycle 0 | Cycle 0 | 1 missed |

The direct and swapped variants had identical exported sections,
records, action IDs, names, flags and local text in each order. Their
GETs differed. The export omitted href; the browser can observe it.
This counterexample applies to this summary, not all browser evidence.
Do not use the test operator as a dispatch policy.

## Independent offline mini-benchmark

Replay the prior 20 captures, including unavailable pages. Compare
compact UTF-8 JSON arrays of normalized text and all `{id,name}` pairs
for up to four results. Use the existing entity text fact and actions
versus the original record rule, without the new section or local
clues. These are **not full MCP responses**.

| Subset | Entity bytes | Record bytes | Identical projections |
|---|---:|---:|---:|
| 14 with returned entities | 6,462 | 6,386 | 5 |
| 17 with returned records | 6,468 | 8,110 | 5 |

The subsets overlap. On three pages records appeared where entities
were empty. No equivalent-output compression claim follows.

Separately, compare two Python 3.14.8 implementations of record lookup.
Both prepare text and subtree ranges; one additionally indexes leaves
and actions for binary search. Original, linear and indexed outputs
agreed on all 157 offline probes including misses (unrelated to the
heading count). Eleven timed batches per operation, alternating order.
Medians across the 14 pages with entities:

| Operation | Time |
|---|---:|
| Shared preparation | 4.52 ms |
| Additional index construction | 26.4 µs |
| Linear lookup | 46.6 µs |
| Indexed lookup | 20.6 µs |

Median per-page lookup ratio 1.91×. Construction paid back on the
first query on 5/14 pages. These are neither Rust timings nor agent
latency. There is no case here for shipping an index ahead of evidence
that agents use repeated lookups on one pin.
