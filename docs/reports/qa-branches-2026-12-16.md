# When does nearby text save QA work? (#94)

**On two-card listings the useful change was showing which facts went
with each link.** Adding ready-to-copy arguments on its own did little.
Introducing a second plausible code wiped out the savings. Filtering two
known sources of noise restored them, but the result is still a layout
hint, not a visibility or ownership guarantee.

## What was measured

Follow-up to [direct addresses in search](qa-decisions-2026-12-16.md).
Here the intervention is in the full `state_navigate` reply, not search.
All arms use the same catalog and retain the original selectors. The
task is to check a named listing against its details page, leave data
unchanged and return a verdict and both codes. No tool is prescribed.

Isolated Rust variants based on `db6eb61`:

- **Base:** existing delivery.
- **Context:** within one document, group actions by kind, role and
  nonempty name. For each repeated action, climb until the next parent
  would contain another member of the group. Deliver `branch_text` from
  that subtree using the heading text helper (layout present, skip hidden
  ancestry, normalize, truncate at 64 characters). Omit empty text, the
  action name alone and controls with explicit `form` attributes.
- **Address:** add `args: {state_id, action_id}` to each returned action.
  Preserve `id` and `entity`. This test covers clicks, not required input.
- **Both:** apply both additions. Compact replies do not get either
  addition. Keep those runs in their assigned arms.

Example: the same `Details` link with `entity:4, id:3` can now carry
`branch_text:"Clay studio South Room code: N26 Details Reserve"`.
The listing contains no detail-page result. In operator checks both
links had different entity and action IDs; all 16 target clicks reached
the expected detail and returned its code. An earlier section wrapper
had made both IDs coincide, defeating the intended addressing test.

OpenCode 2.5.1, Chromium 155.0.8059.84, `opencode-go/deepseek-v4.1-flash`
and `opencode-go/qwen3.8-flash`, English and Simplified Chinese, workshop
and library labels, two targets, two variants. One fresh session per
cell per arm, 10 steps, 150 seconds, four Native workers. Change the
detail code for half the cases using the fixed inventory, not an
independent cross of all factors. The two domains share fixture structure.

**Strict** requires reconciled execution, HTTP visits to the listing and
requested details, no submission and the exact three tokens ignoring
case and whitespace. **Reached** counts the target HTTP request, which
may be scripted. A separate content check looks for the expected verdict
and both values with visits and reconciliation, allowing extra prose.
This check is not proof of correct reasoning. Steps are completed model
steps, not a measure of internal thought. No submissions were recorded.

## Nested cards and homonyms

Two nested anonymous containers, with either distinct titles or the same
title and a North/South qualifier. Order varies by domain and language.
Each card has a hidden span and a script with distractor text. Neither
appeared in the added field. Private inventory `branch94-a`, seed 561.

| Arm (32 each) | Reached | Content | Strict | Steps | Tool messages | Calls | Eval | Errors |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| Base | 31 | 31 | 24 | 252 | 220 | 257 | 62 | 24 |
| Address | 32 | 32 | 25 | 244 | 212 | 253 | 63 | 21 |
| Context | 32 | 32 | 26 | 126 | 94 | 95 | 1 | 5 |
| Both | 32 | 32 | 26 | 131 | 99 | 106 | 10 | 3 |
| Stock Browse | 32 | 29 | 19 | 265 | 233 | 237 | 130 | 6 |

Context took fewer steps than base in 29 pairs and tied in three.
DeepSeek went from 116 to 70 steps and Qwen from 136 to 56. With context
alone, 24/32 second calls immediately opened the right detail via `act`,
versus zero at baseline. Median session time was 34.5 vs 18.7 seconds
for base vs context. Both had three compact replies without the
intervention, including its one wrong first visit. Context alone had no
compact replies and no wrong first visits. Address alone had one compact
reply. These differences prevent attributing small gaps between variants
to the fields alone.

Stock Browse 0.3.1 (`branch94-stock`, seed 571) used the same tasks,
isolated profiles and version-checked CLI, relay and extension. Two
pairing failures before model launch were retained; only those unstarted
cells were launched later. Three host/relay call mismatches remained.
Stock ran serially, so do not compare latency with concurrent Native.

## Falsification and follow-up

Replace the homonym variation with two separate challenges on distinct
titles: a second code in a transparent `div` before the actual code, or a
nested `aside` mentioning the other item with a different code. The raw
branch can flatten both into one string and lose the boundary. In
`branch94-neg` (seed 102), 32 sessions per arm, base vs context went
from 262 to 259 steps, 69 to 99 evals and 18 to 16 strict passes. One
context host mismatch. The apparent benefit did not survive the change.

In a new run (`branch94-guard`, seed 611), compare both again against
**filtered**: additionally request computed opacity, exclude zero-opacity
ancestry and skip text within a separate aside, navigation, dialog or
article subtree not containing the action. This changes capture and
rendering together. On all 16 operator triples the initial views agreed
after removing branch text. The filtered variant excluded the competing
code and retained the requested one. The isolated engine style-list test
initially failed because it expected two styles; updating that expectation
to include opacity passed all 55 engine tests.

| Arm (32 each) | Reached | Strict | Steps | Tool messages | Calls | Eval | Errors |
|---|---:|---:|---:|---:|---:|---:|---:|
| Base | 31 | 20 | 270 | 238 | 291 | 82 | 23 |
| Raw | 31 | 18 | 273 | 241 | 270 | 79 | 20 |
| Filtered | 32 | 26 | 129 | 97 | 98 | 9 | 6 |

One raw host mismatch. Filtered took fewer steps than base in 30 pairs,
tied once and took more once. DeepSeek went from 124 to 62 and Qwen
from 146 to 67. Median time was 38.0 vs 18.1 seconds. All 32 filtered
sessions reached the right detail first and had both values in their
respective tool outputs and a correct comparison in the final answer.
Twelve of 16 changed cases and 14 of 16 unchanged cases also conformed
to the exact output format.

**Not ready for default delivery.** Separate Chromium probes still
included unrelated text from a generic nested `div`, content placed
offscreen and content hidden with `clip-path:inset(100%)`. A third
same-name link can split a useful branch. The filter was designed after
seeing these fixtures; the second run is not held-out validation. Test
unfamiliar layouts, privacy-sensitive exclusions and capture overhead
before adopting it. Never infer dispatch permission from nearby text.

## Reproduction

[Runner](../../benchmarks/runners/qa_branches.py) with supplied experimental
executables, using a fresh private output directory per series. The
production binary has no experiment flags. The `long` field reused from
the listing runner denotes homonyms in `cards` and an aside in the other
two series. The runner's fixture tuples and shuffled cells were checked
against all three private Native inventories.

```bash
python3 benchmarks/runners/qa_branches.py cards "$OUT1" "$BASE" "$CONTEXT" "$ADDRESS" "$BOTH"
python3 benchmarks/runners/qa_branches.py challenge "$OUT2" "$BASE" "$CONTEXT"
python3 benchmarks/runners/qa_branches.py guard "$OUT3" "$BASE" "$CONTEXT" "$FILTERED"
```

Fixture SHA-256 (ordered tuples, sorted JSON keys, compact UTF-8):

- Cards: `419e3b0f031d28ba64bd0d4d1997bfc7a8bb5404662de270bfd6758b7ba60c74`
- Both challenges: `b6b728c0f00dbc187aaae89493389d3db156242e403939dc01e78ee4d6e99d1d`
