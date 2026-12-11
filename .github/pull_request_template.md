## Summary

<!-- What changed and why, in 1–3 sentences. -->

## Contract

<!-- The invariant, API, or spec clause this touches. Link the issue. -->

Closes #

## Verification

- [ ] `cargo fmt --all --check`
- [ ] `cargo clippy --workspace --all-targets -- -D warnings`
- [ ] `cargo test --workspace`
- [ ] `cargo test -p state-harness --test scenarios` (real browser)
- [ ] `scripts/check-tla.sh` when protocol state changed

## Negative / incomplete case

<!-- What can now fail, be unknown, be stale, or be omitted? How is it tested? -->

## Notes for the reviewer

<!-- Deliberately unsupported cases, follow-ups, or benchmark evidence. -->
