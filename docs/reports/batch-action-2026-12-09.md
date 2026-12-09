# Ordered batch actions with per-field outcomes

Issue: #97 (S6.67). Implementation commit: `114d5c4`.

## What changed

Added the `state_act_batch` MCP tool. It accepts one `state_id` and up to 32
ordered items; each item has `action_id` plus optional `operation`, `value`,
`key`, and `code`.

Each item is prepared and material-validated independently. A normal failure is
reported for that item and the batch continues. A possible send with an unknown
outcome stops the batch; later items are `not_attempted` and are never
dispatched. The result carries:

- `status`: `complete`, `partial`, `failed`, or `unknown`;
- per item: `attempted`, `dispatch`, `effect`, `observed_value`, `verified`,
  `error`, and `detail`;
- a final `next` observation, or `capture_error` when the capture failed.

`complete` requires every item to be verified. `unknown` wins over every other
aggregate. The single-action `state_act` path and its journal are unchanged.

## Verification

- `cargo test --workspace` passes.
- Unit test `batch_status_is_conservative` checks complete/partial/failed/unknown
  aggregation.
- MCP cases:
  - `batch_fills_two_fields_and_verifies_the_result`
  - `batch_reports_partial_when_one_field_does_not_take`
  - `batch_stops_after_an_unknown_dispatch`
  - `batch_rejects_a_stale_field_before_dispatch`
  - `batch_rejects_a_repeated_action_id_before_dispatch`
  - `batch_does_not_verify_when_the_final_capture_fails`
- Real-browser scenario `batch_fills_two_fields_reaches_the_page` fills a number
  field and selects an option through one batch call, then checks the page
  title.

## TLA+ model

`specs/tla/Batch.tla` checks:

- `OneOutcomePerField`: each field has exactly one status.
- `ReportCoversFields`: a finished batch reports every field.
- `FilledVerified`: a filled field's observed value equals the request.
- `CompleteAllFilled`: `complete` implies every field is filled.
- `UnknownStops`: no field after an unknown dispatch is filled or failed.
- `NoRetryAfterUnknown`: an unknown field was attempted once.
- `Liveness`: `<>done` under weak fairness.

Baseline `Batch.cfg`: 316 states generated, 205 distinct. Mutants:

- `BatchUnknownContinuesMutant` (`StopGuard = FALSE`) → `UnknownStops`.
- `BatchUnverifiedMutant` (`VerifyGuard = FALSE`) → `FilledVerified`.
- `BatchNoProgress` (`FinishEnabled = FALSE`) → `Liveness`.

`scripts/check-tla.sh` now reports 4 baselines and 12 mutants rejected.

## CI

Run `48247380571` (commit `114d5c4`) is green: `test`, `tla`, and `scenarios`.

## Limits

- Batch items use action ids from the supplied state. A navigation or a
  structural change can make later ids stale; those items fail validation and
  are not dispatched.
- There is no rollback: already dispatched items keep their outcomes.
- A batch never blind-retries an unknown send.
- The final capture verifies values only when the action id is still
  addressable and the capture exposes a `value` fact. The live CDP capture does
  not expose the JavaScript `value` property for every input, so a real-browser
  batch can be conservative (`failed`) even when every dispatch was
  acknowledged. The mock test uses a capture that exposes the final values to
  prove the `complete` path.
- `state_act_batch` is capped at 32 items; larger batches must be split.
- The TLA+ model checks the protocol, not DOM input semantics, validation
  rules, or navigation.
