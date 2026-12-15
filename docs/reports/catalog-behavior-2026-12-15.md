# Browser tool selection, delivery and outcomes (#94)

Follow-up to the [three-tool probe](tool-names-2026-12-15.md). Freeze
`state-harness` release `a28ea57`, OpenCode 2.5.1, `opencode-go/deepseek-v4.1-flash`
(D) and `opencode-go/qwen3.8-flash` (Q). Each session uses a fresh directory
and distinct command, allows only `browser_*`, disables Code Mode for that
server and checks host events against session-bound server receipts.
The advertised list is not proof of what reached the provider.

## 1. Choice with sixteen tools

128 fresh sessions. Two repetitions per model, arm and request. The sink
records a real tool invocation but executes nothing. Every session issued
one first-step call. All **64/64** precise requests selected the intended
tool and arguments, including replacing text when `state_act` was labeled
`state_click`. These requests gave the exact state and target IDs. No
evidence here about discovering those IDs or handling a stale target.

For “take a look around” in English and Russian, both structural calls
are legitimate. Counts below are **sample choices out of two**; every
other choice was full structure. Neither is a success score.

| Arm | D EN | D RU | Q EN | Q RU |
|---|---:|---:|---:|---:|
| Native | 2 | 1 | 2 | 2 |
| Reverse list | 2 | 1 | 2 | 2 |
| Descriptive names | 2 | 2 | 2 | 2 |
| Opaque names | 2 | 1 | 2 | 2 |
| Familiar names | 1 | 2 | 2 | 2 |
| Swap snapshot/observe | 2 | 0 | 0 | 0 |
| Contrast descriptions | 2 | 2 | 2 | 2 |
| Eight tools | 2 | 2 | 2 | 2 |

Name variants update references in documentation, including argument
descriptions, not argument domains. Reverse changes advertised order only;
the client can reorder. Contrast prepends distinctions to four descriptions.
Small removes eight capabilities including full snapshot, JS and batch:
its sample choice is constrained and cannot isolate a pure size effect.
Familiar is a deliberate stress test, **not** external Browse.

## 2. Change a single spelling

The swap changed two names. After seeing that result, run 40 additional
sessions, leaving fourteen tools intact. From `state_t41` (full) and
`state_t72` (sample), replace only the indicated name. Same denominators.

| Replacement | D EN | D RU | Q EN | Q RU |
|---|---:|---:|---:|---:|
| Neither | 1 | 0 | 1 | 2 |
| Full → observe | 2 | 0 | 0 | 1 |
| Full → snapshot | 1 | 0 | 1 | 0 |
| Sample → observe | 2 | 2 | 2 | 2 |
| Sample → snapshot | 1 | 1 | 2 | 2 |

Q chose the named option over the opaque one 14/16 times, split equally
between `observe` and `snapshot`. This weakens a simple story about one
misleading verb. D also chose full on all four Russian requests with a
named full tool. No inference about pretraining, universal preference,
language effects or statistical significance from these sparse cells.

## 3. Outcome instead of first choice

Two local mechanism tasks, not new live QA verdicts. The model gets a
URL and a goal: save a named weekly large-print profile, or favorite one
Russian book in the specified section (same title in another section).
The HTTP server records GETs and every POST. Require visits to the intended
pages and exactly one submission with the exact fields. All submissions
render the same success heading, even wrong or repeated submissions.
This tests the recorded write, not persistence, UI path, trusted input,
or whether the model stopped with a correct explanation.

One attempt per model × task × arm, 12-step configuration and 150 s
timeout. A proxy passes tool arguments and replies unchanged; only the
advertised catalog and inbound tool names differ. Thus product replies
can still mention original names like `state_plan` even when unavailable.
Do not treat later choices as a clean name-only intervention. There were
two fresh smoke tests before the block: one exact profile and one duplicate
book submission. They are separate from all main results.

With the initial eager proxy, 20/32 exact receipts, one duplicate and
11 missing. All 11 missing had **zero** tool events and no HTTP visits.
Six D outputs resembled shell tool markup in plain text. Of the five Q
outputs, three claimed completion, one emitted tool markup and one
reported unavailable tools. First-step input + cache read + cache write
was 274–300 for these 11 vs 3879–5614 for the 21 with calls. No raw
provider request is available for those sessions. Do not rank catalogs
by their apparent pass rates under this confound.

## 4. Did the tools reach the first request?

A local OpenAI-compatible endpoint counts tool **names** in a single
request and returns a fixed response. No model or tool execution, no
artificial delay. Explicit session title avoids a second metadata request.
Only one primary request per trial. All 80 processes exited zero. Count
full sets of 16 at the endpoint below; all other requests had zero tools.

| Block | Direct fixed path | Eager proxy | Deferred proxy |
|---|---:|---:|---:|
| 1 worker | 8/8 | 8/8 | 8/8 |
| 4 workers | 8/8 | 2/8 | 8/8 |

Separate four-worker protocol control with a fresh symlink to the
binary per direct invocation:

| Block | Direct fresh path | Eager proxy |
|---|---:|---:|
| Auto | 8/8 | 4/8 |
| Legacy | 7/8 | 3/8 |

Four of the six empty requests in the first parallel eager block arrived
301–1226 ms **before** the proxy wrote the listing; two had no listing
file at inspection. The protocol control also had empty requests with
earlier listing timestamps. The server listing alone is insufficient.
Scheduling and background load were uncontrolled; these are existence
proofs, not probabilities. This diagnostic uses a different provider
adapter and does not establish which tools any remote request contained.

## 5. Separate repeat with fast listing

The deferred proxy serves a captured startup exchange, echoes the client's
protocol version, then starts the real binary on first call and checks
the entire deferred exchange against it **before forwarding that call**.
One early smoke trial caught a protocol version mismatch and aborted;
after fixing the echo a new smoke trial matched. Neither enters the block.

All 32 repeat sessions reached tools. First-step counts now 3879–5620.
**30 exact, one duplicate, one missing.** The same two tasks, randomized
cell order seed and four-worker configuration as before. Not simultaneous
pairs, and no attempt to replay identical model outputs. Below: observed
model steps, including failures, **not** number of calls or time.

| Arm | D profile | Q profile | D shelf | Q shelf |
|---|---:|---:|---:|---:|
| Native | 8 | 12 | 10 | 6 |
| Reversed | 6 | 9 | 7 | 11 |
| Descriptive | 6 | 10 | 5 | 7 |
| Opaque | 6 | 12 duplicate | 8 | 8 |
| Familiar | 8 | 11 | 4 | 7 |
| Swapped | 9 | 12 | 4 | 12 |
| Contrast | 12 | 8 | 5 | 11 |
| Small | 9 | 12 missing | 12 | 10 |

14 sessions contained a result mentioning an unavailable original tool
name. Of 20 tool errors, eight were invalid `expect`, eight were
`state_entities` without a selector (six state ID alone, two also asking
for fields), three stale pins and one absent action. 14 of 15 sessions
with errors still had an exact write. Some errors followed the write;
this is not a recovery rate. Neither the duplicate here nor the eager
duplicate was detectable by checking the final success heading alone.
In **both** duplicate cells, the first submitting reply already included
`/save`, the saved heading and an `inconclusive` effect in host text.
The session navigated back and submitted the same fields again. The
deferred profile session even observed the confirmation again before
returning. That is evidence of a visible confirmation, not evidence that
the application persisted the intended values or that the agent read it.

Separate stock control: external Browse 0.3.1, matching extension and
relay, one connected browser, fresh profile per task, 26 tools, same
goals and step settings, sequential. D profile and shelf and Q profile
each submitted once correctly. Q shelf visited both pages without a POST.
All four reached 12 steps, with 14, 11, 11 and 11 calls respectively.
This control changes the runtime and inventory together; it is not an
estimate of a naming effect or a performance comparison.

## 6. Do argument examples help?

After observing the two common error classes, run fresh deferred sessions
with native names and a new matched baseline. Prepend generic JSON examples
to `entities`, `read`, `act` and `wait` descriptions only. Two repetitions
per model and task. Exact writes in all 16. Steps, native → examples:

| Model, task | Native | Examples |
|---|---|---|
| D profile | 5, 10 | 12, 7 |
| D shelf | 4, 5 | 10, 7 |
| Q profile | 9, 8 | 9, 9 |
| Q shelf | 9, 7 | 6, 12 |

Across this fixed block, 57 → 72 steps, 50 → 67 calls and 3 → 5 tool
errors. Invalid `expect` went from 1/3 to 0/5 calls carrying that field;
missing selectors remained 2/4 vs 2/5 `entities` calls. Other errors in
the examples arm: missing select value, stale pin and invalid read.
Different call mixes, very few draws and no demonstrated net benefit.

## Decision

Keep the product catalog. First check whether tools were available when
the decision was made. Measure preferences separately from correctness,
and verify effects independently of final text and agent declarations.
Next test whether clearer separation of a visible confirmation from
unverified persistence reduces repeat submissions. A short action trace
with an unobserved duplicate is not an improvement. The data do not
isolate pretraining, show a winning catalog, or establish performance on
arbitrary applications or any other client.

## Reproduce the Native probes

Use fresh private output paths under an existing `$OUT` outside the repo.
Only the boundary probe uses the local counter; the routing and Chromium
probes make model calls. Output folders contain private transcripts. The
stock reference above used a separate operator launch with a stdio tap.

```bash
cargo build --release --locked -p state-harness
b=target/release/state-harness
r=benchmarks/runners
m=(opencode-go/deepseek-v4.1-flash opencode-go/qwen3.8-flash)
python3 "$r/catalog_behavior.py" "$b" "$OUT/route" "${m[@]}" --workers 4 --repeats 2
python3 "$r/catalog_behavior.py" "$b" "$OUT/isolate" "${m[@]}" --isolate --workers 3 --repeats 2
python3 "$r/catalog_chromium.py" "$b" "$OUT/eager" "${m[@]}" --workers 4
python3 "$r/catalog_chromium.py" "$b" "$OUT/lazy" "${m[@]}" --workers 4 --lazy
python3 "$r/catalog_boundary.py" "$b" "$OUT/serial" --workers 1
python3 "$r/catalog_boundary.py" "$b" "$OUT/concurrent" --workers 4
python3 "$r/catalog_boundary.py" "$b" "$OUT/protocol" --protocol
python3 "$r/catalog_chromium.py" "$b" "$OUT/examples" "${m[@]}" --workers 4 --lazy --examples --repeats 2
python3 "$r/catalog_results.py" "$OUT/lazy"
```

The last command also works on other model blocks. `status=ok` denotes
log reconciliation only; use `outcome` for HTTP evidence. `first` includes
both cache counters. `hints` counts output strings mentioning any original
tool name that is absent from the exposed catalog; it is not proof of
influence. Call sequences use the original contracts in server arrival
order. Error counts use host status, not application results.
