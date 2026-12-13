# P2.2 — testing operation independence (#234)

**Decision:** retain the sequential default. Combine caller-requested
stored reads on the same state. Keep explicit ordered `state_act_batch`;
do not infer independence from distinct controls. No runtime change.

## Hypothesis and baseline

Fewer calls and captures might justify coalescing edits to distinct
owners. In frozen QA v2 `e5838a7`, 13 multi-entity reads and seven
ordered batch calls completed at the tool level (five pairs, one triple,
one group of four). The seven batch verdicts were three complete,
three partial and one failed. The six tasks using them took 61 completed
agent steps in total. These are observational counts without a paired
sequential model arm. [P2.1](relative-delivery-2026-12-13.md) had neither
on QA-ZH. Tool completion alone does not establish individual effects.

## Chromium counterexample

`disjoint_action_ids_do_not_establish_independence` compares the same
projected action list on two pages. Only the second page has an active
dependency: input on B clears A. Both fields start empty. A separate DOM
read checks final values, excluded from action-call counts and time.
Bytes are compact JSON replies, including the fixture URL.

| Linked | Order | Calls | Captures | Bytes | Wall ms | Final A, B |
|---|---|---:|---:|---:|---:|---|
| no | A then B | 2 | 2 | 3415 | 151 | a, b |
| no | batch A,B | 1 | 1 | 2170 | 113 | a, b |
| no | B then A | 2 | 2 | 3415 | 88 | a, b |
| yes | A then B | 2 | 2 | 3419 | 84 | empty, b |
| yes | batch A,B | 1 | 1 | 2150 | 154 | empty, b |
| yes | B then A | 2 | 2 | 3421 | 85 | a, b |

Both individual effects were satisfied at their own capture even when
the second edit undid the first. The ordered batch correctly reported
partial on the linked page. One fewer call did not reliably save wall
time. This controlled probe uses no model; provider requests or avoided
agent decisions cannot be inferred from its MCP counts.

Lean proves commutativity exactly when the link is off in this model.
A guard seeing only initial values and the two targets must abstain if
it is to be sound in both worlds. This does not preclude stronger
contracts from a trusted source. The existing MCP suite separately
checks stale fields, duplicate targets, lookalikes, partial failure,
unknown dispatch stopping the batch, and journal identity across single
and batch retries. No rejection or retry rule was relaxed.

## Frozen QA-ZH (`d6bd154`)

Clean manifest, unchanged QA-ZH v1, `opencode-go/deepseek-v4.1-flash`.
All six cells passed `qa_release.check_cell` with complete usage.

| Task | Arm | Wall ms | Recorded tokens | Calls | Steps | Eval | Adjacent reads | Errors |
|---|---|---:|---:|---:|---:|---:|---:|---:|
| ZH1 | state | 48685 | 19064 | 10 | 9 | 1 | 2 | 0 |
| ZH1 | browse | 58126 | 36518 | 13 | 14 | 3 | 2 | 0 |
| ZH2 | state | 34027 | 25202 | 8 | 9 | 1 | 1 | 0 |
| ZH2 | browse | 47241 | 36985 | 9 | 10 | 3 | 2 | 0 |
| ZH3 | state | 41439 | 30024 | 12 | 13 | 2 | 3 | 1 |
| ZH3 | browse | 59440 | 41105 | 16 | 17 | 6 | 1 | 2 |

Both passed 3/3. State vs browse: 124.151 vs 164.807 s, 74,290 vs
114,608 recorded tokens, 30 vs 38 calls, 31 vs 41 completed steps.
One ZH3 multi-entity `state_read` and no action batches. These runs
do not establish a model-level benefit from combining edits.
