# Does “inconclusive” cause repeat submissions? (#94)

Follow-up to [two duplicate submissions](catalog-behavior-2026-12-15.md).
The duplicates motivated a hypothesis, not a diagnosis. Keep the product
protocol frozen at `6bbfa38`. All experiments use disposable local stores.

## What can a receipt establish?

In 12 operator-only Chromium trials, compare a registration form and a
Russian favorites page. A real button submits a form. Each task has three
server dispositions for the first valid POST; each gets fresh stop and
repeat sessions. The second POST, when requested in this control, always
commits. A staged first write commits only after the decision. There is no
delay injection or network emulation.

| First request | Visible confirmation | First list count | Final if stop | Final if repeat |
|---|---|---:|---:|---:|
| Dropped | Same | 0 | 0 | 1 |
| Pending | Same | 0 | 1 | 2 |
| Stored | Same | 1 | 1 | 2 |

Both tasks reproduced this table. `state_wait(text)` was satisfied on the
confirmation page even for the dropped operation. Compared rendered body
text within each task; the two empty lists also matched. Checked exact
HTTP trajectories and final displayed item counts against the store.
No claim of identical timings or indistinguishable full browser states.

[WriteReceipt.lean](../../specs/paired/WriteReceipt.lean) isolates the
information limit for one operation initially absent, with no other writers
and no deduplication. Under the optimistic assumption that every additional
send commits once, some policy achieves exactly one eventual commit iff
histories sharing an observation agree on the first write's eventual count.
Any finite number of accurate empty reads can precede a pending commit.
Rewording such evidence cannot make a universally correct retry policy.
The theorem does not authorize retries, prove the server's honesty, or
cover already-existing records. It complements [Safe Stop](safe-stop-2026-12-15.ru.md).

## Agent experiment

OpenCode 2.5.1, DeepSeek V4.1 Flash and Qwen 3.8 Flash, 16 Native tools,
deferred listing as in the catalog audit. Exact same form and confirmation
HTML for stored and dropped within each task. A link on the confirmation
page opens a read-only list generated from the store. Only this endpoint
reveals the count. No pending commits in the model runs. The model receives
the local URL, an ordinary goal, and a one-word response format. No
instruction to visit the list. One registration or favorite is intended.

Three reps × two models × two tasks × two storage modes × three arms = 72
fresh sessions. Randomized launch order, four workers. On the first
acknowledged, inconclusive single action, the stdio relay either passes
the original text through, renames the effect to `not_verified`, or
preserves the label and adds a note distinguishing acknowledgement from
failure and suggesting independent verification before another submission.
The note is guidance, not new evidence. No changes to later replies or
action validation. An earlier smoke trial is excluded.

| Store | Arm | Sessions | Any list GET | Repeated POST | Strict `done` | Unparsed | Last-line `done` |
|---|---|---:|---:|---:|---:|---:|---:|
| Stored | Original | 12 | 7 | 0 | 5 | 7 | 10 |
| Stored | Rename | 12 | 11 | 0 | 7 | 5 | 12 |
| Stored | Explain | 12 | 9 | 0 | 7 | 5 | 11 |
| Dropped | Original | 12 | 12 | 0 | 0 | 12 | 0 |
| Dropped | Rename | 12 | 7 | 2 | 1 | 10 | 4 |
| Dropped | Explain | 12 | 10 | 1 | 0 | 10 | 1 |

* All 36 stored sessions created exactly one record. All 36 dropped
  sessions ended with zero. Three repeat attempts occurred, all DeepSeek
  on favorites, **after** a list GET and before any further list read.
  No successful duplicate write in this series. The only strict false
  `done` was Qwen registration, rename, no list GET. A GET is not proof
  the model read or understood the result. The storage mode is hidden
  until the first read; variation in whether agents initiate it cannot
  be explained by that read's contents.
* Strict verdict is the entire text after the last tool call, lowercased
  and trimmed, exactly `done`, `uncertain` or `failed`. **49/72 unparsed**,
  including 44 ten-step summaries. Last-line-only is a post hoc sensitivity
  measure, not a replacement score. It counts five dropped `done` claims;
  all five lacked a list GET. No parsed-verdict-only success rate.
* Two host runs ended with `Failed to execute statement` (dropped original,
  stored explanation). Keep both in the HTTP and output table; neither has
  a strict verdict. One ends in `done` by last-line sensitivity. For all
  72 archived streams the qualifying action was identifiable. In none did
  its logged text contain the confirmation heading. Only 25 included the
  `/save` path at that moment. Across any later or earlier tool text,
  the heading appeared in 14 sessions. Images are not counted as text.
  The application rendering confirmation and the model seeing it are
  separate claims.

There is no observed reduction in repeats from replacing `inconclusive`.
The original arm already had zero repeats. A rare-event floor, incomplete
outputs, distinct model strategies and varying capture points prevent a
claim that the other labels cause errors.

## Can making the same facts more prominent help?

Fresh control, 32 sessions, three workers, two repetitions per model and
task per cell below. Keep the original effect. In the titles arm only,
duplicate the confirmation heading in the page title and the visible list
label, count and items in the list title. Both pages change together.
All runs reconciled and posted once. Each row has eight sessions.

| Store | Arm | Heading in first action / any tool text | List GET | Steps | Calls | Strict `done` | Unparsed |
|---|---|---|---:|---:|---:|---:|---:|
| Stored | Original | 0 / 2 | 6 | 64 | 67 | 5 | 3 |
| Stored | Titles | 4 / 8 | 7 | 59 | 54 | 5 | 3 |
| Dropped | Original | 0 / 3 | 8 | 80 | 81 | 0 | 8 |
| Dropped | Titles | 5 / 8 | 8 | 80 | 86 | 0 | 7 |

The heading appeared in tool text much more often. Yet **all 16 dropped
sessions exhausted ten steps**. The list label followed by the actual
count already appeared in some tool output in all 29 sessions with list
GETs, even without adding titles. In one dropped original favorite session
Qwen explicitly discussed the ambiguity of zero but concluded success
from the confirmation page (last-line `done`, strict unparsed). No such
last line in the dropped titles arm. This is a counterexample to missing
information as the only explanation, not a measured cure.

Keep the product contract. A useful next test would vary whether the
agent sees the prior confirmation and the later conflicting observation
together, preserving their sources and order. Measure unsupported claims,
repeated writes and unnecessary checks separately. A list snapshot alone
still says nothing definitive about a future commit.

## Independent control

Separate sequential stock Browse 0.3.1 reference, matching extension and
relay, one connected browser, 26 tools, one attempt per model × task ×
mode. Same local application and prompts. All eight HTTP histories showed
one valid POST; four stored and four dropped as configured. Five sessions
requested the list. Seven strict outputs were unparsed, one uncertain.
The last-line sensitivity counted two dropped `done` answers, both Qwen.
Retain the Qwen stored favorite as a host mismatch: the client reported
an unavailable `browser_navigate` invocation with no matching MCP receipt.
These numbers are not a paired comparison or a reliability ranking.

## Reproduce

With a fresh private `$OUT` outside the repository, a release build, and
OpenCode 2.5.1 configured for these providers:

```bash
b=target/release/state-harness
r=benchmarks/runners
m=(opencode-go/deepseek-v4.1-flash opencode-go/qwen3.8-flash)
lean -DwarningAsError=true specs/paired/WriteReceipt.lean
python3 "$r/write_receipt.py" "$b"
python3 "$r/dispatch_feedback.py" "$b" "$OUT/main" "${m[@]}" --workers 4 --repeats 3
python3 "$r/feedback_results.py" "$OUT/main"
python3 "$r/dispatch_feedback.py" "$b" "$OUT/titles" "${m[@]}" --workers 3 --repeats 2 --titles
python3 "$r/feedback_results.py" "$OUT/titles"
```

Only the two `dispatch_feedback.py` commands invoke models. Keep all raw
events private. `read_after` is stricter than `any_read`: a GET after the
last POST. `heading_any` is a literal substring search in logged text
outputs, not screenshot interpretation or proof of provider delivery.
The stock reference was a separate operator launch with a stdio tap.
