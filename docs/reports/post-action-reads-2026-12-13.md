# What was read immediately after an action?

Audit of the state arm of [QA v2](agent-experience-2026-12-13.md), including
failures. The [numeric supplement](qa-steps-2026-12-13.json) counts steps
with exactly one read after a step containing an action. Below `task:step`
uses the one-based read step in each private event log. Classification is
by requested information, not an inference about the model's motivation.

| Request | Steps | Count |
|---|---|---:|
| Find actions | 1:5, 18:11, 18:13 | 3 |
| Expand text/region or enumerate entities | 1:7, 12:5, 13:6, 22:6, 24:4 | 5 |
| Observe page again | 4:6, 18:7, 18:15 | 3 |
| Stored field, list or row details | 1:3, 13:8, 13:10, 14:7, 16:5, 22:8, 23:4, 23:7, 23:9 | 9 |
| Stored group/disclosure details | 20:3, 20:5, 20:7, 21:5 | 4 |
| Eval focus, tabs, checkboxes or disclosures | 17:4, 17:8, 17:11, 19:9, 19:12, 21:12, 21:15 | 7 |
| Eval selected option or multi-field state | 3:6, 3:8, 15:4, 15:6, 23:12 | 5 |
| Eval property, order, masked length or result text | 5:6, 11:5, 12:3, 12:13, 24:10 | 5 |

All 41 followed partial observations. In 17 the preceding response already
contained at least one target transition. In particular all three QA20
clicks reported a checked transition, then the agent requested multiple
entities. A page-wide patch would require stronger coverage. A local
witness can report known peer changes even with incomplete coverage.

## First intervention

`control_changes` compares observed accessibility flags across the pinned
pair and links to the resulting actions. It uses no browser or model call.
It cannot establish group completeness, focus, selected option text,
freshness after capture, hidden values or the final answer. The 4 + 7
group/disclosure/focus steps are an investigation bucket, not 11 guaranteed
eliminations. Missing flags, replacement and mixed queries matter.

Chromium measured 272 compact JSON bytes for the two-transition object
(excluding the enclosing key) and 601 for six plus two omitted. The radio
fixture deselected the peer and selected the target. Recreating a button
did not transfer its pressed state. Eight batch clicks shared one summary;
none gained per-item verification. A mock AX witness survives partial
coverage but not a missing prior flag or a queue gap.

On the public W3C radio example, the default 24-action view could omit
both relevant actions. With `cap=1` on the second click the final build
still reported Regular crust (#27) true → false and Deep dish (#28)
false → true with names. A separate DOM probe returned false, true, false
for the first three radios. Effect stayed inconclusive. This private
Chromium probe had complete scope, unlike the historical shared run.

`ControlChanges.tla` abstracts two peers and one slot. TLC checks known
identity, freshness, omission accounting and no inferred credit. Mutants
drop each safety guard or claim verification. This checks the model;
Chromium and MCP tests check implementation cases.

Lean `evidence_break_even` compares **all** added bytes and comparison
overhead with the cost of steps actually avoided, assuming constant unit
prices and unchanged remaining work. `peers_alone` shows that even removing
all 11 steps in isolation leaves 224 versus 264, short of a 20% cut.
Re-run paired agents to measure changed behavior and strict completion;
the historical logs cannot establish savings for this intervention.
