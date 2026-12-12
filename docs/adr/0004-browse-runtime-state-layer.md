# ADR 0004: Browse is the runtime; the state contract is a layer

- **Status:** superseded by [ADR 0005](0005-one-engine-browse-fork.md) (runtime half)
- **Date:** 2026-12-11
- **Issues:** #136, #137
- **Supersedes:** ADR 0003 (runtime half only; ADR 0001 stays as history)

## Context

ADR 0003 chose one state-native product on direct CDP. That decision optimized
for owning the browser stack and for the raw data the state core needs. It did
not weigh the property the operator actually values in production:

- native integration with an arbitrary harness;
- JSONL recording of tool calls that can be replayed from a new harness session;
- replay without new LLM calls, with self-healing;
- generalization: a value read on the page is read again on replay instead of
  being frozen as a literal.

Those properties are not produced by the language or by owning CDP. They are
produced by the tool surface, the trace format, and the re-resolution layer.
The target stand is a Pi/TypeScript agent harness that already runs browse (a
slightly patched build is acceptable). Browse's `execute` surface records a
program, not a list of literals, so re-running it re-reads dynamic data by
construction; its weakness is that recorded handles (`tab`, `ref`) do not
survive a new session without re-resolution.

The state work already contains the missing half: material action context,
opaque identity, coverage/freshness/unknown, effect verification, and bounded
target search. That half is language-neutral and can live in TypeScript on top
of browse.

## Decision

**Browse is the browser runtime. The state contract is a layer, implemented in
TypeScript/ESM, consumed by the Pi harness.**

1. One browser owner: browse. Browser-state does not attach to the same tab or
   profile, and does not ship a second MCP server on the stand.
2. The agent's tool surface stays browse-shaped (`execute`, `status`, `tabs`).
   State semantics are added as helpers inside that surface (`browse.state.*`)
   and as trace annotations, not as a competing set of tools.
3. Every mutating step records two layers: the raw MCP call (source of truth for
   exact replay) and a semantic intent (target material context, value source,
   expected effect). Replay starts with the raw call and falls back to the
   intent only to re-resolve a handle or re-read a value.
4. Rust `state-core` stops being the product runtime. It remains:
   - the conformance oracle for material context, coverage, and unknown;
   - the source of exported fixtures for differential tests;
   - an optional hot path behind WASM/napi **only if** a measured page-JS
     projection misses the latency budget.
5. No fork of browse is required for the layer. A minimal patch is allowed only
   for observability (structured call metadata); it must not change browser
   semantics.

## Alternatives rejected

- **State-native on direct CDP (ADR 0003).** Rejected as the product runtime:
  it re-implements the browser surface the operator already has and loses the
  harness/replay integration that made browse valuable. It stays as the oracle.
- **Browse-compatible facade over browser-state.** Rejected: it is a migration
  shim, not the runtime, and it does not deliver replay or generalization.
- **Two servers on one profile.** Rejected by construction: one page-level
  debugger client per tab, two browser owners, two views of the page.

## Consequences

- The product gains a TypeScript package boundary (`packages/state-layer/`) and
  a trace format; it does not gain a second browser.
- Product guarantees move to the layer: material validation, coverage/unknown,
  dispatch/effect, provenance, effect verification, self-heal bounds.
- Rust work is narrowed to the oracle and conformance corpus; new browser
  features (tabs, upload, dialogs) are browse's, not ours to rebuild.
- The no-regression gate is defined before implementation:
  `benchmarks/gates/no-regression-v1.json` and
  `docs/spec-state-layer-v1.ru.md` §12.
- If the layer cannot reach the gate on the pinned suites, the answer is not
  "build more Rust"; it is to fix the layer or record a negative result.

## Reversal conditions

Revisit this ADR only with measurements:

- the layer cannot keep completion on the browse baseline while adding
  validation, or
- page-JS projection misses the latency budget on real corporate pages and a
  Rust/WASM hot path is required, or
- the browse relay cannot expose enough structure without a fork that is more
  expensive than owning the runtime.

## First slice

`S7.1` spec + gate, `S7.2` real trace probe, `S7.3` trace schema, `S7.4`
recorder, `S7.5` resolver, `S7.6` provenance, `S7.7` exact replay, `S7.8`
semantic replay. Multi-tab and the rest of the P0 surface stay browse's
responsibility.
