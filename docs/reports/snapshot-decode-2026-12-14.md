# Snapshot decode costs (#263)

Using `timing_live_feedback.analyze` on all state-arm logs from the
[multilingual run](multilingual-qa-2026-12-14.md), including tasks where
the other arm failed, yields disjoint intervals in seconds:

| Block | Wall | Tool union | Between steps | Other within steps | Outside events |
|---|---:|---:|---:|---:|---:|
| Five services | 389.744 | 107.912 | 154.216 | 104.369 | 23.247 |
| Locale control | 699.795 | 156.370 | 261.503 | 233.550 | 48.372 |

No missing timings. Tool intervals include host, transport and browser;
residuals are not measured model latency. With fixed residuals even free
tools would yield only 1.38× and 1.29× respectively. Single actions
accounted for 32.033 and 55.194 seconds of summed intervals. Navigation,
refresh and post-action capture share a decoder. Its input already has
node indices, so building two trees and copying their contents into the
same indexed nodes is unnecessary. The adapter now borrows string, index
and attribute columns and attaches layout directly, preserving the last
valid bounds and style rows independently. No caching across captures.

## Same-input comparison

Captured one fresh `DOMSnapshot.captureSnapshot` result after initial
source admission on each service and both Japanese controls (Chromium
155, `includeDOMRects: true`, `computedStyles: ["display","visibility"]`).
MAPS did not meet admission within 48 half-second samples; no timing.
Keep raw snapshots private. Save the CDP result object without its RPC
envelope and run this on both revisions with the same test helper:

```sh
DOM_SNAPSHOT=/absolute/path/to/result.json cargo test --release \
  -p adapter-cdp --lib time_snapshot_decode -- --ignored --nocapture
```

Baseline `f37d3cb` plus test helper versus #263, rustc 1.100.1. Order
AB BA AB BA AB per snapshot. Each process fingerprints the complete
parsed Debug output once, then times 31 parses including output drop,
excluding I/O, JSON decoding, fingerprinting and browser work. Values
are medians of five process medians and five nearest-rank p95s in µs.
Fingerprints are local comparisons, not stable cross-version identities.

| Input | Nodes | Median before → after | p95 before → after | Matching fingerprint |
|---|---:|---:|---:|---|
| DJ-JA | 2245 | 2473 → 1048 | 3111 → 1688 | ec681b42d0a0288a |
| FINANCE | 4287 | 3135 → 2168 | 4053 → 2686 | 4c0598f9e0ecc46b |
| PY-JA | 1612 | 1426 → 591 | 2461 → 1009 | ebe3cd66ef96e3dd |
| RAIL | 2713 | 2846 → 1421 | 3776 → 2128 | 6ff2fc6a2f1ce3fe |
| RECIPES | 2994 | 3047 → 1609 | 4553 → 2618 | 506a9f8be71e02ab |
| VIDEO | 1500 | 1881 → 997 | 2958 → 1672 | bea7ab64d847a072 |

Median savings were 0.835–1.438 ms per decode. The timing logs above
predate the change and used a debug harness. No new agent speed or
completion result follows from this release-build microbenchmark.
