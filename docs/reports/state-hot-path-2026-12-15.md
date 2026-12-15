# Capture ownership and stored search (#67)

Release baseline `f63fc7d` (A), candidate (B). This is an operator cost
comparison, not an agent completion test. The changes keep all capture
requests, retries and action checks. No site or task matching in the engine.

## What actually costs time

Initial `state_bench` in Chromium: Selenium form 55 ms capture including
build (2 attempts), Python library index 694 ms (2), flatpickr 554 ms (2),
Element date picker 526 ms (1, navigation incomplete), PrimeVue DataTable
15,386 ms (3, 95,584 nodes). Flat projection took 0–187 ms; Flat and BP
were equal on all five. Separately, even a stored negative click search
on the Rust Vec documentation took 63 ms in the release stdio harness.

The adapter kept two copies of every AX node. The session cloned the raw
capture to lend it to the builder and then duplicated the immutable DOM
and AX forests. AX construction indexed identifiers twice and walked
every parent chain from scratch. Search inspected the same potentially
large entity text for each action and resolved each ID by scanning.
Use target-local AX slices, move the envelope, share immutable forests,
index borrowed AX keys once, visit parent chains once and score each
entity once. Check projected action IDs and owners before delivery.

## Fixed capture replay

One public capture per page, passed in memory to both release builds in
ABBA order. Seven JSON-RPC replies per process: observe, find by name
`17`, missing name with click filter, link role, click kind, entities
query with fields, stored observe. Equal SHA-256 over all serialized
replies in each group, including omissions, pins and unknowns. No timing
normalization. A preliminary attempt at a second capture failed because
the mock clock advanced less than the recorded interval; replay uses only
one capture, not a fabricated later observation.

Median ms (two samples per build), A → B. Timed inside `ToolServer`,
including mock capture copy, build, projection and rendering on the first
call. Excludes real CDP transfer, replay deserialization and outer JSON
serialization. The sum column is the median of per-process handler totals.

| Page | Nodes | First observe | Find 17 | Missing click | Seven handlers |
|---|---:|---:|---:|---:|---:|
| Selenium | 179 | 2.15 → 1.85 | .068 → .042 | .025 → .021 | 2.78 → 2.51 |
| Python | 2,992 | 45.06 → 30.19 | 1.274 → .266 | 1.181 → .236 | 49.84 → 32.89 |
| Rust | 36,147 | 612.25 → 469.05 | 68.738 → 1.604 | 72.234 → 1.150 | 776.28 → 494.29 |
| Element | 3,898 | 53.32 → 36.21 | .180 → .129 | .098 → .042 | 55.54 → 37.98 |
| flatpickr | 5,034 | 40.45 → 25.76 | .282 → .257 | .088 → .070 | 42.87 → 27.96 |
| PrimeVue | 29,638 | 172.90 → 121.57 | 1.663 → 1.239 | .615 → .289 | 188.74 → 135.03 |

This checks observations from identical adapter output. It does not test
CDP linking itself. Separate regression tests cover repeated backend IDs
on different targets, a missing AX parent, a cycle with a shared suffix,
duplicate IDs, and a Cyrillic action past the delivery cap.

## Live Chromium

24 fresh release MCP processes, ABBA per page. Four queries seven times
on a single pin, then a full refresh. Stdio round trips in ms. Medians of
two process medians per arm; concurrent load including workspace tests.
All URLs matched and all repeated reads on each pin were identical.
The benchmark preceded extraction of the same AX linking loop into a
testable helper. Fixture names and URLs are in `state_hot_path.py`.

| Page | Find 17 | Missing click | Refresh | Coverage |
|---|---:|---:|---:|---|
| Selenium | .138 → .096 | .117 → .077 | 29 → 17 | complete in scope |
| Python | 2.591 → .895 | 3.593 → .938 | 598 → 674 | complete in scope |
| Rust | 73.802 → 2.005 | 72.798 → 1.464 | 5,080 → 5,353 | partial |
| Element | .521 → .218 | .217 → .144 | 485 → 414 | partial |
| flatpickr | .602 → .720 | .174 → .176 | 274 → 267 | partial |
| PrimeVue | 2.970 → 1.754 | 1.026 → .298 | 16,378 → 17,153 | partial |

Between processes, the Rust responses differed even between A runs;
one flatpickr B run differed too. PrimeVue click matches were 255 on A
and 264 on B. The fixed capture comparison cannot explain these live
differences. Peak harness RSS did not consistently decrease. No general
browser wall-time gain established. Eight additional [local comparisons](region-continuity-2026-12-15.md)
matched on both builds, including both wrong-recipient outcomes and the
unaddressable day. Performance changes do not resolve those limitations.

## Reproduce

Build `state-harness` and `--example same_capture` in release mode in
both checkouts, copying just the example source to the baseline. Use the
same Rust toolchain, locked dependencies and a clean managed Chromium.
Run on public data only; the comparison passes page bytes to the supplied
local baseline binary via stdin.

```sh
python3 benchmarks/runners/state_hot_path.py "$OLD/state-harness" target/release/state-harness
target/release/examples/same_capture "$OLD/examples/same_capture" \
  https://www.selenium.dev/selenium/web/web-form.html \
  https://docs.python.org/3/library/index.html \
  https://doc.rust-lang.org/1.85.0/std/vec/struct.Vec.html \
  'https://element.eleme.io/#/en-US/component/date-picker' \
  https://flatpickr.js.org/examples/ https://primevue.dev/datatable/
```
