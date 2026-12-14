# Active interaction crash test (#283)

**Opening a menu succeeded; closing it was blocked twice.** The action was
still addressable, yet preparation refused the covered point. No trusted
click reached another element. This is safe refusal, not successful recovery.

## Frozen first block

Five [complex-v1](../../benchmarks/runtime/complex-v1.json) roots. Fresh managed
Chromium 155.0.8059.84 per cell, `17ffbb1` harness SHA-256
`a7ba56bf7864a0251fbcaeaabd55711d6a4e8de475c351c54de54fa00e36a8c9`.
Run `python3 benchmarks/runners/active_crash.py` after `cargo build --locked
-p state-harness`. Keep output private; errors may contain page details.

Use the first unique exact stored action (one refresh allowed if missing).
Install an isolated-world listener on the live page. Compare the original
object before dispatch and after the receipt, counting trusted `click` or
`input` events by composed path. No synthetic events. One block with no
added wait, then another with three seconds of natural page time before the
forward call, retaining its pin. This is not a controlled latency comparison.

| Site | Local check | No added wait, forward / return ms | +3 s, forward / return ms |
|---|---|---:|---:|
| Rakuten | Empty search → notebook → empty, no submit | 18097 / 7765 | 4622 / 4445 |
| Al Jazeera | Two DOM buttons with the same label | stopped | stopped |
| Eurostat | Official-site disclosure expanded then collapsed | 339 / 317 | 440 / 382 |
| Internet Archive | Login menu expanded then collapsed through open shadow roots | 260 / 228 | 285 / 257 |
| Excalidraw | Rectangle pressed, then Selection pressed | 303 / 244 | 268 / 217 |

Eight of ten sessions completed both local checks. All 16 acknowledged
actions had one matching trusted event, none elsewhere, and the expected
value or ARIA change on the original connected node for that step.
The return resolves the current control independently. After each confirmed
forward change the previous pin was explicitly challenged: 8/8 rejected
with `request_executed=false` and unchanged witness. No unknown dispatch
was retried. Times are whole `state_act` round trips, not input latency.

**13/16 effects were inconclusive**: twelve clicks without an explicit
postcondition and the first Rakuten fill. Its live value was correct by
inspection time; the cause of the 18 s outlier and the earlier inconclusive
receipt is unknown. The other three edits were satisfied. The local witness
is later than capture, not evidence that the earlier verdict was wrong.

## Separate diagnostics

`python3 benchmarks/runners/active_crash.py --diagnostic` repeats only
Al Jazeera and Rakuten in four fresh sessions. Require a unique nonzero
box instead of a unique DOM label; permit center drift for preparation
to assess. Inspection found a zero-size and a 44 × 106 menu button.

- Al Jazeera: both opens received one trusted click, `aria-expanded`
  false → true, center hit → miss. Both close requests failed before
  dispatch after three preparation attempts each: another node covered
  the point. Both targets remained connected and expanded; zero trusted
  clicks anywhere during either refusal. No alternative point was tested.
- Rakuten: 4643 / 4524 and 4624 / 4567 ms. All four effects satisfied;
  the outlier did not repeat. All four diagnostic stale pins were rejected.

These are operator checks, not agent scores. Exact labels belong only to
the probe. No claim that these are the same nodes as the passive losses.
`state_find(role="canvas")` returned zero matches in Excalidraw; the
toolbar test establishes neither drawing nor absence of a canvas.
An ARIA transition alone cannot establish visible content, successful
login, data availability or business completion.
