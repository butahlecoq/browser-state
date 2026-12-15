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

## Addressing a child of a listener

Release operator probe on the same Element Plus URL: after navigate and
refresh, `state_find(state_id=S,child_label="2")` found seven addresses.
The first two had different parent action IDs but the **same entity**.
Using the second candidate's `action_id` and `child_label="page 2"` in
`state_act` changed the second active item from 1 to 2; the other ten
`li[aria-current=true]` texts were unchanged. A preceding label-only
pilot changed only the first example. DOM reads were independent of
the dispatch receipt. No JS click. On the existing ordinary path,
choosing the first of two `100/page` wrappers then the visible `200/page`
option yielded `[200/page, 100/page]` in the two combobox containers.
Stock exact snapshot searches for these sizes missed in both modes;
an ARIA search for `combobox` also missed. This does not exhaust Browse.

The independent Chromium `listener_child_addresses_pin_both_objects_and_reject_ambiguity`
fixture uses spans and color names. The same fixture served locally to
stock Browse gave no `Blue` search lines in default or ARIA mode. State
offered two parents, excluding an inert copy, a hidden duplicate pair
and a disabled item. The trusted event target supplied `Sky` to the
second listener. Replacement, reparenting, duplication and material drift
are negative cases. A different handler on the same parent can still
redirect an event; no recipient guarantee or private task verdict.
