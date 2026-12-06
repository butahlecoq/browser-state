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

## Acceptance

- The Hermitage guided-tour order page is one test.
- A second, unrelated task (a form/filter result) uses the same primitives.
- The fixes are measured by success and tokens across harnesses, not by one
  hand-tuned task.
