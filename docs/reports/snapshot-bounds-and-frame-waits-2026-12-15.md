# Full snapshot geometry (#67) and frame wait scope (#93)

## What geometry costs

The full CDP parser consumes layout `bounds` and `styles`. Chromium also
computes `offsetRects`, `clientRects` and `scrollRects` when requested.
Omit that optional flag; keep the same DOM, AX, styles, frame routing,
race checks and pointer validation. The adapter regression checks a
translated overflow box against its rendered bounds and a display:none
element against missing geometry.

Direct Chromium diagnostic, same page, flag on/off/off/on. On Selenium
and Python, after deleting the three optional columns the remaining JSON
fingerprints agreed across all four calls. Python response sizes were
318,137 vs 247,107 bytes. Rust Vec had 36,147 nodes and matching retained
fingerprints in the first three calls (1,939/543/565 ms through receipt;
5,105,122 vs 4,332,299 bytes). The fourth had 36,177 nodes. PrimeVue
changed during sampling; no equality claim. A first pilot with an
unverified target was stopped and excluded. The repeat selected a blank
page explicitly and checked each document URL.

Release stdio, `cbabb6d` A vs omitted flag B, fresh processes, ABBA:

```sh
python3 benchmarks/runners/state_hot_path.py "$OLD" target/release/state-harness form python rust flatpickr prime
```

`state_observe(refresh=true)` ms after the pinned reads. All advanced one
generation. The four search responses are compared to the first A **before**
refresh, not a proof of post-refresh equality.

| Page | A | B | B | A | Median A → B |
|---|---:|---:|---:|---:|---:|
| Selenium | 16 | 13 | 15 | 15 | 15 → 14 |
| Python | 357 | 239 | 251 | 342 | 349 → 245 |
| Rust | 4365 | 2788 | 2762 | 4049 | 4207 → 2775 |
| flatpickr | 269 | 219 | 219 | 286 | 278 → 219 |
| PrimeVue | 6608 | 535 | 14629 | 19976 | incomparable |

All four pinned queries agreed across processes for the first three
pages. The last A differed on flatpickr click details. PrimeVue had
264/255/264/264 click matches; do not score this as a speedup. Two samples
per arm, shared machine, no model or task wall-time inference.

## Independent iframe diagnostic

```sh
python3 benchmarks/runners/frame_surface.py "$OLD" target/release/state-harness
```

Two same-origin variants (separate URL and srcdoc), two releases. The
child body starts hidden until a shell button reveals it. In 4/4 sessions
the placeholder-only readonly combobox was clickable; scoped lookup and
click on a two-span option in a separate declared list changed the input.
The row link opened the editor. The fixture accepts trusted events only
for those two effects. Independent DOM checks confirmed the value and
rendered editor. This is a local mechanism test, not a framework or
private application result. No cross-origin or virtual list claim.

In all four, shell text satisfied `state_wait` before reveal. A child-only
link timed out before **and after** reveal, and `text_disappears` was
satisfied even though the child link had a rendered rectangle and text.
The editor text timed out too. `wait_condition` tests only the top
document's `body.innerText` and `location.href`. `expect.exists(text)`
matched the projected row even before reveal, and returned inconclusive
for the editor heading. Neither establishes rendered readiness in a
particular frame. The tool description now states these limits.

A future frame-specific wait needs explicit document identity, a policy
for replacement and inaccessible frames, and separate positive and
absence evidence. Searching all frames indiscriminately would still
accept the shell or a wrong sibling.
