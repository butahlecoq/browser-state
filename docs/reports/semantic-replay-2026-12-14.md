# Live semantic playback: QA-ZH v1

[#140](https://github.com/butahlecoq/browser-state/issues/140), product
`b0c32ab`, full capture. This tests the recording path from a natural-language
task to a fresh managed Chromium session. It is not a paired Browse benchmark.

**No recording reached browser playback.** All three original pages matched,
but only two final agent answers passed. Both successful tasks failed the
replay preflight. This measures a gap in what can be recorded for replay,
not the reliability or speed of rebinding once playback starts.

## Results

| Task | Original agent | Retained page | Agent wall | Calls | Trace end | Semantic preflight |
|---|---|---|---:|---:|---|---|
| ZH1 | pass | match | 34.207 s | 10 | complete | unsupported material |
| ZH2 | pass | match | 64.400 s | 16 | unknown | non-replayable call |
| ZH3 | fail | match | 51.486 s | 10 | unknown | non-replayable call |

Three admitted tasks, 36 calls, 150.093 s original agent wall. The client
received 16 native tools in each task. The original calls included four
screenshots. **0/3** traces started playback; **0/2** agent passes yielded
a verified reproduced page. Conditional playback success is undefined
(zero starts). Preflight returned in 72/90/86 ms respectively, without
calling a model or starting Chromium. No replay page was collected; this
is missing evidence, not three observed page mismatches.

- **ZH1:** `state_navigate` returned 375 actions, partial coverage and
  140 repeated AX IDs. The first fill addressed action 369. The two
  post-action captures still reported duplicate IDs (5 then 1). No call
  had usable semantic intent. Even a complete call log does not establish
  a unique target. Two reads also used region IDs.
- **ZH2:** seq 12 read entity 146 successfully but lacked a unique recorded
  binding. Seq 13 combined `region` and `query` in `state_entities`, which
  requires exactly one selector. The agent corrected the call at seq 14
  and passed, but the error invalidated the entire recording. Seq 14 also
  lacked intent. The trace alone cannot distinguish all reasons for missing
  material. Both writes preceded this read error.
- **ZH3:** seq 3 used a region ID and seq 9 used `state_eval` to read
  code blocks. Arbitrary JS is not a certified read. The page held
  `jammy jammy-updates jammy-backports`; the answer gave `jammy`.
  This reproduces the [earlier answer failure](scroll-preparation-2026-12-13.md).
  It is distinct from the inability to replay that session.

Private evidence: `replay-zh-b0c32ab-v2`, Rust binary SHA-256
`3eb61e2a110b65e52f4b5106b3ea294182e311ba0244df61245427d0c4b486a5`.
An earlier instrumentation attempt `replay-zh-b0c32ab` ended at ZH1:
the model emitted text resembling a tool invocation but made zero calls
(8.423 s). The observer could not identify Chromium's rewritten command
line and no retained page was saved. Preserve this failed attempt separately;
it is not part of the three-task block. A local page verified the corrected
profile lookup before the block. The agent catalog is now logged at delivery.

## Next experiment

First record **why** each binding is unavailable. Test whether a rejected,
provably side-effect-free read can be represented as a recorded rejection
without skipping required evidence or replaying an unknown write. Then
measure targeted material lookup with explicit uniqueness and scope proof,
including repeated labels, changed regions and partial coverage. Keep
arbitrary eval blocked. Do not remove reads from these traces or infer
that a repeated sequence of writes alone would reproduce the task.

## Protocol

Use the three unchanged [QA-ZH tasks](../../benchmarks/tasks/qa-zh-v1.json)
on one live origin. Suite SHA-256
`cdb3db8d46320e56a4c8fafdb1615922ef97f0cfd37bcdd14d90930c2f8e207f`.
The original run uses `opencode-go/deepseek-v4.1-flash` with the ordinary
`bench` agent, `live_feedback.agent_task`, 420 seconds, 60 turns and one
million recorded tokens. The model sees the task, not the oracle. The client
receives the full native catalog, including tools that can block replay.

The operator uses a separate dedicated Chromium for live source admission.
Each recording and playback starts a fresh managed profile. A local stdio
launcher checks the frozen binary hash, forwards arguments and delays stdin
EOF for independent CDP extraction of the final page. The trace signature
binds the launcher, which pins the Rust binary. The agent's actual tool
names must agree with the trace in order. Only strings from original tool
inputs supply external replay bindings. No edits to traces or inferred
replacement steps. Neither the original answer nor expected values are
inputs to replay.

The original score requires both the exact structured answer and retained
page evidence. Playback does not produce a new model answer. Its strongest
reported outcome here requires matching **all** intents with zero model calls
and an independently matching page. A stopped prefix receives no credit,
even if its final page already matches. Unverified effects remain unverified.
The times include process startup and different evidence-collection overhead;
blocked preflight time is not playback latency.

```sh
cargo build --locked -p state-harness
python3 benchmarks/runners/replay_live.py --out "$PRIVATE_NEW_DIRECTORY"
python3 benchmarks/runners/replay_summary.py "$PRIVATE_NEW_DIRECTORY/summary.json"
```

Requires Linux `/proc`, Node, Chromium, a dedicated admission endpoint
(`--endpoint`, default `http://127.0.0.1:9223`) and configured OpenCode.
Keep output private: it contains the local key, original calls and evidence.

## Prior evidence, not replay scores

In the [previous QA-ZH run](scroll-preparation-2026-12-13.md), two of three
state sessions used `state_eval`; the other used region-scoped reads.
In the [21 matched QA v2 pairs](post-roadmap-qa-2026-12-13.md), 16 state
sessions used `state_eval`. Of the five without it, two had tool errors
and one used a region argument. That leaves at most two sessions passing
even this limited screen. These older events lack signed binding material;
none were converted into recordings or scored as actual replays.

## Capture diagnostic

Separate from the agent trials, opened each live root in managed Chromium
with `--trace-material` and inspected `state_navigate(compact=true)`,
`state_wait(settle=true,timeout_ms=5000,compact=true)` and
`state_observe(refresh=true)`. No task actions or model calls.

| Page | Actions at navigation → wait → refresh | Last coverage | Wait | Material at refresh |
|---|---|---|---|---|
| ZH1 | 33 → 375 → 375 | Partial | scope_unknown | absent |
| ZH2 | 157 → 157 → 157 | CompleteInScope | scope_stable | present |
| ZH3 | 159 → 159 → 159 | CompleteInScope | timeout | present |

ZH1 reported 140 repeated AX node IDs on both later captures. Partial
coverage and the 300-action ceiling independently exclude those inventories.
The early 33-action inventory was complete *in scope*, not a guarantee of
application readiness. Increasing the cap alone cannot repair missing
coverage. Conversely ZH3's timeout shows that material being present does
not prove a wait has succeeded. These are separate samples, not inferred
causes for any agent action.

## Follow-up: executable workflows

The original block above is frozen. A separate development block
`zh-workflow-629cefa` used all 16 tools. The signed log distinguishes
exploratory ledger reads from executable calls and reports unavailable
bindings. Original agent and page results were pass/pass (ZH1, 13 calls),
pass/pass (ZH2, 11 calls), fail/fail (ZH3, zero calls). All three initially
stopped at preflight. ZH1 included three rejected action requests; these
remain blockers. ZH2 carried an observation acknowledgment from another
session. ZH3 supplied no executable recording.

After switching workflow `state_observe` to a checkpoint, replayed **the
same signed ZH2 trace** in a fresh managed browser with independent source
admission before and after. All **7/7** executable calls matched, including
the checked predicate and two selections, with 0 model calls, no unverified
effects and matching retained fields. `omitted` identified ledger reads
4, 5, 10 and 11. Wall time was 8.511 s versus the original 40.229 s.
This is a single diagnostic replay, not an estimate of speedup or a
replacement for the blocked attempt. Action IDs did not change here;
the separate reordered Chromium fixture tests rebinding and fresh values.

### Checkpoint block (`zh-workflow-checkpoint`)

Same tasks, agent and limits, separately measured 14-tool discovery profile
without eval or tabs. Command: `python3 benchmarks/runners/replay_live.py
--mode workflow --catalog record-workflow --out "$PRIVATE_NEW_DIRECTORY"`.

| Task | Agent | Original page | Calls | Agent wall | Workflow |
|---|---|---|---:|---:|---|
| ZH1 | pass | match | 14 | 43.642 s | blocked: false predicate |
| ZH2 | pass | match | 6 | 20.708 s | 3/3 executable, page match, 5.021 s |
| ZH3 | fail | match | 15 | 49.220 s | blocked: unverified batch click |

1/3 grounded reproductions, 1/2 original passes reproduced, 0 model calls
on playback. ZH1 had a `False` composite predicate: a broad text search
still found the previous query. The frozen oracle does not grade that check,
but playback cannot ignore it. The host emitted completion events for a
screenshot and expansion in the opposite order to the MCP wire. Retained
the original session, verified the multiset of tool names and signed input
bindings for successful calls, then resumed at evaluation without another
model run. Only signed wire order drives playback.

ZH3's full suites string was correct this time; the traditional field was
a display label instead of the short value. The batch observed the requested
selection and `checked false -> true` but lacked an explicit click
postcondition. Keep this failure; the later typed transition contract
cannot be backfilled into the signature.
