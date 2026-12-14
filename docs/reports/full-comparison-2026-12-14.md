# Ordinary goals and QA on the same build

[#94](https://github.com/butahlecoq/browser-state/issues/94) ·
[Per-attempt measurements](full-comparison-2026-12-14.csv)

**58 of 59 requested pairs ran, with 116 valid verdicts.** Both arms
passed all five regional goals without step lists, all six information
lookups and all five short interactions. State was faster on four of the
five regional goals but used more recorded tokens there. Browse took less
total time on the lookups and on short interactions.

## Results by inventory

Every cell below is **state / Browse**, including failures in cost totals.
Steps are observed agent steps, calls are MCP calls, not provider requests.
Tokens are input + output + reasoning, excluding cache reads. Tool errors
are recorded tool statuses, not necessarily task failures.

| Block | Passed | Steps | Calls | Eval | Errors | Tokens | Wall seconds |
|---|---:|---:|---:|---:|---:|---:|---:|
| Regional goals, 5 | 5 / 5 | 93 / 112 | 92 / 107 | 8 / 33 | 1 / 6 | 289341 / 217360 | 485.085 / 586.716 |
| Reference LF, 6 | 6 / 6 | 37 / 33 | 35 / 27 | 6 / 8 | 1 / 0 | 123717 / 172703 | 164.036 / 147.826 |
| Short actions HF, 5 | 5 / 5 | 29 / 32 | 24 / 27 | 5 / 5 | 0 / 0 | 80630 / 139364 | 146.696 / 130.831 |
| Regional QA, 5 | 5 / 4 | 85 / 91 | 94 / 86 | 12 / 30 | 2 / 2 | 252821 / 194402 | 468.929 / 457.561 |
| QA-ZH, 3 | 3 / 3 | 28 / 40 | 27 / 37 | 1 / 15 | 0 / 0 | 75261 / 109809 | 145.226 / 197.825 |
| QA v2, 23 of 24 | 20 / 20 | 200 / 246 | 186 / 224 | 18 / 45 | 6 / 2 | 545729 / 673749 | 747.102 / 965.653 |
| Locale QA, 11 | 11 / 11 | 184 / 233 | 189 / 224 | 48 / 87 | 5 / 8 | 533079 / 443149 | 1117.666 / 1163.689 |

## What changed when the checklist was removed?

Same regional sites and final evidence, different prompts. The goals
specify the desired end state without a procedure, not open-ended
recommendations. RAIL asks for the return route directly, for example,
whereas QA requests a station swap. Only the end state is graded.

| Service | Goal calls | QA calls | Goal seconds | QA seconds |
|---|---:|---:|---:|---:|
| Jorudan | 23 / 35 | 25 / 22 | 114.798 / 188.218 | 107.336 / 122.111 |
| Mobills | 18 / 17 | 23 / 16 | 113.301 / 74.809 | 75.214 / 83.440 |
| 10000recipe | 23 / 23 | 20 / 20 | 112.195 / 145.461 | 146.816 / 110.866 |
| Librería Desnivel | 10 / 14 | 9 / 10 | 46.985 / 58.827 | 42.170 / 29.818 |
| Aparat | 18 / 18 | 17 / 18 | 97.806 / 119.401 | 97.393 / 111.326 |

State spent 34 of 92 goal calls on `find` (15), `entities` (8),
`expand` (7) and `read` (4), versus 28 of 94 in regional QA. There
were 12 screenshots and 23 single/batch action calls on the goals.
RAIL alone used seven `find` calls. Even a successful run still needs
many lookups. The counts do not prove any particular lookup redundant.
On the short tasks HF3 and HF4 took only two state calls each, but
demo login HF5 took 13. LF5 (Rust Vec methods) used 15 calls versus
five for Browse and explains more than the net LF call difference.

## Verdict audit

- **QA19**: both admission sweeps saw `probe=1` then `probe=0` on W3C.
  Neither agent ran. This is not a complete release matrix or a repair
  of prior #240 cells. Both QA20 and QA21 were admitted in this block.
- **QA14 and QA23**, both arms: the retained numeric value was correct,
  but the agent returned string `"1"` instead of number `1`.
- **QA13**, Browse: correct retained fields, `1 item left` instead of `1`.
- **QA21**, state: no structured answer and no matching retained question.
  The trace ended after two actions and a region expansion; the announced
  final collapse did not appear as a tool call.
- **RECIPES QA**, Browse: the cited URL and all filter values matched,
  but the retained document was still `interactive`, not `complete`.
  The frozen readiness requirement stands. Both goal attempts passed.

The CSV separates matching retained fields at the required origin/page
from readiness and verdict. Blank readiness means no matching page was
found. Blank metrics on QA19 mean no attempt, not zero-cost completion.

## Scope and reproducibility

Clean `6fab842` (product `313c0a9`), full capture, harness SHA-256
`4a77f998961213d34770e09ef4a78a018e5e70ad6872f80d3d955d628a489bfe`.
OpenCode 2.5.1, `opencode-go/deepseek-v4.1-flash`, Chrome 155.0.8059.84,
external Browse 0.3.1 with the local origin-allowlist relay patch.
OpenCode-identity Browse preflight listed 26 tools; neutral per-cell
checks do not establish the catalog delivered to the agent. Actual
calls used 14 distinct Browse and 15 state tool names.

Run [the six inventories](../../benchmarks/README.md#independent-comparison)
in listed order. Dedicated profile with resets, alternating first arm
within inventory, one attempt per admitted arm, 420 s / 60 turns / 1M
recorded tokens per cell. All started cells had recorded usage. No
success-seeking retries. Live conditions, fixed block order and single
attempts preclude causal claims about speed, prompts or #265. Sites and
tasks overlap across blocks; do not pool into a single success rate.
