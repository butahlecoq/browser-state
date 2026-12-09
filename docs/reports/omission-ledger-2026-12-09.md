# Omission accounting through query and entity reads

Issue: #96 (S6.66). Implementation commit: `a7efd89`.

## What changed

Every compact action read (`state_observe`, `state_expand`) and every entity
read (`state_entities`) now returns an `OmissionLedger` alongside the existing
`omissions` view:

- `unit`, `scope`, `captured`, `delivered`, `omitted`, `remaining`;
- `entries` with `kind`, stable key, reason, fetch path, count, and query
  relevance;
- `truncated` entries for delivered values whose text was clipped;
- `matched_omitted` for query-relevant omissions;
- `status`: `complete`, `no_match`, `not_delivered`, `scope_unknown`, or
  `budget_too_small`.

`captured = delivered + omitted` for the ledger unit. Truncation is a subset of
delivered values and never counts as an omission. Cursor pages are page-local:
a later page counts only its own window and reports `remaining`.

`BoundedObservation` now carries the page `offset`, so the ledger can count a
cursor page without treating earlier pages as omitted.

## Query and entity behavior

- A capped action query reports every matching action left out of the page in
  `ledger.matched_omitted`, with `state_expand query=<text> cap=<larger>` as the
  fetch path.
- A query with no action match reports `no_match` instead of an empty success.
- A capped entity query reports omitted entity ids in `ledger.matched_omitted`,
  with the entity list fetch path.
- An entity query keeps fact omissions and truncations in the ledger, with
  `state_read entity_id=<id>` as the fetch path.
- Partial coverage or unknown freshness returns `scope_unknown`, even when the
  query matched nothing. Unknown is not rendered as an empty page.

## Runtime evidence

`cargo test --workspace` passes. The new MCP cases are:

- `expand_query_reports_cap_omissions_in_the_ledger`
- `expand_query_with_no_match_is_not_an_empty_success`
- `unknown_scope_is_not_an_empty_query_success`
- `expand_cursor_page_ledger_counts_only_that_page`
- `entity_query_reports_cap_omissions_in_the_ledger`
- `entity_query_keeps_truncation_in_the_ledger`

Unit tests in `crates/harness/src/surface.rs` check the count invariant, a
cursor page, fact omissions, and truncation. The real-browser scenario gate
still passes unchanged.

## TLA+ model

`specs/tla/Omissions.tla` checks:

- `Accounting`: `delivered ⊆ captured` and the omission domain is exactly
  `captured \ delivered`.
- `NoSilentLoss`: `captured = delivered ∪ DOMAIN omitted`.
- `FindPreservesOmission`: every captured fact matching the query is either in
  `findDelivered` or has a find omission.
- `TruncationVisible`: every truncated fact was delivered.
- `NoPhantom`: `findDelivered` never contains an uncaptured fact.
- `Liveness`: `<>done` under weak fairness of `Find`.

Baseline `Omissions.cfg`: 131 states generated, 14 distinct. Mutants:

- `OmissionsDropMutant` (`FindGuard = FALSE`) → `FindPreservesOmission`
  violated.
- `OmissionsLossMutant` (`LossGuard = FALSE`) → `Accounting` violated.
- `OmissionsNoProgress` (`TerminalEnabled = FALSE`) → `Liveness` violated.

`scripts/check-tla.sh` now reports 3 baselines and 9 mutants rejected.

## CI

Run `48243985887` (commit `a7efd89`) is green: `test`, `tla`, and `scenarios`.

## Limits

- The ledger covers action and entity reads. `state_read` keeps its existing
  `omitted_facts` and `truncated_facts` lists; it does not add a second ledger.
- `state_expand` remains action-oriented. A query that matches only text with no
  action returns `no_match` plus a `state_entities` hint; the entity read
  carries the fact omission ledger.
- The TLA+ model checks accounting and find preservation, not text clipping,
  capture completeness, or token budgets.
- Budget errors remain explicit `BUDGET_TOO_SMALL` errors rather than an empty
  page; the ledger variant is reserved for a caller that wraps an error.
