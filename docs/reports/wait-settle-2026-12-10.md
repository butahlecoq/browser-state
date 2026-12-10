# Explicit waits and a bounded document settle

Issue: #100 (S6.70). Implementation commit: `de6b756`.

## What changed

Added the `state_wait` MCP tool:

- text appears or disappears;
- URL contains or matches a regular expression;
- optional bounded settle.

Condition waits use `WaitPredicate::BoundedExpression`, so the caller's timeout
is the adapter deadline. A timeout is returned as `timeout`, never success.

The CDP adapter now enables the Network domain and tracks pending requests per
target. Settle first waits for the pending request count to stay at zero for
120 ms, then captures twice 120 ms apart and requires the same document epoch
and the same full-view records. It runs at most once per document, returns
`scope_stable` with the observed document, and does not claim application
completeness. A navigation during settle returns `navigation`.

## Evidence

`cargo test --workspace` passes. New MCP cases:

- `state_wait_reports_satisfied_and_timeout`
- `state_wait_settles_once_per_document`
- `state_wait_requires_a_condition_or_settle`

The real-browser scenario
`explicit_wait_finds_late_content_and_settles_once` waits for delayed content,
checks a 100 ms timeout, settles once, and gets `already_settled` on the second
settle request.

## TLA+ model

`specs/tla/Settle.tla` checks:

- `SettleSound`: a settle implies a quiet window in the current document.
- `NoCrossDoc`: a settled window and result belong to the current document.
- `TimeoutNotSuccess`: a timeout is never a settle.
- `OncePerDoc`: a document is settled at most once.
- `NoGlobalReady`: a settle names one document.
- `Liveness`: `<>done` under fairness.

Baseline `Settle.cfg`: 20,970 states generated, 8,894 distinct. Mutants:

- `SettleUnsoundMutant` (`SoundGuard = FALSE`) → `SettleSound`.
- `SettleCrossDocMutant` (`CrossDocGuard = FALSE`, no reset) → `NoCrossDoc`.
- `SettleTwiceMutant` (`OnceGuard = FALSE`) → `OncePerDoc`.
- `SettleNoProgress` (both terminal actions disabled) → `Liveness`.

`scripts/check-tla.sh` now reports 7 baselines and 24 mutants rejected.

## CI

Run `48474087015` (commit `de6b756`) is green: `test`, `tla`, and `scenarios`.

## Limits

- Conditions are text and URL only. Role+name filtering is not a separate
  argument; visible text covers the common case.
- Network idle is based on CDP Network request events. Service workers,
  WebSockets, and non-network timers are not a settle obligation.
- The DOM check compares the full-view records, not application state or server
  completion.
- Settle is per document epoch and per session. A navigation starts a new
  document; the old epoch is not reused.
- The settle deadline is 1 s and the quiet window is 120 ms; these are protocol
  defaults, not a claim that every page is ready.
