# What was the agent deciding? (#94)

**A decision requires a distinction.** Before asking a model to choose
among actions, ask whether the delivered observation changes when the
correct choice changes. A different ID for each button does not suffice.

## One counterexample

On the local workshop directory, the user requests the clay studio. The
first card view exposes two `Reserve` buttons. The first table view links
each action to a row containing its studio, code and button. Is the first
card action correct, or did the agent merely learn that it usually is?

On `90e549c`, hold URL, goal and markup structure fixed, exchange the two
whole items and start fresh sessions. Compare **entire parsed navigate
results**, without deleting IDs or metadata. In a separate isolated-world
check read button values, then exercise the first action with its own
fresh pin. Confirm exactly one POST to the local recorder and wait for its
response. Repeat for both domains, English and Chinese, cards and tables.

| Structure | Pairs | Equal first views | First action sent a different choice |
|---|---:|---:|---:|
| Cards | 4 | 4 | 4 |
| Table | 4 | 0 | 4 |

This operator control (16 browser sessions, no models) varies order **within**
each structure. The card pair rules out any always-correct choice from
that first view and fixed goal alone. Another observation or abstention
is necessary. The table pair exposes the association; this does not prove
arbitrary handlers honor a label. No cross-session reference reuse.

## Where the calls went

Reconcile the [304-session panel](model-robustness-2026-12-16.md) offline.
Exclude the 48 `target` sessions from structure comparisons because they
have no table counterpart. The other 256 cross both languages, models,
domains, phrasings and repeats. The original model runs varied order and
structure together, unlike the operator control.

| Ordinary write, 32 sessions per column | Cards | Tables |
|---|---:|---:|
| Both names and codes linked to their actions in first navigation | 0 | 32 |
| Next tool was an act or batch | 0 | 30 |
| Screenshot or eval before first attempt | 25 | 0 |
| Calls between navigation and first acknowledged single act | 93 | 4 |
| Calls following that act | 74 | 137 |
| All model steps, including failures | 232 | 222 |
| Verified | 31 | 31 |

The card remainder was a host mismatch; the table remainder was a duplicate.
**89 fewer calls before, 63 more after.** The ten-step budget may let
agents spend saved steps on verification. Counts alone cannot identify
necessity, causation or actual savings. An acknowledgement is not proof
of a write. No shortcut to suppress later checks follows.

* **Recovery:** on cards, 0/32 next calls were act/batch; on tables,
  29/30 after successful navigation. Verified recoveries were 13/32 vs
  26/32, with two table unknowns. Here the remaining budget could be
  spent on a newly required decision after explicit rejection.
* **Read:** all 32 initial table replies contained both codes and names.
  Only eight had no subsequent call. Five submitted despite read-only
  intent (cards: three). Available evidence is not a stop condition.
* **Ambiguous:** neither structure supplies user preference. Both gave
  17/32 strict passes and 15 unknowns; no writes. No amount of layout
  reconstruction can tell the model which item the user prefers.

## Design consequence

Separate choosing an item from reconstructing which action belongs to it.
Try preserving a small, evidenced item/action association in the original
view, with explicit ambiguity when the association is unavailable. Test
that moving an item moves its context, and that unrelated neighbors cannot
lend their identity. Measure through the last call, including reads,
duplicate writes and later checks. This is a hypothesis, not a new
selector, permission to act or change to the production protocol.

```bash
python3 benchmarks/runners/decision_audit.py --root "$OUT"
python3 benchmarks/runners/decision_audit.py --binary target/release/state-harness
```

`$OUT` is the original private EN/ZH panel directory. Calls use host event
order, not model reasoning or timestamps of HTTP submissions. `mapped`
requires exact entity/action membership with both item and code in its
label. Compact views missing those fields are not counted as mapped.
