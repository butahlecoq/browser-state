# ADR 0003: Keep one state-native product on direct CDP

- **Status:** superseded by [ADR 0004](0004-browse-runtime-state-layer.md) (runtime half)
- **Date:** 2026-12-11
- **Issues:** #130, #132, #134
- **Supersedes:** nothing; extends ADR 0001

## Context

Users want one product instead of two browser MCPs. On a local corporate stand,
running browse and browser-state together regressed hard: `chrome.debugger`
allows one page-level client per tab, and two browser owners mean the agent sees
two different pages. "Seamless combination" is not an architecture; it is a
race.

The alternatives are:

1. **State-native on direct CDP.** One Rust MCP owns a Chromium over CDP. Add
   the missing browser surface (tabs/windows, dialogs, upload, session
   snapshots, hover/drag/modifiers) to our adapter and MCP.
2. **Browse-backed state.** Use the browse extension/relay as the browser
   runtime and put the state layer on top. Immediate breadth, but a new
   adapter from browse snapshots/HTML to the canonical state, a dependency on
   the extension/relay, and a ref/sandbox model that is not ours.
3. **Browse-compatible facade on state.** Same tool names for the supported
   subset, but it does not add browser breadth. It is a migration surface, not
   a runtime.

ADR 0001 already chose direct CDP because browse does not expose the raw
`DOMSnapshot` tables, full AX stream, document events, or epoch-controlled
target routing the state core needs. That reason still holds.

## Decision

Build **one state-native product on direct CDP**.

- The product MCP exposes state primitives; the harness owns scenarios/plans.
- Browse remains an external comparison baseline, never a runtime dependency.
- Do not run browse and browser-state against the same tab or profile.
- A browse-shaped compatibility facade may be added later for migration, but it
  is optional and must not become the engine.

## Consequences

- The missing surface is ours to build, in P0/P1 order from
  `browser-capability-gaps.ru.md`: tabs/windows, dialogs, upload, session
  snapshots; then hover/drag/modifiers, OOPIF/shadow DOM.
- The state contracts stay intact: target-scoped refs, per-target coverage,
  freshness, `unknown`, dispatch/effect, no blind retry.
- A corporate deployment stays a single binary plus Chromium: no extension, no
  pairing relay, no patched relay in the trust boundary.
- The cost is implementation time, not an external dependency.
- No parity claim until the P0/P1 matrix is covered and measured on real QA
  cases.

## First slice

`state_tabs` (`list`/`open`/`switch`/`close`) with target-scoped coverage and
stale-ref rejection. Then dialogs, upload, and session snapshots. Each gets a
negative test (closed tab, stale ref, no dialog, missing file) and a QA case
that fails without it.
