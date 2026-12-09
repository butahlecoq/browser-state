# TLA+ harness for ref epochs and dispatch/effect

Issue: #95 (S6.65). Commit: `42e06c6`.

## What landed

- `specs/tla/Refs.tla` + `Refs.cfg`: connection/document epochs, node refs,
  lookalike tokens.
- `specs/tla/Dispatch.tla` + `Dispatch.cfg`: dispatch/effect axes, unknown
  terminality, validation-gated retry.
- Six mutant configs: epoch guard, lookalike guard, retry-after-unknown,
  retry-without-validation, and two no-progress liveness cases.
- `scripts/check-tla.sh`: pinned `tla2tools.jar` `v1.8.0`, SHA-256
  `28db9aefb82351b746c3d87cfab58a9c82ae704ebcc9ee7544b79e68462d6f1b`,
  one-worker TLC, baseline pass and mutant rejection.
- `tla` CI job with Temurin 21 and a cache keyed by the jar checksum.
- `specs/tla/README.md` maps each invariant to Rust code and runtime evidence.

## Local verification

Command:

```bash
scripts/check-tla.sh
```

Result:

```text
TLC v1.8.0: tla2tools.jar checksum verified
PASS baseline Refs.cfg
PASS baseline Dispatch.cfg
PASS mutant RefsEpochMutant.cfg: Error: Invariant RefStaysInEpoch is violated.
PASS mutant RefsLookalikeMutant.cfg: Error: Invariant NoLookalikeInheritance is violated.
PASS mutant RefsNoProgress.cfg: Error: Temporal property Liveness was violated.
PASS mutant DispatchRetryUnknownMutant.cfg: Error: Invariant NoRetryAfterSend is violated.
PASS mutant DispatchRetryUnvalidatedMutant.cfg: Error: Invariant NotSentMayRetryOnlyAfterValidation is violated.
PASS mutant DispatchNoProgress.cfg: Error: Temporal property Liveness was violated.
TLA+ checks passed: 2 baselines, 6 mutants rejected
```

Baseline state spaces:

- `Refs.cfg`: 2,297 states generated, 287 distinct, depth 8.
- `Dispatch.cfg`: 5,369 states generated, 1,924 distinct, depth 10.

## CI

Run `48241205050` (commit `42e06c6`) is green. The `tla` job completed in 20 s;
`test` and `scenarios` also passed. The job installs Java 21, restores the
checksum-keyed jar cache, and runs the same script.

## What is model-checked

`Refs.tla`:

- `RefStaysInEpoch`: a resolved ref belongs to the current connection and
  document.
- `StaleNeverResolves`: a ref from an older document has no resolution.
- `NoLookalikeInheritance`: resolution never transfers a different token.

`Dispatch.tla`:

- `NoRetryAfterSend`: no `sent` after `unknown` in one attempt.
- `UnknownTerminal`: `unknown` is the last dispatch status.
- `EffectIndependent`: a satisfied effect may follow `sent`, `acknowledged` or
  `unknown`.
- `EffectOnlyAfterSend`: an effect is never reported before a send.
- `NotSentMayRetryOnlyAfterValidation`: a `not_sent` retry does not bypass
  validation.

Liveness `<>done` under fairness is checked for both specs. The no-progress
mutants disable the terminal action and are rejected, so the liveness check is
not vacuous.

## What is not checked

TLA+ does not verify Rust, CDP, the DOM, accessibility identity, hit-testing,
input delivery, network quiet detection, or wall-clock deadlines. The README's
invariant-to-code table is a review map, not a refinement proof. The real-browser
`scenarios` gate and the live suites remain the runtime evidence.

## Next

S6.68–S6.71 add their own modules (`Delta`, `Domain`, `Settle`, `Eval`) on
this harness. `Omissions` and `Batch` landed with S6.66 and S6.67. S6.72 is the
deterministic conformance runner and is not a TLA+ target.
