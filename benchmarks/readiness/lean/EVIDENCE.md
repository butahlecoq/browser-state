# Verification evidence

The goal is a general page-settling indicator backed by real implementation checks. This change supplies a bounded JavaScript runtime check and Lean model theorems. It supplies no readiness performance measurement.

The source is prototype commit `8bfbb792b8cb200d3d237d68f35d48d4c4da0fc1`, cherry-picked into the dedicated worktree as `cc417b9`.

The reducer SHA-256 is `4f155089874a96fcd83f809c1a2391b68dde03a59089daccc6deb646f43f0854`.

The tools used were Lean 4.36.0, Node v26.8.2, and Python 3.14.8.

## Strict command

```text
$ python benchmarks/readiness/lean/run.py
artifacts /home/butahlecoq/.cache/opencode-tmp/opencode/readiness-lean-edi_tn0u
kernel proofs PASS
checked 237 cases, 705 actual-JS transitions, 2 settlements
ISSUE monotonic-call-time clock-backward/2
ISSUE monotonic-call-time deadline-revival/1
ISSUE deadline-terminal deadline-revival/1
ISSUE fresh-capture-fence stale-fence/2
checked 237 cases, 705 actual-JS transitions, 2 settlements
uncaught exception: 4 policy violations
```

Exit status was 1. `ISSUES.md` explains all three failing sequences. The four records include two properties violated by the same deadline-revival sequence.

## Audit command

```text
$ python benchmarks/readiness/lean/run.py --audit
artifacts /home/butahlecoq/.cache/opencode-tmp/opencode/readiness-lean-2hw0lmio
kernel proofs PASS
checked 237 cases, 705 actual-JS transitions, 2 settlements
ISSUE monotonic-call-time clock-backward/2
ISSUE monotonic-call-time deadline-revival/1
ISSUE deadline-terminal deadline-revival/1
ISSUE fresh-capture-fence stale-fence/2
checked 237 cases, 705 actual-JS transitions, 2 settlements
uncaught exception: 4 policy violations
checked-in counterexamples match actual module PASS
parser/envelope negative controls PASS (8); nonvacuity rejection PASS
real-source mutant route REJECTED
real-source mutant generation REJECTED
real-source mutant unavailable REJECTED
real-source mutant busy REJECTED
real-source mutant quiet REJECTED
real-source mutant gap REJECTED
real-source mutant capture REJECTED
real-source mutant capture-order REJECTED
real-source mutant deadline REJECTED
real-source mutant deadline-drift REJECTED
real-source mutant reset REJECTED
real-source mutant loss REJECTED
real-source mutant progress REJECTED
restored actual source PASS; audit PASS with 3 retained original-code findings
```

Exit status was 0. This means the audit reproduced the findings and verified its controls. It does not mean the strict policy passed. Full original, mutated, malformed, no-success, and restored traces and logs remain in the printed directory.

## Other checks

`node --test benchmarks/readiness/readiness.test.mjs` exited 0 with the following summary.

```text
tests 12
suites 0
pass 12
fail 0
cancelled 0
skipped 0
todo 0
```

`cargo clippy --workspace --all-targets -- -D warnings` exited 0.

```text
Finished `dev` profile [unoptimized + debuginfo] target(s) in 15.55s
```

`cargo fmt --all --check` exited 0 with no output.

`cargo test --workspace` also exited 0. All executed test binaries passed. One provider test and four explicitly ignored live tests were skipped.

Running the workspace test command was a scope mistake. Some nonignored integration tests launched local Chromium despite the task's no-browser-runs constraint. This was reported to the parent. Those results are ordinary repository checks, not readiness or performance evidence. The verifier command itself launches no browser.

`git diff -- benchmarks/readiness/reducer.mjs` produced no output. No reducer correction, Rust change, push, or global configuration edit is part of this change.
