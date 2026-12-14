# How much QA can the engine verify? (#277)

**Let the caller specify the claim. Automate binding, sampling, comparison
and evidence delivery.** A verified field edit can coexist with a false
assertion, an empty dependent control or a failed task. This investigation
adds measurement tools, not a new product contract. See the [source
review](temporal-qa-contracts.md) and [Lean model](../../specs/paired/TemporalQA.lean).

## What was already automated

Run `python3 benchmarks/runners/temporal_qa.py DIR/qa-*` against private
`6fab842` summaries and raw host streams from the [paired comparison](full-comparison-2026-12-14.csv).
The audit uses only State sessions, without sending goals, traces or expected
answers to a model. QA19 was unavailable. Do not pool the suites or treat
translated versions as independent sites.

| Inventory | Sessions | Acknowledged / requested items | Value matched / value checks | Inconclusive effects | No postcondition | Inspection next / boundaries | Eval next |
|---|---:|---:|---:|---:|---:|---:|---:|
| QA v2 | 23 | 82/85 | 29/34 | 53 | 31 | 25/73 | 8 |
| Regional QA | 5 | 24/26 | 13/13 | 11 | 4 | 15/21 | 2 |
| Chinese QA | 3 | 8/8 | 6/6 | 2 | 2 | 6/7 | 0 |
| Locale QA | 11 | 53/56 | 33/33 | 20 | 20 | 3/53 | 21 |

Items are `act`, `act_batch` members and `interact`, not eval scripts or
business steps. A missing receipt is not a negative result. Value checks
are acknowledged items with `evidence.predicate=value_equals`; the five
unresolved QA v2 checks lacked value (4) or target (1). `no_postcondition`
is a subset of inconclusive, including six observed checkbox transitions
in v2. These are counts of recorded checks, **not percent of QA automated**.
QA14 and QA23 had local successes and still failed exact answer grading.

A boundary is a message with an acknowledged item followed by another
non-overlapping State tool message. Count inspection only when the following
message contains solely stored lookups, observe, snapshot, screenshot or
wait; count eval separately, including mixed messages. No inference that
the follow-up was redundant, read-only JS, or verification.

### Explicit assertions

| Inventory | Requested | True | False | Unknown | Missing result | Explicit predicate waits |
|---|---:|---:|---:|---:|---:|---:|
| QA v2 | 16 | 5 | 0 | 9 | 2 | 0 |
| Regional QA | 0 | 0 | 0 | 0 | 0 | 0 |
| Chinese QA | 2 | 2 | 0 | 0 | 0 | 0 |
| Locale QA | 10 | 6 | 1 | 1 | 2 | 0 |

In QA4 an edit of action 3 (owner entity 4) satisfied its local check;
the agent separately tested entity 3, a generic container, and got Unknown.
In PY-PT-BR action 9 (owner 22) satisfied its local check while `equals`
on entity 3 returned False. Both tasks passed. The trace shows different
addresses, not why the agent chose them. Neither copying an action number
into an entity field nor automatically substituting the owner is safe.

In the newer `1495f48` regional QA subset, MAPS used `state_wait` for
`exists(text="Pirineos")`. That sample included the intended option.
Would this check also pass too early?

## Operator experiment on a live dependent list

Use the ordinary goal's requested labels on the public Spanish catalogue,
one zone edit, no submit. Fresh managed Chromium per invocation, `1d10c99`
checkout, harness SHA-256 `36d7867c5ed1e5f59840c35d7050e2862c161398e6427468a20fd95ba8922239`.
No model, emulated latency or task verdict. This is one site's counterexample.

```sh
python3 benchmarks/runners/temporal_probe.py https://www.libreriadesnivel.com/mapas/ \
  Zona: España Subzona: Pirineos --condition changed
```

In isolated JS, track all original select objects by reference. At mutation
callbacks and two animation frames after the first observed change, compare
attachment, `:disabled` and ordered option labels, values and disabled
markers. Only one of seven original controls changed in each measured run.
This diagnostic observes callback times, not every intermediate mutation.
Separately, inspect the pinned `options` fact via `state_read` at action
return and after four fresh observations. Name resolution requires one
matching compact field; equal names alone would not prove node continuity.
The host and page clocks are separate. A returned capture can describe
an earlier instant than its receipt.

In the initial six instrumented runs, the changed list stayed attached,
enabled and empty across **both animation frames in 6/6**, then acquired
27 options 100–144 ms after observed clearing. Two equal frames are not
a readiness certificate. No fixed delay follows from that range.

Next, alternate `--condition changed` and `--condition exists` in order
C/E, E/C, C/E with an explicit 1500 ms predicate budget. Both use the same
single `state_act`; check page text at baseline in this block.

| Condition | Local zone match | Predicate at first capture | Watched list at return | First refresh |
|---|---:|---|---|---|
| `changed(entity, options)` | 3/3 | 3 inconclusive, baseline unavailable | 0 options, 3/3 | 27 including wanted label, 3/3 |
| `exists(text)` | 3/3 | 3 satisfied | 0 options, 3/3 | 27 including wanted label, 3/3 |

Page text already matched before dispatch 6/6. `exists` correctly answered
the wrong question for readiness. `changed` supports scalar fields, not
option lists. Even a list comparison could fire on **clearing**, not
population. The first refresh arrived 617–676 ms after request start;
the next three reads per run still found the label, though the compact
choice preview no longer contained it. Preview omission is not disappearance.

## Decision for the next experiment

Test a caller-specified **option witness on one pinned action**, not a
generic `ready` flag. Reuse bounded `expect` waits; do not generate a plan.
Resolve the original select, require its own fresh domain and distinguish
exact value from label. Report present, disabled, ambiguous, missing
evidence or timeout. A unique usable choice requires complete relevant
coverage and no conflicting matches. No negative conclusion from capped
options. Separate “present now” from “new since baseline”; neither implies
causation, future stability or the correct business outcome.

On a gap, replacement, epoch change or unknown dispatch, stop short of
success. Do not redispatch. One timely sample must establish every required
fact. Keep the final business verdict independent, including verification
of generated output. Measure false successes first, then missed witnesses,
extra captures, latency, decisions and end-to-end completion on separate
inventories. The Lean model proves rejection of mismatched identities,
gaps and late samples, and constructs divergent futures after any finite
quiet prefix; it assumes sound capture and does not prove browser behavior.
