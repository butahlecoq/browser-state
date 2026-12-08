# Runtime Lean verification

The goal is a general page-settling indicator with evidence that rejects real implementation changes. This verifier checks the actual JavaScript prototype. It does not verify Rust, browser collection, or application readiness.

Run from the repository root.

```bash
python3 benchmarks/readiness/lean/run.py
python3 benchmarks/readiness/lean/run.py --audit
```

Both commands must exit zero with strict policy checks and actual settlements. The audit additionally requires parser rejection, real-source mutant rejection, and an unchanged restored baseline. It does not expect historical violations in corrected source.

## Reducer contract

Every nonterminal operation validates safe-integer call time against retained `lastNow`, not only the last sample's `end`. Accepted call times advance this high-water mark, including ticks, loss, resets, rejected evidence, and fences. Backward or invalid call time returns `unavailable`, clears the quiet window, and cannot lower the mark.

A delivered `deadline` is terminal and takes precedence over subsequent call validation. Otherwise clock validation precedes deadline equality, and expiry precedes all evidence or success branches. This makes the backward-call and terminal obligations disjoint rather than requiring an expired backward call to return both `unavailable` and `deadline`. The deadline value never changes.

A closing fence must satisfy `closing.start - last.end <= maxGap`, just like an ordinary sample. Equality is accepted. A longer capture gap clears quiet credit rather than reviving an old interval. All identity, coverage, busy, capture-match, and capture-order guards remain required. `settled` is not absorbing.

## Trust boundary and bounds

`emit.mjs` imports `initial` and `step` from `benchmarks/readiness/reducer.mjs`. It does not duplicate their implementation. Every execution starts a new Node process. For mutations it imports a newly written cache copy of the real module.

`Check.lean` independently recomputes each transition and compares every normalized state and decision field, including the witness. The normalizer retains policy, deadline, sequence, sample interval, call time and its high-water mark, route key, collector generation, material/activity counters, coverage, busy status, window endpoints/count, outcome, reason, and capture-fence fields. Absent sample fields become explicit sentinels. Missing booleans are not false evidence.

The current trace schema is **v2**, adding required state field `lastNow`. The reducer's standalone CLI envelope remains v1; that is a different, unnormalized schema. The checker rejects v1 normalized traces. Every current run prints the source SHA-256 and confirms it against the actual module bytes.

The runtime domain has 240 traces and 715 transitions. It includes all 216 length-three sequences over six events at times 1, 4, and 7. The events are an idle complete sample, a changed route, a changed generation, busy evidence, unknown coverage, and loss. There are also 24 named boundary traces covering quiet/gap boundaries, material/activity changes, unavailable evidence, busy rejection, loss/reset, sequence reuse, capture overlap/mismatch, deadline equality, backward calls, deadline revival, a long capture gap, `Number.MAX_SAFE_INTEGER`, closing-gap equality/excess, and repeated backward calls below the high-water mark. The principal policy has `quiet = 2`, `maxGap = 3`, and `deadline = 20`. These are logical integer units, not performance measurements.

All exercised numeric inputs are safe JavaScript integers. The Lean model uses mathematical integers. This finite check does not establish JavaScript-number correspondence outside the exercised arithmetic. The normalizer is not a general parser for arbitrary JavaScript values. Nonintegers, `NaN`, infinity, invalid policy initialization, hostile getters, and prototype manipulation are outside the Lean runtime domain. The JavaScript regressions additionally check invalid call time after terminal expiry.

The JSON checker rejects malformed or truncated JSON, invalid typed fields, missing/extra cases, missing rows, reordered case IDs, broken state chains, old schema versions, and a run without any settlement. Case and row counts are fixed in the checker. Source hashes are reproducibility checks, not cryptographic trace authentication. A party able to rewrite the driver and traces is outside the trust boundary.

## Kernel-checked properties

The installed tool is Lean 4.36.0. No Mathlib, Lake project, browser, installation, or global configuration change is needed.

| Declaration | What the kernel checks | Actual source correspondence |
| --- | --- | --- |
| `eligible_has_samples` | Eligibility requires at least two samples. | `step` candidate count guard. |
| `eligible_positive_elapsed` | Positive quiet policy and eligibility imply a strictly positive elapsed interval. | Candidate elapsed-quiet guard and witness arithmetic. |
| `sampleResult_candidate_sound` | The accepted-sample branch emits a candidate only with an eligible retained window. | `step` sample window and candidate branches. |
| `model_preserves_deadline` | Every model transition preserves the deadline. | State cloning and all `step` branches. |
| `model_deadline_expires` | A clock-ordered call at/after the deadline produces `deadline`. | Clock and deadline guards. |
| `model_deadline_terminal` | Every call after a delivered deadline returns deadline. | Leading terminal guard. |
| `model_rejects_backward_call` | A nonterminal backward call returns unavailable, clears history, and retains the call high-water mark. | Clock-order branch. |
| `model_preserves_call_high_water` | No transition lowers the call high-water mark. | Terminal/clock guards and `lastNow` assignment. |
| `model_reset_clears_window` | A pre-deadline, ordered explicit reset of a nonterminal operation clears history. | Reset branch. |
| `sampleResult_identity_reset` | Changed route/generation/material/activity identity starts a singleton window. | Sample equality and window construction. |
| `model_conditional_sample_progress` | An ordered idle available matching sample with fresh gap, sufficient count, and elapsed quiet before deadline produces a candidate in a nonterminal operation. | Full sample branch. |
| `fence_has_capture_order` | A valid fence places capture and closing sample after the last quiet sample. | Fence interval guards. |
| `fence_requires_available_idle` | A valid fence requires known idle evidence and capture matching. | Fence evidence guards. |
| `fence_is_route_bound` | A valid fence matches the route and generation of the last sample. | Fence identity comparison. |
| `fence_is_fresh` | A valid fence's closing sample respects `maxGap`. | Closing-gap guard. |

These are universal theorems about their stated Lean definitions, not an unbounded refinement proof of JavaScript. Runtime correspondence connects the model to actual JavaScript only for the listed traces. Two successful traces reach `settled` through two samples and a real fence, including gap equality. They prevent an always-pending implementation from passing.

The 17 real-source negative controls remove or alter route, generation, unavailable, busy, elapsed-quiet, max-gap, capture-match, capture-order, expiry, fixed-deadline, reset, loss, progress, monotonic-call, retained high-water, terminal-deadline, and fence-freshness behavior. Each must fail actual-JavaScript correspondence. The original source is never edited. Nine parser/envelope controls and a separate no-settlement control must also fail.

## Historical findings

`ISSUES.md`, `counterexamples.json`, and `EVIDENCE.md` remain unchanged historical records for prototype commit `8bfbb792b8cb200d3d237d68f35d48d4c4da0fc1`. Their source SHA-256 is `4f155089874a96fcd83f809c1a2391b68dde03a59089daccc6deb646f43f0854`. They describe the original schema v1 and its four strict-policy violations, not the corrected source.

Replay the original source, model, emitter, and audit directly from integration commit `3366971` in an isolated cache directory.

```bash
python3 benchmarks/readiness/lean/run.py --legacy
```

The legacy audit requires those original findings and exact checked-in counterexamples. Its exit zero acknowledges historical failures, not a strict policy pass. It never substitutes its model or results for the current verifier.

## Maintaining correspondence

The corrected reducer follows regression commit `f0d9073`. Its verified source SHA-256 is `302fc1d02bc88fd3ed2a889e9ca8a0ee167cadae969e4bf10ec6e941b3718e63`. The prior `SKILL.md` describes the historical v1 workflow; use the current commands, bounds, and mapping above for v2.

After an intended contract change, inspect every mapped guard and field above. Update the independent Lean model deliberately, not merely to erase an unexpected failure. Replay the historical counterexamples separately. An unexpected changed actual outcome with an unchanged model is a correspondence failure. A strict property failure with passing correspondence is a behavior finding. Preserve both until their causes are understood.

Model the Domain kept operation call time separate from sample acquisition time. Fix Root Causes put terminal and clock validation at the operation boundary and freshness at the closing fence. Prove It Works required real-module execution, source mutation, constructive settlements, and historical replay.

No latency, throughput, speedup, live-browser result, hash-collision guarantee, arbitrary page semantics, or canonical capture-health guarantee is claimed. A route key is compared as an opaque string. The collector must bind its connection, target, frame, and document epochs correctly. That mapping is not verified here.
