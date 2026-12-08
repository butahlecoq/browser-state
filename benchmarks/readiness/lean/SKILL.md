---
name: verify-readiness-runtime
description: Recheck bounded actual-JavaScript readiness transitions and Lean invariants when changing benchmarks/readiness/reducer.mjs or its runtime verifier.
---

# Verify the readiness prototype

The verified source is `benchmarks/readiness/reducer.mjs`, specifically `initial`, `step`, the candidate guard, and the capture fence. Read `README.md` and `ISSUES.md` beside this file first.

The sync commit is `8bfbb792b8cb200d3d237d68f35d48d4c4da0fc1`. This worktree cherry-picked it as `cc417b9`. Do not advance the sync commit merely because Lean compiles.

Run from the repository root.

```bash
python benchmarks/readiness/lean/run.py
python benchmarks/readiness/lean/run.py --audit
```

The first command checks the strict requested policy and currently fails on three retained input sequences. The audit checks source correspondence, successful settlements, real-module mutants, parser/envelope negative controls, and restored source. An audit pass is not a strict policy pass.

The runner uses the existing Lean 4.36.0 binary at `$HOME/.elan/toolchains/leanprover--lean4---v4.36.0/bin/lean`. It writes artifacts only in `$HOME/.cache/opencode-tmp/opencode`. Do not install tools, edit global configuration, run a browser, or mutate the original source for this check.

After an intended contract change, inspect every mapped guard and field in the README. Update the independent Lean model deliberately, not merely to erase an unexpected failure. Replay the old counterexamples. A changed actual outcome with an unchanged model is a correspondence failure. A strict property failure with passing correspondence is a behavior finding. Preserve both until their causes are understood.

Require at least one successful actual-JavaScript settlement. Require every source mutant to be rejected after reexecution of its new cache module. Require the original module to reproduce its baseline. Do not accept fabricated traces, a duplicate JavaScript reducer in a test helper, only model mutations, or a stale Node process as evidence.

The finite domain is 237 traces and 705 transitions. Lean's universal results concern only its explicit model definitions. Neither result proves all JavaScript inputs, the Rust product, event acquisition, application completion, or performance.

Before moving the sync commit, run both commands, read their saved output, inspect the source diff and mapping, and record the precise bounds and remaining findings. Use `/maintain-formal-verification-skill` when a change has moved the code beyond the recorded correspondence.
