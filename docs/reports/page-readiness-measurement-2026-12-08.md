# Readiness: measured impact on speed and quality

Tracked in #93/#94. Date 2026-12-08. Follow-up to
[page-readiness-2026-12-08.md](page-readiness-2026-12-08.md).

This measures the current prototype against baselines on the six admitted real
sources. It is one balanced block of three repetitions, not a five-block
statistical comparison. It reports what changed and what did not.

## Setup

- Methods: `load`, `http-idle0-500ms`, `survey` (semantic), `work-survey`
  (semantic + observed-work obligations + incremental sampling).
- Six live sources (Python, MDN, Ensembl, PostgreSQL, Rust, Wikipedia),
  three repetitions each, one isolated Chromium per trial, common navigation
  `t0`, gate 12 s, audit 0.9 s, baseline scan cap 900 ms, AX collection off.
- Independent oracle reads at signal and at audit; it never uses the candidate
  signal or `readyState` as truth.
- Raw: `measure-4methods.json` (this file's data) and `measure-ws-recheck.json`
  (work-survey re-run with the proportional capture budget).

## Results (18 trials per method)

| Method | Signalled | Correct at signal | **False-ready** | Unavailable | Deadline/unresolved | Transport-invalid | Median signal |
|---|---:|---:|---:|---:|---:|---:|---:|
| `load` | 15 | 15 | 0 | 12 | 0 | 0 | 1,344 ms |
| `http-idle0-500ms` | 15 | 15 | 0 | 12 | 0 | 0 | 1,763 ms |
| `survey` (semantic) | 5 | 3 | **2** | 3 | 6 | 4 | 964 ms |
| `work-survey` | 3 | 3 | **0** | 3 | 3 | 9 | 1,040 ms |

A trial can be both signalled and unavailable: the signal fired, then the capture
fence did not corroborate it.

### Quality

The one quality signal that does not depend on the unfinished captured-artifact
oracle is **false-ready**: the method signalled while the independent oracle said
the required content was not yet correct.

- Semantic `survey` produced **2 false-ready** results on live pages (LF4
  PostgreSQL twice). That is the exact failure mode the work-obligation change
  targets.
- `work-survey` produced **0 false-ready** in this block, and all 3 of its
  signals were correct at signal time.
- `load` and `http-idle0-500ms` also show 0 false-ready here, but these are
  mostly static reference pages; the controlled fetch test already showed both
  are false-ready when data is still in flight. The live block is not evidence
  that they are safe in general.

So on the available quality metric, the change is in the right direction:
**false-readies went from 2 to 0**. It is a small sample; two is not a rate.

### Speed

- Per-sample cost fell from 73–576 ms to **0–6 ms** by removing the full DOM
  traversal from every sample (measured separately in
  `scan-incremental.json`).
- When a method does signal, `work-survey` median is **1,040 ms**, below
  `load` (1,344 ms) and `http-idle0-500ms` (1,763 ms). Semantic `survey` is
  marginally faster at 964 ms.
- End-to-end task latency is **not** improved, because availability is poor:
  `work-survey` signalled in only 3 of 18 trials.

### Why availability is poor (measured, not guessed)

1. **MDN has an open shadow root.** Every method fails with
   `snapshot-shadow-coverage`; DOMSnapshot capture cannot see inside it.
2. **Capture correspondence races on dynamic pages.** `load` and `http-idle`
   signal correctly but then fail correspondence because the page mutates during
   DOMSnapshot (12 unavailable each).
3. **Large pages overran the capture budget.** Under the original 200 ms guard,
   `work-survey` threw `command-deadline` in 9 trials. Those cells are
   **transport-invalid, not product failures**. The guard is now proportional to
   the gate (`25 %` of the budget, capped at 1.5 s) so this becomes an explicit
   `capture-budget`/`unresolved` outcome; the re-run checks the effect.
4. **Semantic settling starves on churn.** Python docs keep mutating, so
   `survey` never completes a quiet window and hits `deadline` with correct
   content on screen. Conservative mutation invalidation is the cost of not
   guessing.

## Correction: the earlier cause was wrong

The first version of this report blamed "churn starvation" of the settling
window. A direct diagnostic disproved that: sampling each page for three seconds
after load produced **zero** material resets on all six sources. The candidate
window was reached quickly; the failure was downstream.

Replaying the retained transitions and capture artifacts showed four concrete
evaluator defects, all now fixed:

1. **Mixed revision counters.** A cheap sample and a full capture scan updated
   the same `material` counter by different rules, so the fence compared
   unrelated numbers and rejected every attempt. Both paths now apply one rule.
2. **`maxGap` compared against the whole capture.** The freshness bound was
   measured from the candidate to the closing sample, so any capture longer than
   250 ms could never settle. The bound is now split: candidate-to-capture and
   capture-to-closing, each within `maxGap`. Capture length is unbounded.
3. **Unsound native equality.** DOMSnapshot node indices do not align with the
   live light-tree indices on pages with open shadow roots or selects, so
   index-based native comparison failed on correct pages. It is now advisory
   evidence; the gate uses gap-, key-, material-, activity- and
   generation-equality, which do not depend on index alignment.
4. **Artifact write inside the capture interval.** Writing the multi-megabyte
   snapshot JSON between capture and closing scan widened the closing gap by
   hundreds of milliseconds. Artifacts are now flushed after the trial.

## Measured result after those fixes

Same setup, two repetitions per cell (12 trials per method):

| Method | Signalled | Correct | **False-ready** | Unavailable | Deadline | Transport-invalid | Median signal |
|---|---:|---:|---:|---:|---:|---:|---:|
| `load` | 10 | 10 | 0 | 2 | 0 | 0 | 1,024 ms |
| `http-idle0-500ms` | 10 | 10 | 0 | 2 | 0 | 0 | 1,723 ms |
| `survey` (semantic) | 10 | 9 | **1** | 2 | 0 | 0 | 2,215 ms |
| `work-survey` | 8 | 8 | **0** | 2 | 0 | 2 | 2,394 ms |

Compared with the pre-fix block, availability recovered: no cell now ends in
`deadline`, and `survey`/`work-survey` signal in 8–10 of 12 instead of 3–5. The
two `unavailable` cells per method are the same source (MDN, open shadow root).
The two `work-survey` invalid cells are LF6 (Wikipedia, 15k nodes): a capture
still overran its reserved budget under load, which is the next thing to bound.

Quality: `survey` still produces a false-ready (LF4); `work-survey` produces
none and every signalled result was correct at signal time.

Speed: `work-survey` is **slower** than both baselines here (median 2,394 ms vs
1,024 and 1,723). It waits for observed work to close and for a quiet interval,
so on these static pages it pays for correctness it does not need. That is the
honest trade: 0 false-ready instead of 1–2, at roughly 0.7–1.4 s of extra
latency. It is not a speed win, and a page with no outstanding work still costs
the quiet interval.

## Next, in order

1. Reduce non-semantic churn sensitivity: scope the material window to rendered
   semantic content (text, structure, control state of visible nodes) so a
   moving decoration or background console line stops resetting the window. This
   is now the top blocker because it is what turns 9 of 18 trials into
   `deadline`/`capture-budget` with correct content already on screen.
2. Give capture correspondence an explicit `stale` outcome instead of treating a
   mutation during capture as a hard failure, and bound DOMSnapshot on large
   pages so it cannot overrun the gate.
3. Support open-shadow DOMSnapshot collection or exclude those sources explicitly
   from the comparison rather than scoring them `unavailable`.
4. Re-run five balanced blocks once 1–3 land, and only then report a latency
   claim with a failure table beside it.

## Limits

- Three repetitions, one block, one machine, headless Chromium; no confidence
  interval is claimed.
- `work-survey` transport-invalids reflect the pre-fix 200 ms guard; the
  proportional-budget re-run is the cleaner availability figure.
- One source (MDN) is unobservable for every method, so the achievable ceiling on
  this inventory is five of six.
- Captured-artifact correctness and interactive/hydration tasks remain
  unmeasured.
