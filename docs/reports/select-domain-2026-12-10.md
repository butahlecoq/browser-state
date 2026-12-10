# Native select domains on a miss

Issue: #99 (S6.69). Implementation commit: `b14cba0`.

## What changed

The projection now captures a native `<select>`'s observed options as an
`options` fact. Each option carries `value`, `label`, `disabled`, and `selected`;
the list is bounded at 128 entries and survives the decision fact set.

Action preparation validates a select value against that domain before
dispatch:

- a present, enabled value is accepted;
- an absent value is rejected with `UnknownOption`, which names the observed
  options;
- a disabled option is rejected the same way;
- the control is not mutated on a miss.

Custom comboboxes keep the click-observe-click path. They are not given a
fabricated native domain.

## Evidence

`cargo test --workspace` passes. New coverage:

- `crates/state-core/src/projection.rs`
  `a_select_carries_its_observed_option_domain` checks values, labels, and the
  disabled flag.
- `crates/harness/tests/scenarios.rs`
  `selecting_an_absent_option_reports_the_domain_without_mutating` runs in a
  real browser, tries an absent value and a disabled option, checks the error
  names the observed options, and checks the page title did not change.

## TLA+ model

`specs/tla/Domain.tla` checks:

- `SuccessInDomain`: a selected value is in the current domain.
- `MutationInDomain`: a control mutation sets a value from the domain.
- `MissReportsDomain`: a miss offers the domain observed at its epoch.
- `NoFabricatedOption`: every offered option came from an observed domain.
- `StaleNotOffered`: a miss's offer belongs to the current epoch.
- `Liveness`: `<>done` under weak fairness of `SelectAny`.

Baseline `Domain.cfg`: 111 states generated, 22 distinct. Mutants:

- `DomainSelectMutant` (`DomainGuard = FALSE`) → `SuccessInDomain`.
- `DomainOfferMutant` (`OfferGuard = FALSE`) → `MissReportsDomain`.
- `DomainStaleMutant` (`FreshGuard = FALSE`) → `StaleNotOffered`.
- `DomainNoProgress` (`TerminalEnabled = FALSE`) → `Liveness`.

`scripts/check-tla.sh` now reports 6 baselines and 20 mutants rejected.

## CI

Run `48471981760` (commit `b14cba0`) is green: `test`, `tla`, and `scenarios`.

## Limits

- The domain is native `<select>` only. ARIA listboxes and custom comboboxes
  remain click-observe-click.
- The domain is as fresh as the captured state. A stale `state_id` is rejected
  before action preparation, so an old domain cannot be used on a new state.
- Option lists are capped at 128; a larger list is truncated at capture and is
  not silently expanded.
- The model checks domain membership and offer freshness, not browser select
  semantics, disabled computation, or dynamic option loading.
