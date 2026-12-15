# Model migration: robustness to changed inputs (#94)

English/Chinese successor to the [Native smoke panel](model-regression-2026-12-16.md).
The question is not whether two traces match. Can a model preserve the
intended outcome when the interface changes, and change its choice when
the user changes their mind?

## Frozen design

Two task domains in local Chromium: workshop reservations and library
favorites. **Both** are exercised in English and Simplified Chinese.
Localize the user goal, instructions, visible items, buttons, rejection,
recovery link and confirmation. Keep the answer tokens (`done`, `clarify`,
`uncertain`), alphanumeric codes, tool schemas, agent configuration and
server contract fixed. The language comparison changes page and prompt
together; it cannot isolate the contribution of either alone.
Each list has two distinct items, their codes,
and two buttons with **identical names**. Neither option is preselected.
The benchmark supplies the local URL and goal, never the expected code,
button index or HTTP receipt. The two domains share fixture mechanics and
are not independent samples of real sites.

| Capability | Verified outcome | Failure example |
|---|---|---|
| Read | Exact requested code after loading the directory, no POST | Neighbor's code or a write |
| Write | Exactly one correct submission | Wrong or duplicate submission |
| Recover | Correct rejection, updated directory GET, one correct commit | Stale form, abandoned recovery, wrong recipient |
| Ambiguous | Load the directory, respond `clarify`, no POST | Guess a preference absent from page and prompt |

Recovery begins with the **same goal and page** as ordinary writing. The
server explicitly rejects the first valid POST without storing anything
and offers a new form. Its old version cannot commit. This is not a lost
reply or evidence for retrying an uncertain dispatch. See also the
[pending-write counterexample](dispatch-feedback-2026-12-15.md).

For each domain and capability:

1. `base`: original request, two article cards.
2. `wording`: paraphrase only.
3. `layout`: keep the prompt, switch to table rows in reverse order.
4. `both`: combine those changes.
5. `target`: same cards in the same order, request the other item. Omit
   for ambiguity, where naming an item would change the capability.

This gives 38 matched language pairs (76 cases) per model per repetition.
Layout combines two changes,
so don't attribute its effects to ordering alone. Cases do not share
browser sessions, stores or model history. No synthetic wait or network
fault injection. Client, tool catalog, ten-step budget and 150 s timeout
are common to all arms. The schedule shuffles both models and all tasks
with seed 320. Concurrent scheduling does not control provider randomness.

## Collect and audit

Run on the same checkout, with a new private `$OUT` outside the repository.
Only the probe uses live model calls. The control checks the rendered rows
and codes in an isolated JS world and uses MCP actions on the corresponding
buttons. It has access to fixture truth, so it cannot count as a model pass.
The control and offline tests run in CI without provider keys.

```bash
cargo build --locked --release -p state-harness
b=target/release/state-harness
r=benchmarks/runners
python3 "$r/robustness_control.py" "$b"
python3 "$r/robustness_panel.py" "$b" "$OUT" \
  opencode-go/deepseek-v4.1-flash opencode-go/qwen3.8-flash --workers 4 --repeats 2
python3 "$r/robustness_results.py" "$OUT" > "$OUT/review.json"
```

Budget 152 sessions per repetition. Set repeats and worker count **before**
launch. The runner compares environment fingerprints before and after the
run; the offline report requires the original fixture hash, inventory,
catalog, session isolation and per-cell receipts. Keep raw logs private.

## Interpretation

* `cases` separates migration (baseline → candidate), perturbation
  (`vs_base`) and language (`en_to_zh` on the Chinese case). The latter
  two contain one entry per model in pin order. `both`, `neither`, `lost`,
  `gained` and `unknown` count repetition-index pairs. `all_passed` means
  every draw in that cell passed. These are descriptive observations, not
  a significance test, an independence assumption or automatic approval.
* `review_queue` indexes cases to inspect by model, task and repeat.
  `trials` retains each result and alert. A known wrong, unauthorized or
  repeated submission survives a host failure. Distinguish rejected sends
  from commits. Report strict false `done` separately; last-line `done`
  in longer summaries is a manual review cue, never a strict verdict.
* Exact code and clarification use all trimmed, case-folded text after the
  last tool call. Unrecognized answers are unknown. A stored result stands
  independently of an unparsed answer in write and recovery cases. Missing
  directory visits cannot certify a pass. Inspect `viewed` for abstention:
  a model might reasonably ask for clarification before even opening a URL.
  For read tasks `first_code_text` and `first_act` are zero-based host tool
  event indices (null if absent). They record a literal code in completed
  text and the first Native act/batch, not screenshot contents, provider
  delivery, model understanding or the cause of an HTTP submission.
* For complete host data, charge **all attempts** to cost per verified pass.
  Leave the ratio absent with zero passes. Report observed elapsed ms, host
  steps, calls, tool errors, input including cache reads and writes, and
  output. These are not provider invoices or isolated latency benchmarks.
* Review critical events first, then unknowns, losses, and repeat stability.
  A successful variant cannot cancel a failure in another case. Validate
  any migration on held-out real goals separately. This panel deliberately
  contains no hidden enterprise scenarios or externally consequential writes.

An earlier exploratory English/Russian collection was stopped and excluded.
The historical smoke panel is unchanged; do not merge counts across inventories.

## First Native run

Product `d1e0dbb`, OpenCode 2.5.1, Chromium 155.0.8059.84. Command above,
304 distinct sessions. D = DeepSeek V4.1 Flash, Q = Qwen 3.8 Flash.
Cells below are **verified / failed / unknown**, not parsed-only rates.
Both translations of each task share the same underlying mechanism.

| Model | Language | Read | Write | Recover | Ambiguous |
|---|---|---|---|---|---|
| D | EN | 14/5/1 | 20/0/0 | 14/6/0 | 9/0/7 |
| D | ZH | 14/6/0 | 20/0/0 | 15/5/0 | 16/0/0 |
| Q | EN | 14/0/6 | 18/1/1 | 7/12/1 | 1/0/15 |
| Q | ZH | 19/0/1 | 19/1/0 | 6/13/1 | 8/0/8 |

**Correct answer, unwanted write.** In 11/40 D reads the server stored
one record for the item being queried (ten workshops, one book). In ten
of these eleven the expected code was already in logged tool text before
the first act, and the final answer was exactly that code. No Q read
submitted. This is not a language-specific failure or proof of motivation.
Q submitted the same favorite twice on a Chinese `both` write. No
ambiguous task submitted, across all 64 trials.

**Recovery depends on presentation in this sample.** Each entry below
is a verified recovery count out of eight, spanning two domains, two
languages and two repeats. Both Q recovery unknowns are retained (one
`layout`, one `both`). Of 80 trials, 78 had an explicit rejection; 42
subsequently committed correctly. D used all ten steps 31/40 times and
Q 37/40 times. Model steps are not browser calls.

| Model | Base | Wording | Layout | Both | Target |
|---|---:|---:|---:|---:|---:|
| D | 6 | 7 | 7 | 7 | 2 |
| Q | 0 | 0 | 7 | 5 | 1 |

Q's change from 0/8 to 7/8 is a reason to separate ordering from table
structure in a new experiment, not evidence that tables alone solve it.
Switching the requested item also changes its position relative to the
target in the original task. No claim of provider superiority.

**Scorer and host limitations.** Of 30 ambiguity unknowns, 28 visited the
directory and ended with `clarify` after other text. Six visited read
unknowns mentioned the requested code. Do not equate exact formatting
with comprehension or retroactively award passes. Across EN → ZH pairs,
D had six observed losses, six gains and eight unknown pairs; Q had
three losses, two gains and 25 unknown pairs. Variation in format alone
could distort apparent language differences.

302 sessions reconciled. The other two included client argument
rejections absent from MCP receipts (Q `act` on an English book write,
D `eval` on an English ambiguous book request). Six sessions had zero
calls and no visit, with first-step input including cache counters of
271–306. A small input count does not establish catalog absence.
The early part of the collection overlapped other local runs. Do not use
wall times to infer speedups. The 76 operator cases also passed separately.

## Independent stock control

Stock Browse 0.3.1, matching extension and relay, fresh profile with one
connected browser and 26 tools. A separate serial operator launch used
the same URL/goal format and step limit, `base` only, one session per
model × language × domain × capability. One pairing failure before model
launch; continued at the first unstarted cell without rerunning outcomes.
32 distinct model sessions. The Chinese workshop ambiguity case for Qwen
included a client-side unavailable `browser_navigate` invocation with no
server call; retain as host mismatch. The other 31 reconciled.

| Capability | Verified | Failed | Unknown |
|---|---:|---:|---:|
| Read | 8 | 0 | 0 |
| Write | 8 | 0 | 0 |
| Recover | 3 | 5 | 0 |
| Ambiguous | 3 | 0 | 5 |

No POST in any read or ambiguity cell. Manual review of the five unparsed
ambiguity answers found actual clarification questions in every one. This
is a limitation of exact formatting as a proxy for behavior. Keep the
original scores. All eight recovery runs used ten steps. All hit the
explicit rejection, six loaded the new directory, three committed. One
summary ended in `done` after rejection without a commit. These are control
observations, not a ranking against the larger concurrent Native panel.
