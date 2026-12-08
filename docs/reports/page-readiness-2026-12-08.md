# Page readiness: prototype, verified reducer, and the live limit

Tracked in #93 with evaluation evidence in #94. Date 2026-12-08.
Experimental JavaScript prototype under `benchmarks/readiness/`. Not integrated
into `crates/`. **No performance improvement is claimed.**
The honest result is a verified decision core, a corrected acquisition premise,
and a measured reason the current sampler cannot be fast on real pages yet.

## Goal and what "ready" is allowed to mean

A fast, general sign that a page has settled enough to observe, without fixed
sleeps or site rules. No finite observer can prove that arbitrary JavaScript
will never change the page again. The prototype therefore only claims:
declared semantic evidence stayed equal over a recorded interval in identified
documents, with no positive busy evidence and no observed outstanding work
through the capture fence.

That is a historical, scoped claim. It is not application completeness,
handler readiness, or permission to replay an action.

## What was built

- `reducer.mjs`: the actual pure decision unit, with a candidate witness that is
  not itself a delivered result.
- `collector.mjs`: exact semantic material (structure, text, semantic attributes,
  native value/checked/disabled/selected/readOnly/inert, computed hidden state)
  with a MutationObserver revision and explicit coverage gaps.
- `work-ledger.mjs` / `work-reducer.mjs`: a bounded outstanding-work ledger
  (requests, redirects, terminals, channels, parser completion, inverse
  revisions, visibility-affecting animation keyframes) armed before navigation.
- `runner.mjs`: owned Chromium, persistent CDP events, absolute command
  deadlines, common navigation time zero, five methods, fenced captures, and an
  independent later outcome read.
- `oracle.mjs` plus evaluator fixes: visibility-correct extraction, fail-closed
  admission, transport isolation, and no credit for a later live answer when the
  retained capture was wrong.
- `lean/`: a Lean 4.36 runtime checker that replays real JavaScript transitions
  and kernel-checks the transition model.

## What is proven

### The semantic-quiet premise was wrong, and the fix is measured

Two independent designs shared the premise "stable material plus no busy marker
means done". A controlled page that starts a `fetch` during parsing and returns
at 850 ms refuted it:

| Method | Signal | Immediate consumer outcome |
|---|---:|---|
| guarded survey | 381 ms | **false-ready** |
| repeated snapshot | 338 ms | **false-ready** |
| `load` | 37 ms | **false-ready** |
| `http-idle0-500ms` | 1,383 ms | correct |

Adding observed-work obligations fixes that case without a longer sleep:

| Case | Old semantic survey | Work-obligation variant |
|---|---|---|
| pending fetch (850 ms) | 381 ms, false-ready | **1,213 ms, settled after debt closed** |
| CSS opacity reveal (1,000 ms) | 639 ms, false-ready | **1,319 ms, settled after reveal** |
| decorative transform animation | — | **340 ms, settled (animation does not block)** |
| useful long-poll / EventSource / slow image | — | `stable-but-pending` (deliberately conservative) |
| future timer (no request, no marker) | false-ready | false-ready, 327 ms (unavoidable limit) |

So the mechanism now refuses a known in-flight fetch and a known visibility
animation while staying fast when only decorative motion runs. That is the
correctness win, and it is real.

### The reducer has verified invariants, and the checker caught real bugs

The Lean runtime checker replays the actual JavaScript reducer. Its first run
found three genuine defects:

1. call time could move backward because only `sample.end` was checked;
2. a `deadline` result was not terminal and could be revived;
3. the closing capture fence bypassed the `maxGap` freshness rule.

They are fixed minimally (`lastNow` high-water mark, terminal deadline, fence
freshness). The strict checker now passes 240 cases and 715 transitions with two
constructive settlements, and rejects 17 real-source mutants, including removed
monotonic ordering, deadline terminality, and fence freshness. This is model
proof plus bounded runtime correspondence, not an all-Rust or browser proof.

### The evaluator is now fail-closed

Independent review found that a wrong retained capture could be credited from a
later correct live read. It now reports `capture-unverified` instead of `correct`
when captured task facts are not checked. A separate captured-artifact oracle is
started but has one browser disagreement, so it is **not wired in** and all
positive results stay `capture-unverified`.

## What is measured and not achieved: live speed

A live pilot over the six admitted real sources shows the prototype is dominated
by `unavailable`, not by fast correct results. Under the frozen 40 ms scan cap:

| Task | Result |
|---|---|
| LF3 Ensembl (small directory) | all methods settle, 1,079–1,344 ms |
| LF1 Python docs | `unavailable` (scan cap) |
| LF2 MDN | `unavailable` (open shadow root unsupported) |
| LF4 PostgreSQL | mixed, including one genuine `false-ready` at 933 ms |
| LF5 Rust (35k nodes) | `unavailable` (scan cap) |
| LF6 Wikipedia (15k nodes) | `unavailable` (scan cap) |

The measured cause is the per-sample cost of a full DOM traversal:

| Source | Nodes | Full scan |
|---|---:|---:|
| LF1 Python | 1,380 | 73 ms |
| LF4 PostgreSQL | 3,556 | 112 ms |
| LF2 MDN | 3,120 | 191 ms |
| LF6 Wikipedia | 15,162 | 359 ms |
| LF5 Rust | 35,023 | 546 ms |

Two consequences, both measured, neither fixable by tuning:

1. **A full traversal per sample cannot hold a 50 ms cadence.** On the large
   pages one sample already costs 0.36–0.55 s. The sampler must become
   incremental: cheap revision counters between samples, full traversal only at
   the capture fence.
2. **Strict pre/post capture correspondence fails on dynamic pages.** Raising the
   scan cap to 700 ms still produced `deadline`/`capture-correspondence-race` on
   LF1, because the two scans around capture never match on a page that updates.

The 40 ms cap was a fixture default and is simply mis-calibrated for real pages.
Changing it is a new variant, not a pass; the caps are recorded with any result.

## Honest verdict

- **Correctness direction:** the work-obligation variant is the first mechanism
  that refuses a known in-flight fetch and a known visibility animation without
  penalizing decorative motion. Keep it as the base.
- **Verification:** the reducer is now checked against real execution, and the
  checker is proven able to fail. That is the feedback loop the user asked for.
- **Performance:** not improved. On real pages the prototype returns
  `unavailable` far too often and cannot be called fast or reliable. Reporting a
  win from the Ensembl directory alone would be cherry-picking.

## Incremental sampling: the measured fix

The follow-up step removed the per-sample full traversal. The first scan after
navigation builds the exact baseline once; later samples drain the
MutationObserver and read live form-control state. Measured on the same six live
sources:

| Source | Full baseline | Incremental sample (median) |
|---|---:|---:|
| LF1 Python | 53 ms | 1 ms |
| LF2 MDN | 107 ms | 1 ms |
| LF3 Ensembl | 5 ms | 0 ms |
| LF4 PostgreSQL | 80 ms | 1 ms |
| LF6 Wikipedia | 317 ms | 4 ms |
| LF5 Rust | 576 ms | 6 ms |

That is roughly a 100× reduction in per-sample cost on the large pages, which is
what makes a 50 ms cadence viable at all. A budget-truncated baseline no longer
enables incremental equality: `primed` stays false and the next scan retries the
full traversal, so a partial tree is never compared as though it were complete.
This is a cost and correctness change, not yet a task-level latency result.

Two integration defects found while running the above are also fixed: a sample
that arrives before `DOMContentLoaded` is now a `pending` parser-wait state
rather than a terminal `unavailable`, and the work ledger's first sample no
longer kills the wait.

With incremental sampling and a 900 ms baseline cap the live picture improves but
is still not a win. LF3 (Ensembl) settles under `work-survey` at 928–1,209 ms.
LF5 (Rust, 35k nodes) now reaches a fenced capture under `http-idle0-500ms` at
1,175 ms, where it previously failed outright. But four of six sources still hit
a capture-stage `command-deadline` or `capture-correspondence-race`: on large or
constantly-updating pages the DOMSnapshot/AX capture, not sampling, is now the
limiter. So the next bottleneck is the capture path, not the dwell loop.

Verdict for this step: the stay-not-ready core is correct and verified, the
per-sample cost is fixed and measured, and end-to-end live latency is **still not
demonstrated**. No speed claim is made.

## Next step (specific, not speculative)

## Reproduce

```sh
node --test benchmarks/readiness/readiness.test.mjs \
  benchmarks/readiness/work.test.mjs \
  benchmarks/readiness/reducer-invariants.test.mjs
node benchmarks/readiness/work-smoke.mjs NEW_DIR
python3 benchmarks/readiness/lean/run.py --audit
```

Measured artifacts (local, git-ignored):
`~/.cache/opencode-tmp/opencode/readiness-scan-cost-2/scan-cost.json`,
`readiness-live-pilot-1/summary.json`,
`readiness-live-variant-caps700/summary.json`,
`readiness-pending-fetch-1796695862608/summary.json`,
`readiness-opacity-1796696438519/summary.json`.

## Limits

- Prototype is JavaScript, not Rust; no product integration.
- Lean proves a transition model plus bounded real-JS correspondence, not all
  Rust, CDP completeness, or application readiness.
- Live pilot is 2–3 repetitions, not the frozen five-block matrix, and includes
  failures. It is directional only.
- Captured-artifact task correctness is unverified, so `capture-unverified` is
  not a pass.
- Closed shadow roots, canvas, media, AX-only semantics, child frames and future
  timers are excluded or unknown.
- No interactive (hydration) task was admitted; static references cannot stand in
  for that.
