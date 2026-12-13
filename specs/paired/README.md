# Paired QA: what survives a change in task mix?

Run `python3 specs/paired/check.py` from the repository root with `lean`
on PATH (elan reads the local `lean-toolchain`; no Mathlib). CI also runs
`python3 -m unittest discover -s specs/paired`.

The inputs are the public [v1](../../docs/reports/qa-cursors-2026-12-13.json)
and [v2](../../docs/reports/agent-experience-2026-12-13.json) reports.
`check.py` pins their hashes, checks suite identity, complete usage and one
scored pair per task, then emits numeric and boolean literals. For v1 it
uses the publisher's `costs` to classify raw tool names and sum input,
output and reasoning tokens (no cache reads). These conversions and the
original measurements and verdicts are trusted inputs. Lean checks the
arithmetic from cells, not browser behavior or the correctness of the oracle.
The suites overlap; they are neither pooled nor independent replications.

## Result

`Observations.lean.in` verifies totals in order: strict passes, wall ms,
recorded tokens, calls, tool errors, evals, follow-up reads. State preserved
every browse pass (12 vs 11 in v1, 21 vs 21 in v2). All scored failures
still contribute costs. V2 state used fewer calls but had **5 vs 4 errors**.
QA14 used three fewer calls and 12,410 fewer tokens yet took 2,849 ms longer.

Give each task an integer weight from 1 through `k`, identical for both
arms. This reuses the measured costs; it does not simulate fresh attempts.
Let `G` sum positive browse minus state differences and `L` sum the reverse
where state cost more. The exact test for strictly lower cost under **every**
allowed mix is `G > k × L` (`robust_iff`). The worst mix gives weight `k`
to all state losses and 1 elsewhere. A tie is enough to break the guarantee.

| Suite | Metric | G | L | State wins | Largest guaranteed k |
|---|---|---:|---:|---:|---:|
| v1 | ms | 63,581 | 26,467 | 6/12 | 2 |
| v2 | ms | 143,515 | 52,198 | 18/24 | 2 |
| v1 | tokens | 146,308 | 0 | 12/12 | unbounded |
| v2 | tokens | 240,137 | 7,996 | 22/24 | 30 |
| v1 | calls | 30 | 4 | 8/12 | 7 |
| v2 | calls | 49 | 28 | 18/24 | 1 |

Thus a 2× mix preserves the time and token advantage in both samples,
even though at 2× the v2 call advantage can disappear. With 3× weight
on time losses, state instead takes 15,820 ms more in v1 and 13,079 ms
more in v2. These bounds do not cover dropping tasks, new sites, noise
or changes in agent strategy.

## Testing a candidate

`screen xs k` checks that no baseline pass disappears and both wall and
tokens win for every allowed mix (`screen_correct`, `k ≥ 1`). For a new
comparison put the reference in `browse` and the candidate in `state`.
Keep the same tasks and independent evidence checks. This is a conservative
experiment filter, not a release rule. `lost_pass` rules out compensating
a lost success with any amount of savings.

For a fixed trace, `charge` adds overhead per state call. For example, append
`#eval screen (charge v2 100 500) 2` to `Observations.lean.in` and rerun.
The checked 2× boundaries are 76 ms and 1,397 tokens per call in v1,
127 ms and 768 tokens in v2. Charging both limits passes; one extra unit
of either fails even with zero overhead on the other axis. This assumes
unchanged calls and outcomes, not a measured cost per call.

For a change that reduces gross loss by `saved` but consumes `spent` of
gross gain, `repair_iff` gives the new test `G + k × saved > k × L + spent`.
At 3× in v2 with unchanged gains, reducing gross time loss by **4,360 ms**
is necessary and sufficient (`target_v2`). Saving time beyond parity on
a task adds to gain rather than continuing to reduce loss. A useful next
experiment is to measure whether avoiding redundant reads on slow traces
can reach that target without adding cost elsewhere. Recompute both sides
from fresh pairs: a read count alone cannot establish time saved.

## Endpoint sensitivity

`Endpoint.lean.in` uses elapsed time already paid and **additional** costs.
It does not replay traffic. V1 includes timing in its report. The [v2
supplement](../../docs/reports/qa-steps-2026-12-13.json) can be regenerated
with `python3 benchmarks/runners/qa_steps.py --source PRIVATE_RUN --out FILE`.
It rechecks the frozen matrix, paired step markers, usage, tool counts and
disjoint timing intervals. Only counts and times leave the private run.
All scored cells are included. Lean checks the following totals.

| Suite / arm | Steps | Input | Output | Reasoning | Cache read | Tool ms | Gap ms | Other within ms | Outside ms |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| v1 state | 101 | 186295 | 8823 | 6347 | 668800 | 72388 | 115521 | 72141 | 43386 |
| v1 browse | 125 | 337723 | 8355 | 1695 | 1487744 | 115459 | 153239 | 23088 | 48764 |
| v2 state | 235 | 466327 | 21298 | 11514 | 2279808 | 161087 | 288218 | 151172 | 122602 |
| v2 browse | 264 | 709658 | 19084 | 2538 | 3214976 | 250587 | 370085 | 50496 | 143228 |

Tool time is interval union, gaps are between steps, other within is the
rest of the event span, outside is wall minus span. None isolates provider
time. A step is one recorded `step_finish`, not a provider request receipt.
Multiple tool calls may share a step; retries may be invisible.

Assume unchanged traces, no overlap of added costs, and equal incremental
delay `d` seconds per step. Browse minus state becomes `37.114 + 24d` s
in v1 and `91.317 + 29d` s in v2. The relative saving grows exactly when
the fraction of steps saved exceeds the original fraction of time saved
(`share_grows`). That holds for v1 but not v2. For every nonnegative
whole-microsecond delay v2 saves between 10.98% and 11.22%. QA15 flips
against state above 1.826 s per step.

For asymmetric token throughput, use incremental microseconds per step
`D` and per reported input/output/reasoning/cache-read token `I,O,R,C`.
`endpoint_v2` proves state wins exactly when
`2214 O + 8976 R < 91317000 + 29 D + 243331 I + 935168 C`.
These are sensitivity coefficients, not measured prices. Set a coefficient
to zero when its channel is unchanged or already included in another.
Provider retries, different decisions, timeouts or changed task completion
require new paired observations.

**Candidate:** v2 has 41 state steps consisting of one read immediately
after an action step (17 evals), versus 59 for browse (27 evals). These
are trace counts, not proven redundancies. Cutting the step-dependent
component by 20% relative to browse requires at least 24 fewer state steps
(`step_target`). Inspect whether post-action evidence can answer a later
read without loss of freshness or coverage. If a candidate avoids `n`
steps but adds net baseline overhead `H`, it wins against the old state
arm iff `H < n × d` (`fewer_steps`). Check completion independently.
