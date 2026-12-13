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
