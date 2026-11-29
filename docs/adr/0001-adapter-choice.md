# ADR 0001: Use direct CDP for the first adapter

- **Status:** accepted
- **Date:** 2026-11-29
- **Issues:** #1, #2, #3
- **Revisions probed:** Chromium `155.0.8059.84`; `anomalyco/browse` `3ddf45df42c473e70ba8072b525cd0722c2b8529`

## Context

The specification allows either adapting `anomalyco/browse` or implementing a
thin direct-CDP adapter. Exactly one adapter is built first; the decision must
be based on whether the pinned browse revision exposes the raw data, events,
and frame routing the state-core needs.

## Capability matrix

| Boundary capability | Browse, pinned revision | Evidence | Direct CDP |
|---|---|---|---|
| Target/frame enumeration | Partial — tab-oriented relay, tab ids are not CDP target routes | `browse-relay/src/browser.rs`, `tabs` tool | `Target.getTargets`, `Page.getFrameTree` |
| Raw `DOMSnapshot` flat tables | Unsupported — no `DOMSnapshot` or `captureSnapshot` in the relay; read-only allowlist omits it | `rust/crates/browse-relay/src/guardrails.rs` | `DOMSnapshot.captureSnapshot` |
| Full AX tree / `nodesUpdated` | Partial — AX methods are allowlisted for raw CDP, but delivery is through the extension relay | `guardrails.rs` | `Accessibility.enable`, `getFullAXTree` |
| Minimal layout/geometry | Partial — element boxes through page driver; raw `Page.getLayoutMetrics`/`DOM.getBoxModel` are available | `browse-cdp`, `browse-page` | `DOM.getBoxModel`, `DOM.getContentQuads` |
| DOM document events | Unsupported as a raw event stream for the core; browse consumes events internally | `browse-relay/src/relay.rs` | `DOM.documentUpdated`, `DOM.childNodeInserted`, etc. |
| Node validation / hit-test | Yes, but refs are browse refs, not our `node_ref` contract | `browse-cdp`, snapshot tools | `DOM.resolveNode`, `DOM.getNodeForLocation`, `DOM.getBoxModel` |
| Input dispatch | Yes — human-like input via the extension | `browse-cdp/src/input.rs` | `Input.dispatchMouseEvent`, `Input.dispatchKeyEvent` |
| Navigation / wait | Yes, page-level | `browse-page` | `Page.navigate`, lifecycle events |
| Controlled headless Chromium | No — drives the user's paired browser by design | README "How it works" | Launch with `--remote-debugging-port` |
| No extension / pairing step | No | README install and pairing | Yes |
| Raw CDP passthrough to the agent | Not a production contract; relay exposes tools, not a stable raw command surface | README tools | Native |

## Decision

Build the first adapter as a thin **direct CDP** client over Chromium's
remote-debugging WebSocket. Do not depend on Playwright or on the browse
extension runtime.

Browse remains a useful practical baseline for a later comparison, but it
cannot supply the raw snapshot, event stream, and epoch-controlled routing that
Stage 1 requires without changing browse itself. Adapting it first would mix the
experiment with another project's tab model.

## Consequences

- `state-core` stays transport-agnostic; `adapter-api` owns the boundary and
  `adapter-cdp` owns WebSocket, sessions, and CDP JSON.
- The adapter must implement target/frame routing, per-session message ids,
  connection/document epochs, unsupported-frame reporting, and event
  invalidation signals itself.
- Tests can launch a local headless Chromium, so the adapter is reproducible
  without the user's browser profile or extension.
- The browse comparison, if any, is an additional practical point and must not
  be mixed with the isolated Flat/BP or lazy comparisons.
