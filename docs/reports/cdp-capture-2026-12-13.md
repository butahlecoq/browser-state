# M3 — CDP response ownership

Issue #202. A successful response owns its result. After event routing,
response ID validation and protocol error handling, take that value from
the disposable envelope. Missing and explicit null results both return null.
`cargo test -p adapter-cdp --test responses` exercises this contract through
a loopback WebSocket, including an error with a result, a mismatched ID
and ordered session events across successful and failing commands.

## Method

Temporary instrumentation of `state_bench` at `7259d65`, release build.
Each process visited https://example.org/ followed by
https://doc.rust-lang.org/1.85.0/std/vec/struct.Vec.html in Chromium.
One untimed verification process compared a clone and a move of every
successful result from the **same** decoded envelope. Timed runs used
clone/move/move/clone then move/clone/clone/move, one mode per process.
Navigation is outside capture. Every projection was checked against BP
and serialized separately outside the timed projection.

Capture includes adapter work and canonical state construction, but not
projection. For DOMSnapshot and full AX responses, count UTF-8 message
bytes (excluding WebSocket framing), time send through receipt including
interleaved events, JSON decode through validation, result extraction and
envelope destruction separately. Stage medians overlap and do not sum.

## Results

Discarded a pilot overlapping workspace tests (36,147 or 36,177 nodes,
one capture took 122 s). The separate series below had 35 and 36,177
nodes respectively. Raw capture times in ms, with attempt counts:

| Mode | Small | Large | Benchmark peak RSS (KiB) |
|---|---:|---:|---:|
| clone | 34.615 ×2 | 14352.309 ×2 | 595452 |
| move | 18.758 ×1 | 13124.768 ×2 | 364120 |
| move | 37.417 ×2 | 7468.594 ×1 | 364532 |
| clone | 28.715 ×2 | 7208.349 ×1 | 596388 |
| move | 29.410 ×2 | 13324.222 ×2 | 365328 |
| clone | 24.425 ×2 | 13255.622 ×2 | 596504 |
| clone | 40.378 ×2 | 12793.954 ×2 | 594088 |
| move | 18.831 ×2 | 8694.894 ×2 | 365756 |

Times are totals, not per attempt. Compare two-attempt medians only
(small 4 clone/3 move; large 3/3). Times in ms unless noted.

| Stage | Small clone | Small move | Large clone | Large move |
|---|---:|---:|---:|---:|
| DOM bytes | 15896 | 15896 | 10197424 | 10158223 |
| AX bytes | 38849 | 38848 | 37996200 | 38014544 |
| Receive | 22.690 | 19.481 | 10012.788 | 10261.216 |
| Decode and validate | 0.862 | 1.126 | 656.368 | 677.684 |
| Extract | 0.501 | 0.008 | 644.641 | 0.008 |
| Drop envelope | 0.168 | 0.014 | 316.040 | 0.016 |
| DOM parse | 0.161 | 0.183 | 186.532 | 229.164 |
| AX parse | 0.131 | 0.145 | 162.048 | 169.787 |
| Canonical build incl. capture clone | 0.398 | 0.494 | 556.206 | 566.491 |
| **Capture** | **31.665** | **29.410** | **13255.622** | **13124.768** |
| Flat projection | 0.105 | 0.121 | 214.933 | 162.954 |
| Decision serialization, cap 64 | 0.006 | 0.006 | 0.695 | 0.414 |

Move eliminates nearly all extraction and envelope disposal work. Peak RSS
of the benchmark process across both pages (Linux `wait4`, not browser
memory) fell from a median 582 to 356 MiB. Large two-attempt median capture
fell only 1%; receipt and parsing were slower. The only one-attempt large
comparison regressed by 260 ms (3.6%); small Flat projection also rose by
16 µs. With this spread and sample size, no general wall-time or agent
speedup follows. Receipt and repeat captures dominate the remaining cost.

Same-envelope equality passed. Flat equaled BP on all captures. Independent
browser runs allocate different backend IDs; whole projections were not
byte-identical across processes. On the large page, renumbering backend
IDs by first occurrence for analysis only gave identical serialized regions
(4), entities (304) and actions (3,267) across all eight runs.
