# ADR 0005: One state engine, browse as a fork shell

- **Status:** accepted
- **Date:** 2026-12-12
- **Issues:** #149, #155, #161, #163
- **Supersedes:** ADR 0004 (runtime half)

> [Implementation audit, 2026-12-13](../reports/browse-parity-2026-12-13.ru.md):
> one shared session and the opt-in facade ship today. The fork and shell
> reuse below are design decisions, not implemented dependencies. Revisit
> input, tab ownership and compatibility before executing the fork plan.

## Context

ADR 0004 made browse the runtime and put the state contract in a TypeScript
layer. That produced a working interchange surface, but the full QA run showed
the behavioural failure the operator cares about: with both surfaces in the
catalog, the agent chose browse-shaped calls for 77 of 144 calls and behaved
like browse. The product requirement is a state-first agent, with the browse
surface as a compatibility edge, in **one** solution rather than two clients.

Browse is open source. Its Rust crates already own the hard browser shell:
extension/relay, tab driver, input/actionability, uploads, dialogs, screenshots,
and the `execute` sandbox. Our Rust crates own the state contract: canonical
state, coverage/freshness/unknown, projection, material validation,
dispatch/effect, bounded observations, tabs.

## Decision

Build **one engine** and make the browse-shaped surface a mode of it.

1. The default MCP surface is state-first: `state_find`, `state_read`,
   `state_act`, `state_observe`, `state_wait`, `state_tabs`, `state_eval`.
   `browse_*` is opt-in (`--browse-compat`) and maps to the same engine.
2. The long-term packaging is a **fork of browse** whose page/state layer is
   replaced by `state-core` and `state-engine`, while its relay, extension,
   input, upload, dialog, screenshot, and `execute` shell are kept.
3. There is no second runtime and no second browser owner. Multiple sessions or
   tabs belong to the one engine.
4. Browse remains the external comparison arm in the benchmark, not a peer
   process on the stand.

## What moves where

| Browse component | Decision |
|---|---|
| `browse-core` driver traits, `TabDriver`, `Browser` | keep |
| `browse-page` input, actionability, navigation, dialogs, upload, screenshots | keep |
| `browse-page` snapshot/refs (`snapshot.rs`, `state.rs`) | replace with `state-core` projection and opaque action refs tied to `state_id` |
| `browse-relay`, extension, handoff, human notices | keep |
| `execute` JS sandbox | keep as the compatibility escape hatch; never the default path |
| `browse_*` tool names/arguments | keep as the compatibility surface |

## Consequences

- The agent sees state semantics by default; browse-style calls do not compete
  in the catalog.
- Browse's browser shell (upload/dialogs/screenshots/handoff) is not rebuilt.
- The fork must track upstream browse changes; the state layer is the local
  delta.
- Replay and JSONL recording stay at the tool boundary, where browse already
  records calls.
- The existing unified MCP is the engine and the first compatibility surface;
  the fork is the packaging step, not a second product.

## Reversal conditions

Revisit if the fork cost exceeds the value of browse's shell, or if the state
engine cannot express browse's input/actionability semantics without losing
material validation.
