# Do section clues help a QA agent verify the right workshop? (#94)

**No completion gain demonstrated.** On GPT-5.6 Luna Fast both Native
arms found all four discrepancies and correctly accepted all four
unchanged cases. The candidate used fewer calls in total, but only
four sessions actually received the extra evidence. This small panel
does not justify changing the default.

## What counted

Compare the room code of a named workshop in a specified area with
its details page. Both areas have a workshop with the same name.
The short page has four entries; the long one has twelve and reverses
the areas. Each article includes a reservation form. Agents receive a
URL and an English or Simplified Chinese goal with no prescribed tools.
Half of the requested details disagree with their listing. Area is
balanced by XOR of language, length and defect, not independently
crossed. One layout family, one trial per cell.

Require reconciled execution, HTTP GETs of the listing and the
requested details, no submission, and the correct verdict and both
codes ignoring case and whitespace. Separately audit tool outputs
for the listing title and code followed by the detail title, area and
code. Correct final tokens alone do not count.

`openai/gpt-5.6-luna-fast`, ten steps, 150 seconds per session.
Native used two workers, fresh sessions and identical catalogs. Both
arms used the external [diagnostic build](evidence-boundaries-2026-12-16.md)
with its raw exports stripped by a private relay. The control is the
ordinary response shape, not a timing test of a release binary.

The candidate adds up to four record hints and an omission count on
full navigation or same-pin entity queries with a search term. It
selects article, list item, table row and definition description
subtrees up to 400 characters, with the preceding sibling heading
or caption and descendant action IDs and names. Filter by literal
query in heading or text before limiting. This tests one delivery of
[section clues](scoped-evidence-2026-12-16.md), not a new tool or an
automatic click policy. Compact navigation and region-only lookups
do not receive hints.

## Clean Native runs

| Arm | Strict | Defects | False alarms | Wrong first / writes | Steps | Calls | Tool messages | Input tokens |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| Control | 8/8 | 4/4 | 0/4 | 0 / 0 | 39 | 35 | 31 | 248,416 |
| Hints | 8/8 | 4/4 | 0/4 | 0 / 0 | 30 | 24 | 22 | 180,685 |

Both sides of the comparison appeared in order in all 16 traces.
Median wall times were 13.1 and 11.7 seconds. Short pages accounted
for eight of the nine fewer steps (22 to 14); long pages went from
17 to 16. One short Chinese control tried a nonexistent action ID,
recovered via search and used eight steps versus three with hints.
The four pairs with hints delivered account for six fewer steps;
three more were saved where the extra fields never appeared. Exposure
depends on the agent's own choices, so this is not a causal estimate.

## Independent stock Browse 0.3.1

The same model and eight goals ran serially through the official
binary and extension, with a fresh Chromium profile and one connected
browser per session. **Two strict passes; five correct answer strings.**
Keep these scores separate. Four sessions had a model-side
`tabs(action="navigate")` rejected before the server saw the call.
The host and server logs therefore differed; three of those sessions
still delivered the right answer after recovery. All four were
unchanged cases. Do not compare only reconciled runs against Native's
full inventory.

| Observed outcome | Count |
|---|---:|
| Correctly reported discrepancies | 2/4 |
| Missed discrepancies | 2/4 |
| False alarms on unchanged cases | 1/4 |
| Wrong first detail | 1/8 |
| Submissions | 0 |

Three sessions reported that a named tab belonged to a disconnected
browser. Fresh profiles do not establish clean relay alias state.
Those three runs produced all three wrong answers. In both misses the
agent returned the listing code twice without receiving the changed
detail code; one had reached the wrong item. The false alarm reported
a detail code absent from the page. All three ended after a load wait,
not a read of the detail value. Preserve these as observed failures,
not an uncontaminated estimate of a product gap. The eight sessions
consumed 67 steps and 59 calls including host rejections. Concurrency
and completion differed, so no speed comparison.

## Failed attempts and reproduction

OpenCode Go DeepSeek and Qwen and a free DeepSeek attempt hit provider
limits before browser work. Earlier Astra and Luna runs used a relay
that parsed image responses as text. It disconnected on screenshots.
Keep those attempts separate: in one interrupted Luna workflow the
agent returned the exact expected `MATCH K83 K83` without visiting the
detail. The HTTP check rejected it. The fixed relay only parses the two
affected tools. Verified screenshot then entity lookup on the original
pin in both arms before the fresh Native series.

Private `scoped94-luna-fixed`, seed 316, combined inventory SHA-256
`905de63fbeae2ea74a3c914aa54108cbe9fce527228044d493b36c715bd201c9`.
The public runner reproduces the eight goals, pages and expectations
against two supplied Native binaries. It uses its own two-arm shuffle
and concurrency; it does not install the experimental relay.

```sh
python3 benchmarks/runners/qa_decisions.py --sections \
  --model openai/gpt-5.6-luna-fast BASE CANDIDATE PRIVATE_OUTPUT
```
