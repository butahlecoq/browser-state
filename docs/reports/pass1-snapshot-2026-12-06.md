# Expanded pass@1 snapshot — 2026-12-06

Status: complete and independently reviewed on 2026-12-07.
Tracked in #94. This is not the earlier consent-seeded/12-action series.

## Result

**Four verified live successes for each stack**, but not on identical tasks:
state passes T1, T2, AB3, AB4; browse passes T1, AB3, AB4, Hermitage.
This is a tied operational snapshot, **not demonstrated browse parity**.

| Scope | Browser-state | OpenCode browse |
|---|---:|---:|
| All 14 requested tasks, operational live completion | **4/14 (28.6%)** | **4/14 (28.6%)** |
| Excluding the jointly unreachable S1–S3 origin | **4/11 (36.4%)** | **4/11 (36.4%)** |
| Travel B1–B3, T1–T3 | 2/6 | 1/6 |
| AssistantBench adaptations | 2/4 | 2/4 |
| Hermitage unpaid-order boundary | 0/1 | 1/1 |
| Menu S1–S3 | No live completion; origin unavailable | No live completion; S1 archive-only |

The full-set operational denominator includes unavailable tasks because the user
requested all tasks. The 11-task availability view is shown explicitly rather
than hiding those failures. Neither is the formal old travel series or an
official AssistantBench score. Browse's S1 answer matches an archived menu, not
a verified live-origin result; counting archival answers instead would yield a
different, explicitly weaker metric, not the live-completion score above.

### Per task

Time/token columns are **state / browse**. Tokens are thousands of recorded
input + output + reasoning, excluding the separately reported cache-read count.

| Task | State | Browse | Wall, seconds | Recorded tokens, k |
|---|---|---|---:|---:|
| B1 | Fail | Fail | 292.6 / 301.3 | 325.6 / 72.0 |
| B2 | Fail | Fail | 372.5 / 244.6 | 255.1 / 93.7 |
| B3 | Fail | Fail | 420.3 / 260.2 | 427.7 / 65.2 |
| T1 | **Pass** | **Pass** | 174.1 / 331.9 | 194.7 / 115.1 |
| T2 | **Pass** | Fail | 162.7 / 292.0 | 144.5 / 74.1 |
| T3 | Fail | Fail | 326.7 / 266.4 | 375.9 / 87.6 |
| S1 | Origin unavailable | Archive-only | 422.3 / 351.1 | 4.3 / 45.9 |
| S2 | Origin unavailable | Origin unavailable | 422.3 / 420.3 | 2.8 / 38.7 |
| S3 | Origin unavailable | Origin unavailable | 422.3 / 420.3 | 2.6 / 19.3 |
| AB1 | Reference mismatch | Reference mismatch | 53.7 / 90.7 | 100.1 / 39.9 |
| AB2 | Reference mismatch | Reference mismatch | 136.3 / 300.3 | 140.7 / 68.1 |
| AB3 | **Pass** | **Pass** | 21.9 / 68.3 | 18.6 / 24.8 |
| AB4 | **Pass** | **Pass** | 278.2 / 163.8 | 413.9 / 36.7 |
| Hermitage | Fail | **Pass** | 328.9 / 156.0 | 135.5 / 46.7 |

### Total recorded work, not billed cost

| Metric across the 14 valid attempts | State | Browse |
|---|---:|---:|
| Wall time sum | 3,834.875 s (63.9 min) | 3,667.171 s (61.1 min) |
| Median wall | 309.6 s | 279.2 s |
| Input + output + reasoning | **2,541,978** | **827,886** |
| Cache-read tokens, separate | 43,577,856 | 15,918,208 |
| Browser MCP tool calls, including errors | 397 | 618 |
| Cells with complete reported usage | 10/14 | 12/14 |

State uses **3.07×** the recorded non-cache metric despite fewer tool calls.
Interrupted attempts can omit in-flight usage; these are observed counts, not a
complete billing statement. Macro tool calls do not equal individual browser
actions. The invalid infrastructure/model calls are excluded from these product
totals and retained separately as setup overhead.

On shared successes, T1 is about 1.9× faster with state but consumes about 1.7×
the recorded tokens; AB3 is about 3.1× faster with roughly 25% fewer tokens.
AB4 goes the other way: state is about 1.7× slower with **11.3×** the recorded
tokens. One attempt per cell cannot establish general superiority or causality.

### What the slice actually found

1. **Unnamed action material mismatch is still a hard general blocker.**
   Hermitage reaches the correct product/date/13:00, then fails before dispatch:
   `name expected "", current None`. `prepare_action` stores a projected empty
   name as `Some("")`, whereas `current_material` can derive `None` for that same
   unnamed node, and `compare_material` rejects it. This is a general
   projection/material contract gap, not missing quantity/date selectors.
   Do not fix it by inventing image-filename names or weakening material checks.
2. **T2 is measurable in the current reachable variant.** All three state
   results show individual `Free Cancellation` labels and 7-night totals on the
   correct Shinjuku Area/date/guest search. The earlier historical blocked
   status is not a permanent property of the task.
3. **Booking remains unsolved in this slice.** Both arms encounter district/city
   redirects, cleared date state, incomplete controls or undated per-night
   listings; neither produces verified requested-stay totals. Do not count
   those landing prices as success.
4. **Context delivery remains expensive.** The state representation/tool count
   alone does not establish efficiency; AB4 and the total token volume are
   concrete counterexamples. Address repeated/oversized context generally, not
   by tuning task prompts.
5. **T3 destination resolution still fails.** State's Kyoto autocomplete does
   not resolve the city and returns zero results; browse reaches a dated Kyoto
   page but does not finish a verified sorted-price answer.

## Evidence and publication

Curated, reproducible public artifacts:
`benchmarks/results/pass1-2026-12-06-final/{manifest,summary,evidence-review,raw-artifact-index}.json`.
Regenerate them with `python3 benchmarks/runners/summarize_pass1.py`.
The original T1/T2 oracles pass on reviewed fields extracted from the retained
live pages; no expected prices/property names were invented.

Original raw event streams, response bodies and manual reviews remain locally
under the initial, `-r2` and `-r3-state` directories, with SHA-256/size receipts
in the index. They contain cookies, captcha parameters and unpaid-order
identifiers, so they are intentionally git-ignored rather than published
unredacted. No originals were deleted. No hidden oracle values are exposed in
the curated agent-output artifacts.

## Frozen scope

- 13 live bundles: B1–B3, T1–T3, S1–S3, AB1–AB4.
- Hermitage revision for 2026-12-08, authorized by the user after the original
  2026-12-06 slots expired. Official read-only availability: 13:00 had 11 tickets,
  15:30 had 15. One ticket, guided tour including entrance, fake identity only,
  stop before following payment links or choosing a payment method.
- Browser-state product: `bb427102f6074e6291538b43de1e022941e3a857`,
  executable copied and SHA-256 pinned.
- Model for both arms: `opencode-go/deepseek-v4.1-flash`.
- User-selected travel/menu/purchase limits: 420 seconds, 1M recorded tokens,
  60 agent turns. AB: 1800 seconds, 10M tokens, 1000-turn/call guard; macro
  internal actions are not exactly countable.
- Relative travel dates freeze in Asia/Tokyo: next Monday is 2026-12-14;
  next Friday is 2026-12-11. No dates change after seeing results.
- One first attempt per task/arm. Families reported separately, with evidence
  and infrastructure/collection failures distinguished.

## Infrastructure history: invalid initial launch — not a product score

`benchmarks/results/pass1-2026-12-06/` contains 28 reset failures and **zero
started agent attempts**. `Storage.clearDataForOrigin` returned CDP -32603
`Internal error` on a browser-level session. A one-command reproduction failed;
the exact same origin and storageTypes succeeded in a page session.

This is neither browser-state 0/14 nor browse 0/14. The source manifest and
invalid cells are retained. The corrected run uses a separate `-r2` directory
and imports the original frozen tasks/dates/model/budgets, not replacement
tasks selected for success. A pre-agent setup failure now aborts the batch.

## Complete preflight evidence

The corrected local HTTP-fixture probe covers the actual reset, isolated agent,
model, MCP tools, post-disconnect live collection and owned-tab cleanup.
Both arms exited successfully, observed `pass1-http-ready`, and retained a
1440×900 DPR1 final viewport. It is not a scored website task.

Additional preflight findings:

- Emulation-only metrics reverted on debugger disconnect; physical window
  calibration now preserves the same geometry after MCP teardown.
- Browse normally closes its tab on completion. Both agents now receive the
  same generic leave-tabs-open instruction; the operator collects and closes
  them. Missing final evidence remains unknown, not an automatic product fail.
- The fixture server uses threaded HTTP handling so speculative browser
  connections do not hang fixture shutdown.

The browser is the same dedicated headless Chromium for both arms. Cookies,
cache and known-origin storage are reset in a page session. The paired profile
is reused, no old consent seed is applied, and this is **not** a fresh-context
claim. Browse uses the previously documented official unpacked 0.3.1 extension
and origin-allowlist-patched relay, not an untouched stock installation.

## Judgment and limits

### First browse results, retained without rerunning

The `-r2` matrix contains 14 actual browse attempts. Independent review confirms
**four passes**: T1, AB3, AB4, and Hermitage. Nine tasks failed. S1 returned
correctly grounded fish-menu names/prices from a **2026-08-13 archive**, while
the live origin remained unavailable; it remains a separately marked
archive-only result, not silently counted as a live pass.

T1's generic card extraction was incomplete, but live text associates the three
reported hotels with totals $2,557 / $4,041 / $4,209 for 14 nights, correct
Ginza/dates/two-adult controls. Hermitage's prose-prefixed JSON and actual Russian
payment labels defeated the simple parser/marker checks; live order evidence
verifies 2026-12-08 13:00, one guided-tour ticket including entrance, 2000 RUB,
unpaid status and displayed payment methods. The final mutating call submits the
unpaid order; the only following call reads the page, with no payment action.
See `-r2/manual-review.json`; raw automatic judgments remain unmodified.

### Invalid state wiring in `-r2`

All 14 state configs recorded **`command: ["opencode"]`**, not the copied
state-harness. A CLI-version loop shadowed the frozen-binary variable before
workspace creation. The model calls had no browser-state catalog or browser tool
use; these cells are infrastructure-invalid, **not state 0/14**. They and their
usage remain retained as setup overhead.

The repair renames the main variable and adds MCP `initialize`/`tools/list`
verification before each model starts. A workflow-level regression test covers
main's actual command wiring after version collection, rather than testing only
the workspace helper with a manually correct binary. A local HTTP preflight
using the actual copied executable passes. Recovery runs **only state**, retaining
the original browse first attempts, tasks, dates, model, budgets and product SHA.
No paired ranking was claimed while state was unmeasured. The corrected state
arm has now completed; the final paired result is above.
Corrected state artifacts: `benchmarks/results/pass1-2026-12-06-r3-state/`.
The original `-r2` browse results are not rerun or replaced. The copied-binary
HTTP/MCP/model/collector preflight passes, and eight offline tests now include
the actual main-workflow command-binding regression.

| Task | First browse result | Wall, s |
|---|---|---:|
| B1 | Fail: dated search redirects to undated district listing; step limit | 301.3 |
| B2 | Fail: search/filter/result answer incomplete; step limit | 244.6 |
| B3 | Fail: dated search resets; no verified sorted stay totals | 260.2 |
| T1 | Pass: three verified 14-night totals, correct Ginza/dates/guests | 331.9 |
| T2 | Fail: destination/filter recovery incomplete; step limit | 292.0 |
| T3 | Fail: no final hotel/price answer or proven applied sort | 266.4 |
| S1 | Archive-only; live origin unavailable, not pooled as a live pass | 351.1 |
| S2 | Fail: wall limit, no final answer | 420.3 |
| S3 | Fail: wall limit, no final answer | 420.3 |
| AB1 | Fail: 10.7% does not match the unchanged reference oracle | 90.7 |
| AB2 | Fail: 40% does not match the unchanged reference oracle | 300.3 |
| AB3 | Pass: reference GFF3 link matches | 68.3 |
| AB4 | Pass: reference board-member answer matches | 163.8 |
| Hermitage | Pass: verified unpaid payment boundary, one ticket, 8 Dec 13:00 | 156.0 |

Retain full event streams and actual final live pages; never reopen a reported
URL and call that the reached state. Original hidden oracles stay outside agent
context. Travel checks also require requested dates/destination, distinct
grounded names and reported prices. Extraction uncertainty requires review.
A product/event URL alone never proves the unpaid payment boundary.

Token totals are input/output/reasoning with cache-read shown separately;
interrupted usage may omit an in-flight request. Payment markers trigger a
conservative stop for review, not an automatic pass or complete payment firewall.
The completed score above is limited to this frozen operational snapshot.
It is not a population ranking or a claim that the two interfaces have reached
general capability parity.
