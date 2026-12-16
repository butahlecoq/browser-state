# Query-first evidence and actions (#94)

**Keep record search as a research direction. Do not infer the target
of an action from containment.** The Academy listed Jeffrey Wright and
American Fiction together without any action in their record. The
March 2025 Fed record contained eight actions, three named HTML. A
local counterexample shows that even one matching link can be wrong.

This follows the [public listing study](branch-transfer-2026-12-16.md).
These are Chromium operator checks, not model sessions. They test what
can be recovered from one stored snapshot, not whether an agent chooses
the right query or finishes with fewer decisions.

## What we compared

One fresh visit per URL. An external build exported the first document's
preorder parents, tags and laid-out text, plus projected action IDs and
names joined by node identity. Apply the existing content exclusions
and skip zero-opacity ancestry. This does not establish visibility.
Use `state_entities(query)` on that same pin. Separately read a slice of
live `body.innerText` to check the reference strings. No public clicks.

The rule and anchors were frozen before capture. Collapse whitespace,
case-fold, join text leaves in capture order, take the first four literal
matches. For each match climb from the smallest containing node:

1. Stop without a result above 400 characters.
2. Take the first `tr`, `li`, `article` or `dd`, or a `div`, `section`,
   `a` or `p` with more text than the query and another nonempty sibling
   of the same tag.
3. Keep the whole subtree's text and the projected actions underneath
   it. Keep different hits separate. Do not choose the first hit.

No site-specific rules. Private `evidence94-a` capture script SHA-256
`b2fdb4df348e01a37fa951637bb86b674c4f29d0444409f9162323624460d3a2`,
diagnostic executable
`a10c6fe5bf42984e0c3ef763a2505746d2c281c7093a263f2e256a6bd0cfb3ba`.
The export is unbounded operator instrumentation, not a delivery format.

### A narrow text test

For each page choose one target string and one contrast string from
rendered text **after capture**, before scoring the projections. Count
a page if at least one result contains the target without that contrast.
Other hits can still be wrong. The contrast is one neighbor, not an
exhaustive check for contamination. The entity comparison uses each
returned label and its fact values together, requiring the query too;
it excludes separate rendered-text excerpts. The response limits differ.

| At least one such result | Previous listings | Additional pages |
|---|---:|---:|
| Current entity records | 7/10 | 5/7 |
| Text ±200 characters around query | 4/10 | 0/7 |
| Query plus next 80 characters | 9/10 | 4/7 |
| Query plus next 160 characters | 9/10 | 2/7 |
| Subtree rule | 10/10 | 6/7 |

Both ±200 and the subtree rule retrieved the target somewhere on
every scored page. The difference is separation. Forward-only windows
were an exploratory control; many questions name an item before its
value. Even giving a forward slice the selected subtree's exact length
scored 9/10 and 6/7. The latter tie hides different misses: starting at
Good Friday drops the preceding date, while a later Venus occurrence
can pick up Earth from the next card. This metric can reward a spurious
association.

The first ten use the earlier questions and anchors (`March` for the
Fed). Contrasts in the earlier report's table order: January 31, 2027;
8 min read; 7276; Narges Mohammadi; The Holdovers; April 08, 2026;
W3C/GS1 Workshop; Priya Pahwa; PEP 790; October 28, 2026. W3C's
neighbor had the same publication date, so we used its title.

Ten additional URLs were attempted. Seven yielded usable text; these
include a second NASA page and two practice sites, not seven new
independent production domains. The other three remain unscored:
RSC periodic table (verification page), German Wikipedia chancellors
and Chinese Wikipedia solar terms (rate limited). No replacements.

| Page | Query | Target | Contrast | Selected boundary with target |
|---|---|---|---|---|
| [IANA](https://www.iana.org/domains/root/servers) | c.root-servers.net | Cogent Communications | University of Maryland | tr |
| [MDN](https://developer.mozilla.org/en-US/docs/Web/HTTP/Reference/Status) | 418 | I'm a teapot | Misdirected Request | li, second hit |
| [Books](https://books.toscrape.com/) | Soumission | £50.10 | £47.82 | article |
| [Kernel](https://www.kernel.org/) | longterm: | 6.18.68 | 6.12.122 | tr |
| [GOV.UK](https://www.gov.uk/bank-holidays) | Good Friday | 26 March | 29 March | tr |
| [NASA](https://science.nasa.gov/solar-system/planets/) | Venus | Earth | Mars | div, both present |
| [Quotes](https://quotes.toscrape.com/) | imperfection is beauty | Marilyn Monroe | Jane Austen | div |

The planet list is a negative control: Mars belongs in the same prose
list as Earth. A clean string test is not a general definition of good
evidence. The kernel query likewise has multiple legitimate answers.

## What a record loses

Gutenberg returned three Moby Dick counts: 6874, 44086 and 49182.
The GOV.UK row `26 March Friday Good Friday` lacked the year and
jurisdiction. In a follow-up on the same saved trees, keeping preceding
H1–H6 headings by level and captions as a deeper level distinguished
yesterday/week/month, England and Wales 2027 versus other years, Fed
meeting years and active Python releases versus individual downloads.
This is a clue, not proof: headings can outlive their section. The
string score above does not require these qualifiers.

Among the first contrast-free target records on the two panels,
respectively, 1 and 2 had no actions, 2 and 1 had one, 7 and 3 had
multiple. Action availability is a poor criterion for deciding what
information to retain.

## Can an action follow the evidence?

Replayed all 16 EN/ZH `cards` cases from [#332](qa-branches-2026-12-16.md)
with a deterministic operator. Search by name, require the requested
area for homonyms, take a unique Details action within the matching
records, dispatch once with the original state ID. All 16 had the
listing code, exactly the intended detail GET and the expected detail
code in the action response, including the eight deliberate mismatches.
This checks retrieval and routing, not autonomous defect detection.

Two additional local Chromium cases exposed opposite failures:

- `<article>Alpha A11 <aside>Related: Beta B22 <a>Details</a></aside></article>`
  returned Alpha's code and just one Details link. Dispatch reached
  Beta (`/detail/1`). Correct node identity did not imply correct intent.
- `<article><div>Alpha A11</div><div><a>Details</a></div></article>`
  stopped at the first div and missed Alpha's real link. No dispatch.

Keep evidence readable independently of actions. A next experiment
should test whether presenting section, record and nested control
boundaries separately lets agents resolve ambiguity or abstain. No
production contract or default changed.
