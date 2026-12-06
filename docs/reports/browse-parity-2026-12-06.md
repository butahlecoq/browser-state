# Browse parity: the general mechanisms, not task tweaks

The Hermitage task is a probe. Its failures must not become selectors, date
branches, or hotel-style gates in the product. The useful comparison is how
OpenCode browse reaches any element, and which of those general mechanisms the
Rust bridge lacks.

## How browse does it

Source: `/tmp/browse-src/rust/crates/browse-page`.

1. **Targets are refs, selectors, roles, or points.**
   `target.rs` resolves `e12`, a CSS selector, a Playwright locator, or a point.
   Refs come from a snapshot and expire when the page changes; resolution falls
   back to accessible role/name.

2. **Every pointer action goes through prepare → reach → hit test.**
   `actions.rs`:
   - `prepare` waits for visible, enabled, editable, and stable;
   - `reach` calls `scroll_into_view`, then a live `clickPoint` on the element;
   - it checks `inViewport`, converts local to page coordinates, and hit-tests;
   - if another element covers the point, it names the cover and tells the
     caller to close/dismiss it, scroll, or pass `force: true`;
   - it retries a bounded number of times.

3. **The click point is live, not captured.**
   The element's current box is read from the page, then offset through parent
   frames. Captured layout is not the source of truth for dispatch.

4. **Interactive and structural elements share one compact snapshot.**
   `js/capture.js` and `snapshot.rs` mark interactive entries, give each a CSS
   selector/ref, and include structural context. DOM elements with handlers,
   roles, labels, and grid cells become actionable even when they are not native
   buttons.

5. **Frames are first-class.** A snapshot entry can be an iframe; hit-testing
   walks the frame chain and the relay converts points through it.

6. **The tool set is general:** click, fill, type, press, select, hover, drag,
   scroll, wait, screenshot, eval, upload, dialog, network, console, handoff.

## What browser-state has that browse does not

- A canonical state with epochs, coverage, freshness, and explicit unknown.
- Opaque action ids tied to a `state_id` and material validation before dispatch.
- Dispatch/effect as separate axes, and no blind retry after a send.
- Bounded observations and a stable projection, rather than a raw page outline.

These are the reasons to keep the bridge. They are not a reason to use captured
geometry as the click mechanism.

## The general gaps

| Gap | Browse mechanism | Browser-state now |
|---|---|---|
| Scroll the target into view before dispatch | `scroll_into_view` inside `reach` | `state_scroll` page/element scroll, but dispatch still uses the captured point |
| Live click point and in-viewport check | `clickPoint`, `inViewport`, `offset_to_page` | Captured layout point plus viewport offset |
| Cover diagnosis and retry | `hit_test`, cover name, bounded retry, `force` | Error names only a backend id; no retry or dismissal hint |
| Non-semantic interactive elements | interactive snapshot entries with selectors | Only projected semantic actions |
| Press/type on the focused element | `press`, `type`, `fill` | `Press` exists in the engine, but no projected press action |
| Frames in the state/actions | frame entries and chain hit tests | FrameDetached/OOPIF gaps |
| Screenshot evidence | `screenshot` | None |
| Wait for visible/enabled/stable | `prepare` | No action-level wait |

The Hermitage card is the proof: the card is a native `button`, so projection
already exposes `Купить`. It still fails because dispatch uses the captured
point, not a live reach. Adding a "Hermitage card" rule would hide the real bug.

## General solution

1. **One live reach pipeline for pointer actions.** In the adapter/executor:
   read the current box, scroll the element into view, read it again, compute a
   viewport point, check that it is inside the viewport, hit-test, and retry.
   Return the covering element's role/name and a dismissal hint. This is
   browse's `reach` with our material validation layered on top.
2. **Keep opaque ids and material validation.** Resolve the action to a node
   ref, validate the material context, then run the live reach. Do not expose
   CSS selectors as the primary API.
3. **Project interactive non-semantic elements.** Add click actions for
   elements with role/tabindex/onclick/contenteditable/label association or a
   pointer cursor; include grid cells. A date/time cell is just one case.
4. **Press/type as first-class inputs.** Add `state_press` or allow a key on the
   focused element after fill; use it for Enter, Escape, and Tab.
5. **Frames.** Capture reachable child/OOPIF frames or expose them as explicit
   targets, and hit-test through the frame chain.
6. **Screenshot and wait.** Add a generic screenshot tool and a bounded
   visible/enabled/stable wait, matching browse.
7. **Compact interactive outline.** Optionally deliver all interactive refs in
   a compact form, not only the first N semantic actions.

## What not to do

- No site names, selectors, hotel fields, dates, or task gates in `crates/`.
- No benchmark-specific prompt in the MCP server.
- No agent loop inside the bridge; the harness stays external.
- Do not change the task to make a weak primitive look successful.

## Update: the hit test was in the wrong coordinate space

The first concrete fix was not a new reach pipeline: `DOM.getNodeForLocation`
takes document coordinates, but `validate` was subtracting the scroll offset
first. Any hit test on a scrolled page therefore missed. `validate` now passes
the captured/live page point unchanged; only mouse dispatch converts to
viewport coordinates.

A second general piece is now in place: `live_click_point` scrolls the node
into view and reads its current `getBoundingClientRect`, so dispatch no longer
depends only on captured layout. The adapter test
`cdp_adapter_reaches_an_offscreen_target` covers a button 3000 px down.

Effect on the real task: browser-state now clicks the guided-tour card that
previously failed with “no hit-testable point” and reaches the correct
`2026-12-06 / 15:30` event page. The run then stops at the quantity widget:
its `+` is a `<div class="minus-plus__btn--plus">` with no role, tabindex, or
onclick, so the projection has no action for it.

## Next gap: interactive divs

The quantity control is the generic case of a clickable element with no
semantic role. The implemented increment preserves CDP's already captured
`nodes.isClickable` as optional `click_listener` evidence in canonical nodes.
Positive evidence adds a Click candidate under the ordinary hidden, disabled,
and layout guards, without inventing role or name. Missing evidence is unknown.
Cursor, tabindex, classes, and image filenames are not used as proof of
interactivity or as invented names; this supersedes the earlier heuristic
proposal.

Local regression fixtures exercise an event-listener disclosure and color
swatch, compare Flat/BP projections, validate live hit points, dispatch clicks,
and verify both effects. Negatives cover cursor-only decoration, unknown/false
evidence, disabled, hidden, and missing layout. Delegated handlers are not
automatically mapped to child controls; unnamed controls remain unnamed.
No new external benchmark run has yet established task-success or cost gains
from this increment.

## Update: explicit keyboard operations

`state_act` now accepts `operation=press|type` in addition to its default
projected action. Press addresses the target of an existing opaque action;
Type inserts Unicode text at the current selection of a Fill target, while
default Fill replaces the whole value. Ambiguous value+key inputs now fail
instead of silently dropping the key. The earlier key-only Fill fallback did
exist; the previous claim of no press path was too broad.

Real Chromium tests through MCP exercise native form submission by Enter,
Tab focus traversal, Space checkbox activation, text-range insertion, Unicode,
Backspace, and textarea newlines. Native key codes matter: keydown-listener
success alone is not evidence that the browser's default action happened.
Additional negatives cover stale refs, unsupported commands/chords,
incompatible targets, missing/conflicting arguments, and lost-response
journaling without redispatch.

A redirected-focus regression exposed a further issue: an inactive page
reported the requested activeElement while `document.hasFocus()` was false;
its focus handler ran only when keyboard input activated the page, redirecting
input to another field. The adapter now activates the page first, focuses the
node, and checks attached-node and document/shadow-root focus before sending.
Type, Press, and Fill all stop on detected redirection. The outcome remains
conservatively unknown, since focus preparation can itself have effects.

This is not full browse keyboard parity: modifier chords, arbitrary printable
Press keys, per-character key-event typing, unexposed targets, contenteditable
discovery, and arbitrary caret positioning are not implemented here. No new
external task run establishes a success-rate or token-cost improvement.

## Update: bounded live click preparation

The executor now separates geometry support from geometry readiness. Unsupported
adapters retain validated captured fallback; a live adapter reporting no usable
point cannot silently reuse the captured center. `live_click_point` no longer
scrolls: scroll is explicit preparation after a route/material preflight, and
validation runs again after each preparation attempt.

Live preparation allows at most three attempts with 50ms between unsuccessful
attempts. It requires two consecutive points within 0.5 CSS px per axis and a
current hit on the target or a captured descendant. Missing geometry, point
motion and occlusion can recover before dispatch; stale route, changed binding,
disabled state and protocol failures abort rather than being retried. Exhaustion
retains the specific reason and attempt count. Once dispatch may have occurred,
neither preparation nor input is automatically repeated.

CDP clips the largest client rect to the visible viewport and samples its center
plus four inset quadrants, preferring a DOM hit on the target/descendant before
independent CDP validation. This handles partially visible oversized controls
and exposed parts of center-covered controls without clicking or dismissing the
cover. All-covered candidates retain the center for the normal blocker report.
Nested-frame points are explicitly not ready until frame-chain coordinate
conversion is implemented; no child-local point is treated as top-level.

Local Chromium/MCP fixtures verify an offscreen note control after a
scroll-triggered temporary cover, a fixed oversized preview toolbar, a
partially center-covered disclosure, a permanent blocking dialog, and geometry
lost during scroll. Executor mocks pin the exact attempt limit, missing-geometry
recovery, motion exhaustion, pre/post-scroll binding/route/disabled rejection,
and response-loss journaling without re-preparation. Adapter checks cover
read-only offscreen sampling and the explicit nested-frame limitation.

These are capability regressions, not external task-success or cost evidence.
The attempt policy is not a hard aggregate wall-time limit; individual protocol
deadlines still apply. JavaScript races, unobserved descendants, rotated shapes,
multiple disjoint client rects and frame chains are not fully solved.

## Acceptance

- The Hermitage guided-tour order page is one test.
- A second, unrelated task (a form/filter result) uses the same primitives.
- The fixes are measured by success and tokens across harnesses, not by one
  hand-tuned task.
