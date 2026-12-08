# Prototype gate evidence

The goal is faster correct observations through general state evidence.
This gate is inconclusive on performance and live usefulness. It verifies
only the isolated JavaScript prototype and controlled browser regressions.
There was no product integration, public-site scoring, model-agent run, push,
or Lean claim.

## Executed gate

Commands ran in the dedicated `readiness-prototype` worktree. Initial host load
was 0.49 with 8 logical cores. Chromium was owned on a random port. All retained
final trials used the same frozen policy and final capture profile.
Single fixture trials do not meet the repetition or profiling requirements
for an acquisition-speed decision.

* `node --test benchmarks/readiness/readiness.test.mjs` passed 12 tests.
* `runner.mjs smoke --method all --cases stable` produced five correct-ready
  results, one per method.
* `runner.mjs smoke --method survey` ran all eleven fixtures.
* `runner.mjs smoke --method snapshot` ran the same eleven fixtures.
* `verify-smoke.mjs` verified all 27 trials and replayed the actual candidate
  reducer transitions. It checked the native-only property changes, CSS-only
  hidden-state changes, busy evidence, route reset, capture correspondence,
  permanently disabled state and the retained late-timer false-ready cases.
* `cargo test --workspace`, `cargo clippy --workspace --all-targets -- -D warnings`
  and `cargo fmt --all --check` exited zero. Rust checks are unchanged-product
  regression checks, not readiness implementation verification.
* `git diff --check` exited zero. No owned Chromium process remained after runs.

Full CLI examples and the tested budgets are in `README.md`.

| Fixture | Survey | Repeated snapshot |
|---|---|---|
| Stable plus permanent disabled | correct-ready | correct-ready |
| Busy then clear | correct-ready | correct-ready |
| Property-only value, checked and selected | correct-ready | correct-ready |
| CSS-only hidden-state change | correct-ready | correct-ready |
| Decorative CSS animation | correct-ready | correct-ready |
| Continuous semantic churn | deadline | deadline |
| Future timer | false-ready | false-ready |
| Same-document route reset | correct-ready | correct-ready |
| Child frame | unavailable | unavailable |
| Open shadow root | unavailable | unavailable |
| Identical DOM replacement | correct-ready | correct-ready |

Both future-timer consumer samples failed while the horizon samples passed.
They are measured task-usefulness failures and never credited as speed wins.
The historical quiet claim is narrower than future task readiness.

## Retained local artifacts

All paths below are under
`/home/butahlecoq/.cache/opencode-tmp/opencode/`.

* `readiness-prototype-reviewed-methods/` retains the five-method stable smoke.
* `readiness-prototype-reviewed-survey/` retains the eleven survey regressions.
* `readiness-prototype-reviewed-snapshot/` retains the eleven snapshot regressions.
* Each directory has a source-hashed manifest, raw wire hash, `raw/` evidence,
  and `curated/summary.json`. Captures are experimental DOMSnapshot/AX/native
  records, not canonical Rust state.
* `readiness-prototype-cargo-test.log`, `readiness-prototype-clippy.log` and
  `readiness-prototype-fmt.log` retain repository check output.

Earlier failed runs were retained, not overwritten.
`readiness-prototype-smoke-1/` exposed the empty CDP string-index decoding bug.
The fix uses CDP's actual `-1` empty-string representation and has a unit test.
`readiness-prototype-survey-negatives-1/` exposed an evaluator bug that called
an input-only body empty despite a correct native value. Body existence and
field correctness are now independent checks. It also exposed a legitimate
route change inside an acquisition bracket. That bracket now resets credit
instead of being relabeled with the newer route.
`readiness-prototype-snapshot-negatives-1/` exposed inconsistent-capture handling.
Known capture races now clear credit and retry observation within the same
deadline. Unsupported shadow coverage remains unavailable, never a capture win.

## Remaining gates

Parent review is required before broader measurement. Neither mechanism is
promoted. Open-shadow and child-frame collection, CPU/RSS attribution, continuous
oracle calibration, source admission, five alternating live repetitions,
release-matched Rust capture comparisons, interactive task admission and a Lean
certificate checker remain unimplemented or unrun. There is no general
task-readiness, continuity-of-all-properties, atomic-capture or latency claim.
