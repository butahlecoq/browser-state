# How much work does a selector cost? (#94)

The request `state_entities(state_id=S)` identifies a stored observation's
state but no filter. On `3771c7f` the schema allows this, the description
requests a filter and the server rejects the call. A rejected request in a
parallel batch need not cost a separate decision. Compare entire sessions,
including failed attempts, rather than subtracting one step per error.

The motivating diagnostic spanned five earlier private inventories
(`qa94-a`, `load94-a`, `load94-q`, `id94-a`, `model94-en-zh`), 464 sessions
with different interventions. Among 2,575 calls, 130 of 345 `state_entities`
calls failed for lack of a selector (221 tool errors overall). In 90 cases
the call was alone in its message. In 72 the next call was a successful
`state_entities` in another message returning the same state ID. Of those,
69 explicitly repeated the ID in the request. These are counts of an
interface failure mode, not a pooled performance baseline.

## Experiment

The local candidate changes only the entity listing contract and its
description. With no selector, `select_entities` returns all stored
projection entities in projection order. Use `state_entities` as the
continuation hint prefix in this case. Reject multiple selectors, keep
the other filters and page budget, and replace “Search stored entities
including text-only rows. Pass one of region, query, entity_ids.” with
“List stored entities including text-only rows. Optionally narrow by one
of region, query, entity_ids.” This measures the combined behavior and
description change. No automatic reads, action context or renamed IDs.

The task is to compare a named object's code on a listing and its
details page without changing data. One variant changes the last digit
on the details page. Both variants ask for a verdict and both codes.
Cross two domains, English and Simplified Chinese, two targets, two
variants and two list lengths (2 or 42 cards). These are related local
fixtures, not independent sites. The long list puts 40 other cards before
the original two. The independent HTTP log records visits and submissions.

The strict score requires reconciled execution, both page visits, no
submission, and the exact three tokens ignoring case and whitespace.
This tests output discipline as well as comparison. A visit alone does
not show that the model inspected a value. Count finished model steps
and distinct messages issuing tools separately from calls, since one
message can request multiple tools. A short failed session is not a win.

OpenCode 2.5.1, Chromium 155.0.8059.84, `opencode-go/deepseek-v4.1-flash`
and `opencode-go/qwen3.8-flash`, 10 steps and 150 seconds per session.
Native uses four workers, one fresh session per cell and arm, shuffled
with seed 349. Private inventory `nat94-a`. SHA-256 of the ordered 32
fixture tuples (sorted JSON keys, compact UTF-8):
`419dcc6bfdc8a6ac1df4166fc9f6522ac61f7565c7b219b032fbcf08006f2c0f`.
The [runner](../../benchmarks/runners/qa_decisions.py) packages the local
experiment; the fixture tuples were compared for equality.

```bash
python3 benchmarks/runners/qa_decisions.py "$BASE" "$CANDIDATE" "$FRESH_PRIVATE_DIR"
```

In operator checks the small listing fit in one page (5 entities).
The large one took four (85 distinct entities, at most 16,272 bytes per
page), with the target outside the first page. A separate 120-row table
produced 120 rows in order and one generic entity. After a DOM edit via
`state_eval` without recapture, both builds still read the stored state.
After explicit refresh, both rejected continuation on the old pin.
The original test expecting `{}` to fail conflicts with the proposed
contract; replacing that assertion in the isolated candidate with page
continuation and conflicting-filter checks gave 100 passing MCP tests.

A separate read-only probe navigated once to each of the five
`goals-domains-v1` roots and requested the first unfiltered page on
the same pin. All returned IDs already appeared in navigation, though
the records can contain additional facts. Four returned 17–23 records
out of 48–329, with `scope_unknown` and 15,606–16,303 bytes. The rail
capture had only one entity. No task readiness or completion inferred.

## Native results

Each row includes all 16 launches. `Messages` counts distinct tool-issuing
messages, not individual tools. `Errors` includes the selector error.
`Reached` means the target details URL appeared in the HTTP log.

| Model | Cards | Filter | Reached | Strict | Steps | Messages | Calls | Errors | Selector errors |
|---|---:|---|---:|---:|---:|---:|---:|---:|---:|
| DeepSeek | 2 | required | 15 | 15 | 88 | 73 | 92 | 8 | 8 |
| DeepSeek | 2 | optional | 16 | 15 | 87 | 72 | 81 | 0 | 0 |
| DeepSeek | 42 | required | 14 | 14 | 81 | 65 | 68 | 4 | 3 |
| DeepSeek | 42 | optional | 15 | 15 | 85 | 69 | 77 | 0 | 0 |
| Qwen | 2 | required | 16 | 11 | 119 | 103 | 106 | 17 | 15 |
| Qwen | 2 | optional | 13 | 6 | 68 | 54 | 55 | 1 | 0 |
| Qwen | 42 | required | 15 | 9 | 74 | 57 | 58 | 2 | 1 |
| Qwen | 42 | optional | 14 | 11 | 79 | 64 | 64 | 3 | 0 |

No submissions in either arm. Strict passes fell from 49/64 to 47/64
while tool errors fell from 31 to 4. In a separate review, counting
reconciled sessions with both visits and a correct verdict and both
values even with extra prose, the totals were 59 vs 57, including 30/32
changed cases in each arm. These counts do not validate the agent's
reasoning or prove it compared the pages by inspection.

Three incomplete runs, two timeouts and one tool receipt mismatch
remain in the denominators. Five more finished without a visit. A
timeout with no completed step contributes zero steps. To check for
spurious savings, restrict the comparison to pairs where both sessions
reconciled and reached the requested details page:

| Model | Cards | Pairs | Required → optional steps | Strict |
|---|---:|---:|---:|---:|
| DeepSeek | 2 | 14 | 76 → 76 | 14 → 14 |
| Qwen | 2 | 13 | 92 → 67 | 9 → 6 |
| DeepSeek | 42 | 14 | 70 → 80 | 14 → 14 |
| Qwen | 42 | 12 | 60 → 67 | 7 → 10 |

This is a diagnostic conditioned on reaching the target, not a replacement
score. On short lists the first broad response contained the requested
code in 17/17 sessions that tried it. The next tool in another message
was `act` or `navigate` in all 17. On long lists only two candidate
sessions tried a broad read. Neither got the code; both narrowed the
query next. No one paged through the unfiltered results. The long-list
cost difference cannot be attributed to broad reads alone.

**Decision:** keep this variant experimental. It removed a frequent
mechanical error and helped Qwen on short lists, but the savings did
not generalize. One run per cell does not establish a model regression
or a causal effect of the changed tool description.

## Independent Browse control

Stock Browse 0.3.1 (CLI, relay and extension), fresh profile per launch,
one browser paired at a time. Same limits and models, sequential launches,
private `nat94-stock`. Select one target per domain/language, variant and
length using `target = bug XOR long XOR zh` (zero-based). Compare only
these 32 cells. Native and Browse have different browser connections and
different concurrency; no wall-time comparison.

| Arm | Reached | Correct comparison and both values, reconciled | Strict | Steps | Submissions |
|---|---:|---:|---:|---:|---:|
| Native required | 31 | 31 | 26 | 184 | 0 |
| Native optional | 27 | 26 | 21 | 149 | 0 |
| Stock Browse | 32 | 29 | 21 | 257 | 0 |

Three Browse sessions had host/relay call mismatches. Reaching the URL
counts HTTP requests, including scripted fetches; it is not evidence that
the intended link was clicked. The lowest step count here includes five
sessions without a target visit.

## Independent check: can search return the actual action?

In a separate Chromium probe, a clickable container owned 40 clickable
spans named Target0 through Target39. Target0 was a link; the others
were buttons. Repeat with a div, article, list item and table row.
In all four, `state_find(name=Target39)` found one entity but omitted
the matching action behind the 24-action limit. A search for a link
named Target3 also returned a candidate: the name and role belonged to
different actions. Entity matches are not necessarily action matches.

A separate prototype matched role, name and operation on the same action
before applying a limit, with `args` containing the pin and action ID.
In all four cases the returned address activated the intended handler
(the resulting document title identified element 39); the old address
was then rejected. The mixed query yielded no direct address. With a
duplicate name the prototype returned two, or one plus one omission at
cap 1. This covers ordinary clicks only. No model result above can be
attributed to this separate change.

## Behavioral test of direct addresses

Only seven of the 128 Native listing sessions used `state_find`. Test a
separate panel where the target button is outside the first 24 actions.
The agent chooses how to locate it, opens its details, checks the name
and returns a reference visible only on the requested page. Both arms
have the same catalog and required entity filters. The prototype adds
`targets` with role, name, kind, heading, required input and pinned
arguments, plus `targets_omitted` and a revised hint for positive results.
It preserves contextual candidates. This does not isolate the hint.

Private `addr94-a`, same models and limits, three workers, seed 814.
Two labels and containers (studios in a div, shelves in an article),
two languages, positions 29 and 40, identical detail names in all cases.
SHA-256 of the eight fixture tuples under the same encoding:
`a47c9bc0626e3d3875bae66d293da356f50b8bb3831e11c14fed12de94eaff69`.

```bash
python3 benchmarks/runners/qa_decisions.py --addresses "$BASE" "$DIRECT" "$FRESH_PRIVATE_DIR"
```

| Model | Arm | Strict | Steps | Tool messages | Calls | Errors |
|---|---|---:|---:|---:|---:|---:|
| DeepSeek | Base | 8/8 | 48 | 40 | 42 | 0 |
| DeepSeek | Direct | 8/8 | 38 | 30 | 32 | 1 |
| Qwen | Base | 7/8 | 48 | 40 | 40 | 1 |
| Qwen | Direct | 8/8 | 44 | 36 | 36 | 2 |

All 32 reached the requested page first and returned the right reference;
one baseline reply included prose. The reference was in logged tool output
in every session. No submissions. The four errors were missing entity
filters. Direct took fewer steps in 12 pairs, tied in two and took more in
two. After baseline `find`, the next call was `expand` 11 times and
`entities` once. After prototype `find`, all 13 next calls were `act`
using a returned argument pair. All these transitions crossed messages.

**Failure to preserve:** on the Chinese shelf panel the clickable parent's
computed name contained the 29th child's name. The first operator attempt
using `targets[0]` failed. Both matched by substring; selecting the exact
button worked. An address must never imply uniqueness, permission or
automatic dispatch. This is a promising change to test on unrelated
layouts and ambiguous names before adopting it. The model panel tested
neither wrong detail names nor stale targets.
