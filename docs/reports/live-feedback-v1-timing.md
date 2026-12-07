# Where the live baseline latency differs

Tracked in #94. Deterministic replay of existing first-valid attempts; **no new
model or website attempts**. Only the five tasks both arms passed are compared.

## Result

State is 16.059 seconds slower in this sample: 89.515 versus 73.456 seconds.
The difference is not primarily “more calls” or measured startup overhead:
both have 19 recorded tool calls; state has 23 completed agent steps and browse
24. Tool macros still make logical browser action counts incomparable.

| Disjoint recorded intervals, summed across five tasks | State, s | Browse, s | State minus browse, s |
|---|---:|---:|---:|
| Recorded tool execution, interval union | 25.868 | 20.432 | **+5.436** |
| Between a step finish and the next step start | 25.008 | 23.591 | +1.417 |
| Within event span/steps, outside tool intervals | 16.087 | 5.776 | **+10.311** |
| Outside first/last recorded event span | 22.552 | 23.657 | −1.105 |
| **Total agent wall** | **89.515** | **73.456** | **+16.059** |

Tool timings include browser/server/transport/harness work, not just product
CPU. Residual times are **not directly measured model latency**: they can include
provider generation, buffering, scheduling and harness processing. The outer
interval includes time before the first event and after the last; these traces
cannot separate process startup from first-model-response delay or shutdown.

All 38 terminal tool calls have valid start/end timing. Overlapping tool calls
are counted once in the main breakdown. Missing timing would be flagged as
incomplete, not treated as zero browser work and reassigned to the model.

## The difference is concentrated

| Task | Extra wall for state, s | Observed distinction |
|---|---:|---|
| LF1 Python | +6.344 | State takes six steps versus five, expands and queries definitions, emits more explanatory text |
| LF2 MDN | +1.998 | State takes six steps versus five, expands and reads again to confirm status |
| LF3 Ensembl | **−2.247** | State takes four steps versus seven; fewer agent round trips |
| LF4 PostgreSQL | +1.673 | Three steps each; state uses two full navigation/capture calls |
| LF6 Wikipedia | **+8.291** | State navigation/capture is much slower; four steps each |

LF1/LF2 account for 8.295 seconds of the 10.311-second within-step residual
difference. Their recorded text includes additional confirmations and
prose-prefixed JSON. This is evidence of a different agent trajectory, not proof
that changing a prompt would remove the latency or preserve accuracy.

### Input-token savings do not imply less serial generation

| Shared successes | State | Browse |
|---|---:|---:|
| Input tokens excluding cache-read | 68,777 | 83,057 |
| Output tokens | 1,758 | 1,866 |
| Reasoning tokens | **1,324** | **346** |
| Output + reasoning | **3,082** | **2,212** |
| Recorded input + output + reasoning | 71,859 | 85,269 |

The total non-cache count is 16% lower, but generated output+reasoning is **39%
higher**, driven by 3.8× the recorded reasoning tokens. On Python/MDN alone,
state records 1,974 generated tokens versus 769. These counts are consistent
with longer generation-related residuals; they do not measure throughput or
prove causation. Provider caching and processing rates are not inferred.

### The browser-side hotspot is Wikipedia

The recorded `state_navigate` takes **8.444 seconds**, versus **1.519 seconds**
for browse's navigation call. State's three read intervals cover 0.528 seconds
(0.744 seconds summed individually; some overlap); browse's two evals cover
1.586 seconds. Thus Wikipedia alone adds 5.867 seconds
to the tool-time difference; other tasks partly offset it.

The two navigation tools do not do identical work.
`BrowserSession::navigate_state` (`crates/harness/src/session.rs`) navigates,
waits, then calls `observe_state`: capture plus semantic projection/read context.
The current timings do **not** distinguish network/load wait from capture,
projection or serialization. Calling the entire 8.444 seconds “slow projection”
or extrapolating one navigation to a general throughput regression is unjustified.

## Next measurements, not speculative fixes

1. Instrument navigation wait, capture, projection and response serialization
   separately on unrelated large pages, without model calls. First fix the
   separately confirmed LF5 process panic; do not hide it in timing results.
2. Examine whether generic delivery makes LF1/LF2 require extra confirmations.
   Any change must preserve source grounding and work on unrelated tasks.
3. Keep the existing baseline and repeat separately labeled paired series before
   claiming a latency win. No site branches or task-specific prompt tuning.

The immediate diagnosis is therefore **two hotspots**: the large-page
navigation/capture path and generation-related agent trajectory on Python/MDN.
It is not a blanket 22% slowdown of the Rust engine, nor an established
model-vs-product causal split.

## Reproduce

```sh
python3 benchmarks/runners/timing_live_feedback.py \
  --source benchmarks/results/live-feedback-private-v1-recovery \
  --out /home/butahlecoq/.cache/opencode-tmp/opencode/timing-new.json
python3 -m unittest discover -s benchmarks/runners -p 'test_timing_live_feedback.py'
```

Public timing-only records and raw-event SHA-256 receipts:
`benchmarks/results/live-feedback-v1-timing/summary.json`.
No event payloads, page text, model transcripts, cookies or new agent outcomes
are published by this replay.
