# LF5 stage profile: capture and projection are both large

Issue: #103 (Path A, A0). Date: 2026-12-10.

## Command

```bash
BROWSER_STATE_CHROMIUM=/usr/lib/chromium/chromium \
  cargo run --release -p state-harness --example state_bench -- \
  https://doc.rust-lang.org/1.85.0/std/vec/struct.Vec.html
```

## Raw result

```text
navigate=2700 ms
capture=15485 ms
capture_attempts=1
flat projection=11473 ms
bp projection=14647 ms
equal=true
nodes=36147
regions=4
entities=304
actions=3201
facts=2752
```

Delivery after projection is cheap: 1–7.8 ms for caps 16–128; JSON is
128–206 KB. The expensive stages are capture and projection, not delivery.

## Interpretation

The earlier "projection is tens of milliseconds" measurement was on a
4,242-node page (Flat 32 ms, BP 62 ms). At 36,147 nodes, Flat projection is
11.5 s. BP is slower at this size as well.

So Path A cannot be only "capture a smaller subtree": if the full projection is
still rebuilt, LF5 remains expensive. The mirror/scoped work must reduce both:

- capture/AX/DOM decode;
- projection/rebuild and action discovery.

The full action inventory on LF5 is 3,201 actions. A scoped state or an
incremental projection is needed to avoid materializing all of them after every
action.

## Caveats

- One release-build sample on a live page; network/CPU variance is not
  quantified.
- The example's CSV header was corrected before this report; the raw values
  above are from the corrected header.
- This measures the operator example, not the full agent loop. It is the
  per-capture floor, not the model cost.

## Next

A1 should prototype a scoped capture **and** a scoped/incremental projection,
then measure the same page against the 11-task quality gate. A2 adds the event
mirror and full-capture fallback.

## A1 first slice: keyed AX and id indexes

The projection was doing repeated linear scans:

- `AxForest::by_id_in` scanned every AX node for every DOM node.
- `node_index` scanned every DOM node for every name lookup.
- `aria-labelledby`/`label-for` scanned every node for each id.

The A1 slice adds keyed `(target, frame, ax_id)`, `NodeRef -> NodeIndex`, DOM id
and `label for` indexes. Same release example, same page, run sequentially
under the same host load:

| Stage | Before | After |
|---|---:|---:|
| capture | 18.9 s | 5.8 s |
| Flat projection | 14.5 s | **0.14 s** |
| BP projection | 17.0 s | 3.0 s |
| nodes/entities/actions | 36,147 / 304 / 3,201 | same |

The projection improvement is the algorithmic result. The capture difference is
under load and is not claimed as a fix; capture is still the next target.
