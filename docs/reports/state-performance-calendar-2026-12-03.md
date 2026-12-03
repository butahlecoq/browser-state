# State performance, compactness, and calendar research — 2026-12-03

Issue: [#67 S6.37](https://github.com/butahlecoq/browser-state/issues/67)

This is a measurement report, not a task-success claim. All timings are from
one persistent Booking profile on the current runner; they are relative, not
benchmarks of other hardware.

## Build path

`crates/harness/examples/state_bench.rs` measures capture, projection, and
compact delivery. Raw rows: `docs/reports/state-bench-2026-12-03.csv`.

District results page (`/district/jp/tokyo/ginza.html`):

- 4,243 nodes, 5 regions, 171 entities, 263 actions, 1,670 entity facts;
- navigation: 2,020 ms;
- capture + state build (`observe_best_effort`): **534 ms**;
- semantic projection (`SemanticProjector::flat`): **35 ms**;
- compact delivery: below timer resolution (<1 ms at these caps).

The home page in the benchmark returned an anti-bot/consent shell
(36 nodes, 0 actions). A separate live probe after a three-second settle saw the
real home: 224 entities, 236 actions, 49 KB full snapshot. The lesson is that
navigation readiness matters for a benchmark; the real home is the 224/236 page.

**Conclusion:** state construction is not the 2-minute bottleneck. Capture is
sub-second and projection is tens of milliseconds. The dominant cost is the
model loop and the accumulated context.

## Succinct / BP backend

There is no external `succinct` crate in the workspace. The repo has two
hand-rolled succinct-style structures:

- `BpTree` (`crates/state-core/src/tree/bp.rs`): balanced-parentheses topology,
  `2n` bits plus a rank directory, with `rank1`/`select1` navigation. It is an
  experimental backend; `SemanticProjector::flat` and the MCP path use
  `FlatTree`.
- `Bitmap`/`QueryIndex` (`crates/state-core/src/index.rs`): fixed bitmaps with
  rank/select and a separate valid bitmap, used by eval replay
  (`FlatBitmap`, `BpBitmap`), not by the default MCP path.

Measured on the 4,242-node Ginza district page:

```text
Flat projection: 32 ms
BP projection:   62 ms
outputs equal:   true
```

BP is not faster at this size; its 2n-bit topology is smaller, but rank/select
navigation costs more on this page. The earlier spike (`0001-post-v0.1.md`)
already rejected LOUDS, Roaring, wavelet trees, SIMD, and dynamic succinct trees
for v0.1 because no measured workload justified them. Do not switch the default
path to BP for speed without a larger-page measurement.

Raw rows: `docs/reports/state-bench-bp-2026-12-03.csv`.

## Compact surface

Live `state_observe` response size with `--fact-set decision`:

| Page | Cap | Surface lines | JSON chars | Est. tokens (chars/4) |
|---|---:|---:|---:|---:|
| Booking home | 16 | 15 | 5,827 | ~1,456 |
| Booking home | 32 | 22 | 7,664 | ~1,916 |
| Booking home | 64 | 29 | 9,614 | ~2,403 |
| Booking home | 128 | 84 | 22,550 | ~5,637 |
| District | 16 | 15 | 5,646 | ~1,411 |
| District | 32 | 23 | 6,902 | ~1,725 |
| District | 64 | 23 | 6,904 | ~1,726 |
| District | 128 | 61 | 15,329 | ~3,832 |

The old default/agent habit of `cap=100..120` multiplied the per-turn payload
by roughly 3–5x. The delivered `surface` also repeated the same `label` and
`text` strings that were already the action name.

### Implemented compactness changes

- `surface::DEFAULT_CAP` is now **24**; initial/navigation/next-action compact
  observations are clamped to **32** actions. `state_expand` can still request
  up to 120 for a region or query.
- `action_line` no longer prints a `label` or `text` fact when it exactly
  repeats the action name or the already-printed label.
- Tool descriptions now state the default/max and point to `state_expand`.

After the change:

| Page | Request | JSON chars | Surface lines |
|---|---|---:|---:|
| Booking home | default | 3,315 | 22 |
| Booking home | `cap=120` (clamped) | 3,317 | 22 |
| District | default | 3,222 | 23 |
| District | `cap=120` (clamped) | 3,276 | 23 |

This is roughly a 3–6x reduction from the old cap-120 payload.

A normal B1 session with the new defaults and a 120-second timeout used 24
steps, 12 actions, 97,525 tokens, and reached the Ginza district page, but the
timeout arrived before an answer. The compact surface helped token cost; it did
not yet make the model converge in two minutes.

## Calendar interaction

The Booking date control is **not a text input**:

```text
#14 e14 r1 click button "Select dates Check-in date — Check-out date"
    aria-expanded="false"
```

It is a `click` action, not `fill`. Clicking it opens the calendar and produces
day cells:

```text
#23 click checkbox "Monday, December 7, 2026"
#37 click checkbox "Monday, December 21, 2026"
```

Clicking check-in and check-out updates the control name to:

```text
"Select dates Mon, Dec 7 — Mon, Dec 21"
```

So the working path is: click date control once, click the check-in day, click
the check-out day. Three actions. No fill is required.

A `state_act` with `value="2026-12-07"` against the date control is
`acknowledged` but still executes the click kind; the value is ignored. It does
not fill the date. **`fill` is not a valid path for this control.** A generic
date input on another page could still accept `fill`; this page's widget does
not expose one.

Search with no destination stays on the home page; the calendar research did
not claim a results navigation for that scripted probe.

## What this means

- Do not spend time optimizing capture/projection first; they are already
  sub-second.
- The 2-minute target is a model-step/context problem. The compact clamp is a
  useful first step, but the normal agent still takes ~24 steps.
- The decision-picker B1 run (7 actions, 97 s, 67,766 tokens) is still the only
  measured 2-minute real-task path.
- The calendar path is click/checkbox, not fill. A future generic form summary
  could expose selected dates and current text values without task-specific
  code; that is the next likely step for normal-session convergence.

## Limitations

- One persistent profile and one machine; timing is not a hardware benchmark.
- The home benchmark first hit a consent/challenge shell; the 224/236 numbers
  come from a separate live probe after a settle.
- No `oracle.js` evaluation.
- No native browse arm.
