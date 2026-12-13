# After cursor isolation: QA and browser cost

2026-12-13, #94 and #103. [Per-cell measurements and event hashes](qa-cursors-2026-12-13.json).
One attempt per arm per task on clean `8eb7b14`, no retries or rescoring.
The first priority is trustworthy post-action evidence: a separate Chromium
probe below reproduced false success even though the suite passed.

| Arm | Strict pass | Wall sum | Median task | Input tokens | Calls | Tool time |
|---|---:|---:|---:|---:|---:|---:|
| state | 12/12 | 303.436 s | 24.932 s | 186,295 | 89 | 72.388 s |
| browse | 11/12 | 340.550 s | 24.856 s | 337,723 | 115 | 115.459 s |

Both reached the correct heading on QA8. Browse included a `note` describing
the mismatch between the requested 301 flow and the available link.
`parse_answer` requires exactly the expected fields plus URL. Neither
the heading nor the final URL proves the requested redirect status.
Keep the recorded failure; do not infer a browser capability gap from it.
On the 11 shared passes, state used 258.266 s / 79 calls and browse
307.862 s / 107 calls. Across all tasks each was faster six times. QA12
alone accounts for 33.661 s of the 37.114 s aggregate difference.

## What the agent had to do

Of 89 state calls, 24 were `state_eval` across 11 tasks. Ten immediately
followed single actions, two followed batches and four followed waits.
The expressions checked live values, selection, visibility, text, counts and
navigation. They are evidence of demand, not proof all these calls were avoidable.
Of 24 acknowledged single actions, 18 reported inconclusive effects.
All 18 acknowledged batch items were unverified; all 15 with a requested
value returned null `observed_value`. No call requested a delta.

Six errors: two missing values, unsupported batch operation, duplicate
batch action, missing eval state ID and ambiguous expand arguments.
Expose the **required input** beside each action and the constraints of
batching beside the batch schema. Measure rejected calls and follow-up
reads before changing defaults. Never infer intent from a site or task.

### Independent Chromium probe (#198)

Navigate to a data document with one labelled input, issue a one-item
`state_act_batch` filling `new`, then independently read the live value
via `state_eval` on the returned state. Same node throughout.

| Initial markup | Reported value | Verified | Live property |
|---|---|---|---|
| no value attribute | null | false | new |
| `value="old"` | old | false | new |
| `value="new" oninput="this.value='other'"` | new | **true** | other |

`verify_batch` checks an identity-bound projected value. Projection can use
the initial attribute; the snapshot parser ignores dynamic `inputValue`.
Fix the evidence source first. Prefer current browser properties already in
the capture, track provenance and protect sensitive values. Never promote
missing data or an initial default to verified. Include the observed change
and uncertainty in the action response, keeping dispatch independent. This
would give agents a reason to rely on the returned state before writing JS.

## Where time went

OpenCode event intervals, summed per cell using `timing_live_feedback.analyze`
on **all** attempts. Tool intervals are unioned within each cell. Timing and
usage were complete. Gaps and residuals include provider, streaming and
harness work; they do not measure model latency in isolation.

| Seconds | Tools | Between steps | Other in steps | Outside event span |
|---|---:|---:|---:|---:|
| state | 72.388 | 115.521 | 72.141 | 43.386 |
| browse | 115.459 | 153.239 | 23.088 | 48.764 |

State navigation accounted for 30.190 s of call durations, eval 14.284 s,
single + batch actions 18.631 s and waits 6.698 s. Only 23.9% of state
wall time fell inside tools. Even halving every tool duration would save
about 12% at fixed call pattern and unchanged residuals. Against the
[previous run](qa-state-first-2026-12-12.md), state took 29.686 s longer
and used 19 more calls; tool time increased just 1.589 s (previous event
union 70.799 s). OpenCode changed from 2.4.2 to 2.5.1. No causal inference.

### Separate release profile, no agent

After QA, instrumented `state_bench` in a disposable checkout of `8eb7b14`
with `Instant` around CDP receive, JSON decode, result clone, original
drop, typed parsing, adapter capture, builder accept including capture
clone, Flat projection and Decision cap-64 serialization. One navigation
each in order, same Chromium process. No network emulation.

```sh
cargo run --release --locked -p state-harness --example state_bench -- \
  https://example.org/ https://doc.rust-lang.org/1.85.0/std/vec/struct.Vec.html
```

Stock command gives aggregate stages. Raw instrumented response timings
in microseconds; receive includes browser work, event handling and transport.
Bytes are JSON message lengths. Rows are nested within capture.

| Page/attempt | Tree | Bytes | Through receive | Decode/check | Clone | Drop original | Typed parse |
|---|---|---:|---:|---:|---:|---:|---:|
| small/1 | DOM | 7948 | 5686 | 106 | 58 | 12 | 43 |
| small/1 | AX | 19444 | 8005 | 206 | 122 | 37 | 25 |
| small/2 | DOM | 7948 | 1780 | 91 | 26 | 15 | 70 |
| small/2 | AX | 19444 | 3666 | 287 | 120 | 59 | 48 |
| large/1 | DOM | 5098681 | 1674847 | 75631 | 26967 | 8659 | 63376 |
| large/1 | AX | 18944981 | 1661909 | 260514 | 784184 | 169002 | 113605 |

| Nodes | Issues | Adapter µs | Build µs | Total capture µs | Flat µs | Serialize µs |
|---:|---:|---:|---:|---:|---:|---:|
| 35 | 0 | 17712 + 7500 | 106 + 150 | 25627 | 133 | 5 |
| 36177 | 1 | 5094379 | 173504 | 5299618 | 129987 | 191 |

Flat and BP matched on both; one issue on the large page precludes a
completeness claim. In `cdp.rs::call_inner` the two large response clones
cost 811,151 µs (15.3% of capture). First try moving the validated result
out of its envelope. Check event ordering, protocol errors, null/missing
results and identical projection before claiming savings. That change
cannot remove the 3.337 s through receipt. Measure capture attempts per
action and settle first, then consider event-driven invalidation with full
fallback on gaps or epoch changes. Keep stored reads browser-free.

## Run contract

```sh
cargo build --locked -p state-harness
python3 benchmarks/runners/live_feedback.py run \
  --suite benchmarks/tasks/qa-combined-v1.json --out "$NEW_DIRECTORY"
```

Frozen debug binary, alternating arm order, real Chrome 155, DeepSeek
v4.1 Flash, OpenCode 2.5.1. `browse mcp` 0.3.1 with the same locally
allowlist-patched relay as before. Catalog preflight lists execute/status/tabs;
call counts use OpenCode's emitted tool events, not CDP request counts.
The paired browser profile was reused with storage/cache resets. Input
tokens exclude separately recorded cache reads. This is one engineering
sample, not a general speed guarantee. No hidden oracle data or raw tool
responses are included.
