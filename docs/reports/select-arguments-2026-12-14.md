# Exact select arguments (#275)

Question: when a native select is already addressable, does supplying
its own label/value pairs save model decisions? **Exposure improved;
a general reduction in decisions did not follow.**

## Design and reproduction

The [historical audit](decision-exposure-2026-12-14.md) found the exact
requested value in a typed choice on the right action in only 1/5 ordinary
regional, 1/5 regional QA and 1/4 Chinese QA explicit select requests.
For MAPS, labels differed from submitted codes. Reads of the owner
sometimes carried the needed values. RAIL's two selects shared a container;
finding it did not supply either argument. Other channels, including
screenshots, page text, prior states and model knowledge, are not counted.

Run `python3 benchmarks/runners/live_feedback.py run --independent-pairs
--suite benchmarks/tasks/SUITE.json --tasks IDS --out NEW_DIR` separately
for `goals-domains-v1` (GOAL-RAIL GOAL-MAPS), `qa-domains-v1` (RAIL MAPS)
and `qa-zh-v1` (ZH2 ZH3). Recount with `decision_exposure.py NEW_DIR`.
`opencode-go/deepseek-v4.1-flash`, full capture, one alternating pair per
task per build. All sources admitted. Both arms passed both tasks in each
fresh block with exact answers and retained evidence. No recovery.
Keep inventories separate: ordinary and regional QA revisit the same
two sites; the Chinese tasks share one service.

- B: historical `6fab842` subset, same IDs, [raw totals by cell](full-comparison-2026-12-14.csv).
- A: clean `9463512`, SHA-256 `d023480842109313b5c8121363a5bcb2a18f1a2b88ec8af3df50a3bf16c9271c`.
  Full and compact pages and targeted finds share the same per-response
  limits of 32 options and 1024 text bytes. Whole lists only.
- P: clean `1495f48`, SHA-256 `36d7867c5ed1e5f59840c35d7050e2862c161398e6427468a20fd95ba8922239`.
  After A, prioritize changed lists on comparable same-node observations
  under the same budget; repeat all three blocks, not just MAPS.

The fresh two-task subsets alternate from State first; historical order
was determined by the larger suites. Other product changes since B,
concurrent local verification, variable live sites and trajectories
preclude causal timing or adoption claims.

## State results

Exact = requested string in an earlier completed message's typed choices
at the same state and action, divided by explicit select requests, including
rejected ones. All counted hits were already on page responses. Lookups
are calls / lookup-only steps. Tokens exclude cache reads.

| Inventory | Build | Exact | Steps | Calls | Lookups | Eval | Errors | Tokens | Wall s |
|---|---|---:|---:|---:|---:|---:|---:|---:|---:|
| Ordinary | B | 1/5 | 34 | 33 | 14/13 | 0 | 1 | 119788 | 161.783 |
| Ordinary | A | 1/6 | 38 | 38 | 12/10 | 6 | 2 | 121844 | 152.283 |
| Ordinary | P | 2/6 | 37 | 36 | 9/8 | 13 | 1 | 119218 | 193.156 |
| Regional QA | B | 1/5 | 31 | 34 | 9/7 | 6 | 0 | 90612 | 149.506 |
| Regional QA | A | 1/5 | 37 | 50 | 8/4 | 7 | 0 | 164139 | 152.515 |
| Regional QA | P | 2/5 | 47 | 53 | 14/11 | 3 | 0 | 144825 | 284.956 |
| Chinese QA | B | 1/4 | 17 | 15 | 5/5 | 1 | 0 | 52801 | 82.918 |
| Chinese QA | A | 4/4 | 30 | 33 | 11/8 | 3 | 0 | 70372 | 140.044 |
| Chinese QA | P | 4/4 | 15 | 16 | 6/4 | 1 | 0 | 51073 | 75.449 |

## Independent Browse

| Inventory | Build paired with | Steps | Calls | Eval | Errors | Tokens | Wall s |
|---|---|---:|---:|---:|---:|---:|---:|
| Ordinary | B | 51 | 49 | 16 | 2 | 93060 | 247.045 |
| Ordinary | A | 29 | 29 | 12 | 0 | 123693 | 289.984 |
| Ordinary | P | 29 | 28 | 10 | 0 | 90053 | 170.837 |
| Regional QA | B | 34 | 32 | 9 | 1 | 77652 | 151.929 |
| Regional QA | A | 48 | 46 | 17 | 2 | 143404 | 415.004 |
| Regional QA | P | 47 | 46 | 17 | 3 | 87989 | 232.794 |
| Chinese QA | B | 27 | 25 | 11 | 0 | 74353 | 129.831 |
| Chinese QA | A | 26 | 24 | 5 | 3 | 80413 | 103.795 |
| Chinese QA | P | 30 | 29 | 10 | 3 | 78748 | 112.843 |

## What changed in the trajectories

- MAPS: two unchanged lists (4 + 16) left too little room for 27
  refreshed choices (388 label/value bytes) in A. P delivered all 27
  in ordinary `observe` and QA `wait`. Both were followed immediately
  by the corresponding select. The unchanged 17-choice type still did
  not fit. In both ordinary blocks the agent first tried to select a
  subzone while the stored option list was empty. Validation refused;
  only after refresh was the argument available. Ranking cannot supply
  evidence before capture. A missing list does not prove loading.
- RAIL: detached and unsupported frames kept DOM coverage partial.
  Neither variant offered choices. In P the ordinary agent made 11 evals,
  while the QA agent used 36 steps including repeated screenshots and plan
  updates. The aggregate cost cannot be attributed to delivered choices.
- Chinese QA: both A and P supplied 4/4 exact values, but ZH3 alone
  varied from 20 steps to 8. Its longer path included repeated reads,
  scrolling and screenshots after the control edits. A selected value
  is not evidence that dependent output is correct.

The Lean model proves budget bounds and intact ordered action domains
conditional on projection binding. Chromium checks shared budgets,
duplicate values, live selection versus markup, targeted recovery and
replacement exclusion. The partial-DOM test rejects unsupported evidence.
Neither proof nor test establishes what the agent attended to.
