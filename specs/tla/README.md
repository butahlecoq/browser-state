# TLA+ protocol models

These models check the small protocols that protect working state and action
semantics. They do not verify the browser, the DOM, JavaScript, hit-testing,
network timing, or Rust code. Those remain covered by the real-browser scenario
gate and the live suites.

Run from the repository root:

```bash
mise install                 # installs Rust and the JDK
scripts/check-tla.sh
```

The script pins `tla2tools.jar` `v1.8.0`, verifies its SHA-256, runs TLC with
one worker, and rejects any baseline failure. It also runs mutant configs that
remove one guard each; a mutant that passes is a failure of the harness.

## Modules

### `SafeStop.tla`

Two ordered one-use permissions. A known invalidation can race preparation
before the send boundary. Sending spends the slot even if no reply arrives.
Only a matching acknowledgement and a separately verified effect advance.
Under weak fairness of work (including timeout outcomes), the grant stops
before a send, after a possible send, or after all checks. Mutants ignore
late invalidation, rearm a lost send, credit an unknown effect, or freeze
the pending state. See [the unbounded-length model](../paired/SafeStop.lean).

### `Selection.tla`

Two options with potentially equal values but distinct labels. `Grounded`
requires an observed option, explicit scalar, usable sample and surviving
owner for a verdict. `Exact` prohibits a different option's label.
`Verdict` distinguishes a match from a mismatch. Mutants trust the markup
default, accept a replacement control or pick the first equal value.

### `Content.tla`

One sampled block under a shared capture guard. `Positive` forbids reporting
unknown final text. `Identity` requires a surviving owner and a known
different prior sample for an edit. `Delivered` distinguishes first
observations from edits and unchanged text. Mutants treat a replacement as
the old owner or report an absent final sample.

### `Refs.tla`

A ref is valid only in the connection and document epoch that created it. A
document or connection change invalidates every earlier ref. Resolution never
crosses an epoch and never transfers a lookalike token to an older ref.

Model-checked invariants:

| Invariant | Meaning |
|---|---|
| `TypeOK` | Every variable stays in its declared domain. |
| `RefStaysInEpoch` | A resolved ref belongs to the current connection and document. |
| `StaleNeverResolves` | A ref from an older document has no resolution. |
| `NoLookalikeInheritance` | A resolution never transfers a different token to a ref. |

Liveness: `<>done` under weak fairness of `ResolveAny`. The no-progress mutant
sets `TerminalEnabled = FALSE` and must fail this property.

### `Dispatch.tla`

Dispatch and effect are separate axes. A lost response after a possible send is
`unknown` and terminal for that attempt; it is never blind-retried. A retry from
`not_sent` is allowed only after validation.

Model-checked invariants:

| Invariant | Meaning |
|---|---|
| `TypeOK` | Every variable stays in its declared domain. |
| `NoRetryAfterSend` | A `sent` dispatch never follows an `unknown` dispatch in one attempt. |
| `UnknownTerminal` | `unknown` is the last dispatch status in an attempt. |
| `EffectIndependent` | A satisfied effect may follow `sent`, `acknowledged` or `unknown`; it is not tied to acknowledgment. |
| `EffectOnlyAfterSend` | An effect is never reported before a send. |
| `NotSentMayRetryOnlyAfterValidation` | A `not_sent` retry never bypasses validation. |

Liveness: `<>done` under per-action weak fairness. The no-progress mutant sets
`EffectEnabled = FALSE` and must fail this property.

### `Omissions.tla`

Every captured fact is either delivered or has an omission reason. A query
result preserves the omission of every captured fact matching the query, even
when the fact was not delivered. Truncation is a property of a delivered fact
and never counts as an omission.

Model-checked invariants:

| Invariant | Meaning |
|---|---|
| `TypeOK` | Every variable stays in its declared domain. |
| `Accounting` | `delivered` is a subset of `captured`, and the omission domain is exactly `captured \ delivered`. |
| `NoSilentLoss` | `captured = delivered ∪ DOMAIN omitted`. |
| `FindPreservesOmission` | Every captured fact matching the query is either in `findDelivered` or has a find omission. |
| `TruncationVisible` | Every truncated fact was delivered. |
| `NoPhantom` | `findDelivered` never contains an uncaptured fact. |

Liveness: `<>done` under weak fairness of `Find`. The no-progress mutant sets
`TerminalEnabled = FALSE` and must fail this property.

### `Batch.tla`

Fields are processed in order. A normal failure is reported and the batch
continues. An unknown dispatch stops later fields; they are not attempted and
are never dispatched. A field is `filled` only when its observed value equals
the requested value. The aggregate is `complete` only when every field is
filled, and `unknown` wins over every other aggregate.

Model-checked invariants:

| Invariant | Meaning |
|---|---|
| `TypeOK` | Every variable stays in its declared domain. |
| `OneOutcomePerField` | Each field has exactly one status. |
| `ReportCoversFields` | A finished batch reports every field as filled, failed, unknown, or not attempted. |
| `FilledVerified` | A filled field's observed value equals the request. |
| `CompleteAllFilled` | `complete` implies every field is filled. |
| `UnknownStops` | No field after an unknown dispatch is filled or failed. |
| `NoRetryAfterUnknown` | An unknown field was attempted once. |

Liveness: `<>done` under weak fairness of `NextField` and `Finish`. The
no-progress mutant disables `Finish` and must fail this property.

### `Delta.tla`

A delta is valid only for the observation base it names and the same
document/connection epoch. A stale base or a changed epoch must produce an
explicit checkpoint, never an applied patch. Every removed fact is named in the
removal set, and a patch is not applied when it is larger than the full view.

Model-checked invariants:

| Invariant | Meaning |
|---|---|
| `TypeOK` | Every variable stays in its declared domain. |
| `ApplySound` | An applied delta materializes exactly the current state. |
| `StaleRejected` | A delta from a different base is never applied. |
| `NoCrossEpoch` | A delta built in another epoch is never applied. |
| `RemovalExplicit` | Every fact removed from the delta base is in `removals`. |
| `NoSilentDivergence` | An applied result is the current state, never a silent mismatch. |

Liveness: eventually apply or checkpoint **with a mismatched base or epoch**
under strong fairness of `Apply`. The baseline explores both mismatches.
Application reconstructs the result from base minus removals plus changes.
The no-progress mutant disables `Apply` and must fail this property.

### `Mirror.tla`

One full seed, a bounded generation/epoch race, and one refresh. A local
patch retains only directly witnessed leaf facts. Full fallback can itself
have missing coverage. `NoCrossEpoch`, `UnknownNotFresh`, `NoSilentOmission`,
`FallbackOnGap` and `PatchSound` check the result against independent live
facts. `Progress` requires a decision. A patch here is the internal scope
update, not authorization to deliver a partial page as a client delta.
The model assumes a reported gap or an independent witness; it does not
prove that CDP detects every mutation or that two CDP calls are atomic.

### `Domain.tla`

A native select carries its observed option domain. A successful selection is
a member of that domain. A miss leaves the value unchanged and reports the
observed domain, not a fabricated option. A stale domain is not offered as
current.

Model-checked invariants:

| Invariant | Meaning |
|---|---|
| `TypeOK` | Every variable stays in its declared domain. |
| `SuccessInDomain` | A selected value is in the current domain. |
| `MutationInDomain` | A control mutation sets a value from the domain. |
| `MissReportsDomain` | A miss offers the domain observed at its epoch. |
| `NoFabricatedOption` | Every offered option came from an observed domain. |
| `StaleNotOffered` | A miss's offer belongs to the current epoch. |

Liveness: `<>done` under weak fairness of `SelectAny`. The no-progress mutant
disables the terminal result and must fail this property.

### `Settle.tla`

A settle is sound only after a short quiet window in the current document. A
navigation invalidates the window. A timeout is not a settle. A settle runs at
most once per document and names the observed document; it never claims
application completeness.

Model-checked invariants:

| Invariant | Meaning |
|---|---|
| `TypeOK` | Every variable stays in its declared domain. |
| `SettleSound` | A settle implies a quiet window in the current document. |
| `NoCrossDoc` | A settled window and result belong to the current document. |
| `TimeoutNotSuccess` | A timeout is never a settle. |
| `OncePerDoc` | A document is settled at most once. |
| `NoGlobalReady` | A settle names one document, not a global ready flag. |

Liveness: `<>done` under strong fairness of `Timeout` and weak fairness of
`SampleAny`. The no-progress mutant disables both terminal actions and must fail
this property.

### `Eval.tla`

Explicit JavaScript evaluation is opt-in. The default world is isolated; a
main-world run is explicit and labelled. A timeout after a possible side effect
is unknown and is never blind-retried.

Model-checked invariants:

| Invariant | Meaning |
|---|---|
| `TypeOK` | Every variable stays in its declared domain. |
| `DefaultIsolated` | A no-request evaluation runs in the isolated world. |
| `WorldLabeled` | A result names the world it ran in. |
| `TimeoutUnknown` | A timeout is unknown, not a success dispatch. |
| `NoBlindRetry` | An unknown evaluation is not retried. |
| `ExplicitOnly` | No implicit evaluation path exists. |

Liveness: `<>done` under weak fairness of `EvalAny`. The no-progress mutant
must fail this property.

## Bounds and mutants

The bounds are deliberately small: two connections, two documents, three nodes,
two actions, three facts, three batch fields, three delta versions, three
select options, two documents, three settle ticks, two eval worlds, three eval
outcomes and a delivery budget of two. They are enough to reach
every guard boundary without making TLC slow. The models are protocol
abstractions; they do not claim that the real browser has only these values.

| Config | Expected result |
|---|---|
| `Refs.cfg` | Pass. |
| `RefsEpochMutant.cfg` (`EpochGuard = FALSE`) | `RefStaysInEpoch` or `StaleNeverResolves` violated. |
| `RefsLookalikeMutant.cfg` (`LookalikeGuard = FALSE`) | `NoLookalikeInheritance` violated. |
| `RefsNoProgress.cfg` (`TerminalEnabled = FALSE`) | `Liveness` violated. |
| `Dispatch.cfg` | Pass. |
| `DispatchRetryUnknownMutant.cfg` (`RetryGuard = FALSE`) | `NoRetryAfterSend` or `UnknownTerminal` violated. |
| `DispatchRetryUnvalidatedMutant.cfg` (`ValidationGuard = FALSE`) | `NotSentMayRetryOnlyAfterValidation` violated. |
| `DispatchNoProgress.cfg` (`EffectEnabled = FALSE`) | `Liveness` violated. |
| `Omissions.cfg` | Pass. |
| `OmissionsDropMutant.cfg` (`FindGuard = FALSE`) | `FindPreservesOmission` violated. |
| `OmissionsLossMutant.cfg` (`LossGuard = FALSE`) | `Accounting` or `NoSilentLoss` violated. |
| `OmissionsNoProgress.cfg` (`TerminalEnabled = FALSE`) | `Liveness` violated. |
| `Batch.cfg` | Pass. |
| `BatchUnknownContinuesMutant.cfg` (`StopGuard = FALSE`) | `UnknownStops` violated. |
| `BatchUnverifiedMutant.cfg` (`VerifyGuard = FALSE`) | `FilledVerified` violated. |
| `BatchNoProgress.cfg` (`FinishEnabled = FALSE`) | `Liveness` violated. |
| `Delta.cfg` | Pass. |
| `DeltaStaleMutant.cfg` (`StaleGuard = FALSE`) | `StaleRejected` violated. |
| `DeltaEpochMutant.cfg` (`EpochGuard = FALSE`) | `NoCrossEpoch` violated. |
| `DeltaRemovalMutant.cfg` (`RemovalGuard = FALSE`) | `RemovalExplicit` violated. |
| `DeltaNoProgress.cfg` (`ApplyEnabled = FALSE`) | `Liveness` violated. |
| `Mirror.cfg` | Pass. |
| `MirrorGapMutant.cfg` | `FallbackOnGap` violated. |
| `MirrorEpochMutant.cfg` | `NoCrossEpoch` violated. |
| `MirrorRemovalMutant.cfg` | `PatchSound` violated. |
| `Domain.cfg` | Pass. |
| `DomainSelectMutant.cfg` (`DomainGuard = FALSE`) | `SuccessInDomain` or `MutationInDomain` violated. |
| `DomainOfferMutant.cfg` (`OfferGuard = FALSE`) | `MissReportsDomain` violated. |
| `DomainStaleMutant.cfg` (`FreshGuard = FALSE`) | `StaleNotOffered` violated. |
| `DomainNoProgress.cfg` (`TerminalEnabled = FALSE`) | `Liveness` violated. |
| `Settle.cfg` | Pass. |
| `SettleUnsoundMutant.cfg` (`SoundGuard = FALSE`) | `SettleSound` violated. |
| `SettleCrossDocMutant.cfg` (`CrossDocGuard = FALSE`, no reset) | `NoCrossDoc` violated. |
| `SettleTwiceMutant.cfg` (`OnceGuard = FALSE`) | `OncePerDoc` violated. |
| `SettleNoProgress.cfg` (both terminal actions disabled) | `Liveness` violated. |
| `Eval.cfg` | Pass. |
| `EvalDefaultMutant.cfg` (`DefaultWorld = main`) | `DefaultIsolated` violated. |
| `EvalTimeoutMutant.cfg` (`TimeoutGuard = FALSE`) | `TimeoutUnknown` violated. |
| `EvalRetryMutant.cfg` (`RetryGuard = FALSE`) | `NoBlindRetry` violated. |
| `EvalImplicitMutant.cfg` (`ExplicitGuard = FALSE`) | `ExplicitOnly` violated. |
| `EvalNoProgress.cfg` (`TerminalEnabled = FALSE`) | `Liveness` violated. |

The guard constants are part of the model. A mutant config disables the guard
that the real implementation must keep; TLC must then find a counterexample.
This is the same idea as the Lean readiness checker's real-source mutants.

## Correspondence to code

| Model | Rust implementation | Runtime evidence |
|---|---|---|
| `Refs.tla` epoch and token guards | `crates/state-core/src/ids.rs` (`NodeRef` carries the document epoch); `crates/state-core/src/state.rs` (`node()` matches target, frame and document epoch); `crates/state-core/src/builder.rs` (rejects stale connection/document captures). | `crates/engine/src/action.rs` `live_click_aborts_changed_material_route_or_disabled_state_without_retry`; `crates/harness/tests/scenarios.rs`. |
| `Refs.tla` lookalike guard | `crates/engine/src/action.rs` material revalidation (`compare_material`, `current_material`) before dispatch. | `crates/engine/src/action.rs` material tests; scenario gate. |
| `Dispatch.tla` dispatch/effect axes | `crates/engine/src/action.rs` `DispatchStatus`, `EffectStatus`, and the possible-send branch that records `Unknown` / `Inconclusive`. | `crates/engine/src/action.rs` `lost_response_is_unknown_and_not_retried`; `crates/harness/tests/keyboard.rs`. |
| `Dispatch.tla` no blind retry | `crates/engine/src/action.rs` dispatch path: a possible send is journaled as unknown without re-preparation or redispatch. | `crates/engine/src/action.rs` retry/dedup tests; `crates/harness/tests/scenarios.rs`. |
| `Dispatch.tla` validation guard | `crates/engine/src/action.rs` `prepare_action`, `compare_material`, and the preparation loop. | Material-context tests and the scenario gate. |
| `Eval.tla` world, timeout and retry guards | `crates/adapter-api/src/lib.rs` (`EvalWorld`, `EvalOutcome`, `evaluate`); `crates/adapter-cdp/src/adapter.rs` (`Page.createIsolatedWorld`, `Runtime.evaluate`); `crates/harness/src/session.rs` (`eval`); `crates/harness/src/mcp.rs` (`state_eval`). | `crates/harness/tests/mcp.rs` world/value/timeout; `crates/harness/tests/scenarios.rs` isolation, mutation, exception, timeout. |
| `Settle.tla` quiet-window, cross-document and once guards | `crates/harness/src/session.rs` (`wait_for`, `WaitRequest`, `settled_epochs`); `crates/adapter-api/src/lib.rs` (`WaitPredicate::BoundedExpression`, `NetworkIdle`); `crates/adapter-cdp/src/adapter.rs` (bounded expression and network-idle waits). | `crates/harness/tests/mcp.rs` satisfied/timeout/settle-once cases; `crates/harness/tests/scenarios.rs` late-content wait, timeout and settle-once. |
| `Domain.tla` select-domain guards | `crates/state-core/src/projection.rs` (`SelectOption`, `FactValue::Options`, `select_options`); `crates/engine/src/action.rs` (`check_select_value`, `UnknownOption`); `crates/harness/src/mcp.rs` (`state_act` error). | `crates/state-core/src/projection.rs` `a_select_carries_its_observed_option_domain`; `crates/harness/tests/scenarios.rs` `selecting_an_absent_option_reports_the_domain_without_mutating`. |
| `Delta.tla` base, epoch and removal guards | `crates/harness/src/session.rs` (`delta_view`, `act_with_delta`, `observe_with_delta`, `EpochKey`); `crates/state-core/src/patch.rs` (`diff`, `Patch`); `crates/state-core/src/api.rs` (`Envelope.state_id`, `Envelope.observation_id`). | `crates/harness/tests/mcp.rs` delta patch, stale base, epoch change, removal and unknown-scope cases; `crates/state-core/src/patch.rs` verified apply tests. |
| `Batch.tla` per-field and aggregate outcomes | `crates/harness/src/session.rs` (`act_batch`, `batch_status`, `BatchItemResult`); `crates/harness/src/mcp.rs` (`state_act_batch`); `crates/engine/src/action.rs` (`prepare_action`, `execute_prepared`, dispatch/effect). | `crates/harness/src/session.rs` `batch_status_is_conservative`; `crates/harness/tests/mcp.rs` complete, partial, unknown-stop and duplicate-id cases. |
| `Omissions.tla` accounting and find preservation | `crates/state-core/src/bounded.rs` (`deliver_window`, `omitted_actions`); `crates/state-core/src/api.rs` (`Envelope`, `ReadPage.omitted`); `crates/harness/src/surface.rs` (`OmissionLedger`, `action_ledger`, `entity_ledger`); `crates/harness/src/session.rs` (`state_entities`). | `crates/harness/src/surface.rs` ledger tests; `crates/harness/tests/mcp.rs` query cap, no-match, cursor page and entity cap cases. |

The table is a review map, not a refinement proof. TLA+ checks the model; the
Rust tests check that the implementation's observable transitions match the
intended contract for the covered cases.

## Trust boundary

- Model-checked: ordering, epoch validity, terminality, omission accounting,
  per-field/batch accounting added by later modules, domain membership, settle
  soundness, and result/retry protocols.
- Runtime-tested: capture completeness, DOM/AX identity, hit-testing, input
  delivery, network quiet detection, wall-clock deadlines, JavaScript realms.
- Not checked here: that the Rust code refines the TLA+ model for all inputs.
  The README mapping and the scenario gate are the correspondence evidence.
