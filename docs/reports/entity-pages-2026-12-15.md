# Entity delivery and delegated controls (#93, #94)

Release stdio, separate managed Chromium sessions, `206eb39` vs bounded
pages. Navigate, refresh, request `state_entities` by query with default
cap, then repeat with the returned state pin and `offset=next_offset`.
Bytes are compact UTF-8 JSON text, excluding outer JSON-RPC escaping.
Concatenated entities compared equal in original order after removing
only the per-process state pin. These are operator reads, not token counts.

| Page / query | Matches | Before | First page | Largest | Pages | Total |
|---|---:|---:|---:|---:|---:|---:|
| Element Plus pagination / `2` | 87 | 90243 | 15923 | 16188 | 7 | 97188 |
| Element Plus pagination / `page` | 48 | 53516 | 16122 | 16163 | 4 | 57080 |
| Python library index / `the` | 44 | 88337 | 16357 | 16357 | 7 | 95341 |

First pages are smaller. Exhaustive reading costs more bytes and calls.
The cap avoids very large individual replies, not cumulative cost. A
client's tokenizer and cutoff remain outside the server.

On https://element-plus.org/en-US/component/pagination.html (2.14.9)
`state_find(name="page 2")` found no match despite named, focusable list
items with `aria-current`. The projected wrapper had one combined action.
Stock Browse 0.3.1 default snapshot search also missed `page 2`; ARIA
snapshot returned seven named listitem refs. Clicking the first example
by its ref reported success and the first active item read `2`. These
are repeated examples, not a unique global target. No site-specific
product rules. Independent second page: https://docs.python.org/3/library/index.html.
