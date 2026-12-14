# Compact control previews: read addresses and action arguments

[#265](https://github.com/butahlecoq/browser-state/issues/265) follows
the [cross-domain block](multilingual-qa-2026-12-14.md). In the original
MAPS trace, the model tried `action_id=41` on a preview with `entity=41`
and no action reference. The call failed. `state_find` then returned
`action_id=29`. The first page of actions was dominated by navigation;
the control itself was already visible in `controls`.

At `805d440` a preview links directly to the unique action on the same
entity root. Neither a descendant nor a similar label suffices. Native
selects can show exact label/value pairs. The shared budget admits
whole observed lists only; the count on its own does not license a guess.
The cap still governs page-order lines, and preview references never
bypass state pinning, validation or dispatch checks.

## What was available without another lookup?

Separate managed Chromium probes, no model. One compact `state_navigate`
and one immediate `state_observe` if fewer than two actions were returned.
Counts are availability, not agent use or independent successes.

| Page | Previews | References | Also on action lines | Choices |
|---|---:|---:|---:|---:|
| RAIL | 0 | 0 | 0 | 0 |
| FINANCE | 13 | 12 | 6 | 0 |
| RECIPES | 3 | 0 | 0 | 0 |
| MAPS | 20 | 12 | 3 | 21 |
| VIDEO | 2 | 2 | 2 | 0 |

RAIL still showed one action after that refresh; presentation cannot
recover controls not yet captured. On MAPS the 17-option type list and
128-option publisher list were reported by count only. In a separate
fresh MAPS probe the operator used the reference and value directly from
the first response: navigate → select `España` (value `1`, action 29).
Dispatch was acknowledged, effect satisfied, and selection evidence
reported `España`. No search, page script or extra observation was needed
for this one selection. The dependent list was not yet evidenced.

## Agent comparison protocol

```sh
cargo build --locked -p state-harness
python3 benchmarks/runners/live_feedback.py run \
  --suite benchmarks/tasks/qa-domains-v1.json --tasks RAIL FINANCE MAPS \
  --out "$NEW_DIRECTORY"
```

Use the same dedicated browser setup, limits and frozen English prompts
as #261. Compare all attempts to the corresponding historical subset
without pooling series. RAIL and FINANCE also have forms; MAPS is the
motivating task. The subset changes MAPS arm order. The decoder change
in #263, live site variation, model variability and one attempt per arm
preclude attributing wall time differences to the new preview.

## Result: no aggregate call saving

All three tasks passed in both arms in both blocks. The clean `805d440`
run had six valid attempts and no recovery. State calls stayed at **49**.
Stored lookups (`find`, `expand`, `entities`, `read`) went from 15 to 16.
Neither adoption nor a speedup follows from the operator probe.

| State task | Steps old → new | MCP calls | Lookups | Eval | Tool errors | Recorded tokens | Seconds |
|---|---:|---:|---:|---:|---:|---:|---:|
| RAIL | 20 → 17 | 21 → 17 | 5 → 4 | 0 → 4 | 0 → 1 | 72080 → 46028 | 86.105 → 83.076 |
| FINANCE | 13 → 22 | 13 → 21 | 6 → 7 | 1 → 0 | 1 → 1 | 40573 → 69689 | 69.030 → 129.743 |
| MAPS | 16 → 12 | 15 → 11 | 4 → 5 | 3 → 0 | 2 → 0 | 30615 → 37471 | 55.238 → 53.047 |
| Total | 49 → 51 | 49 → 49 | 15 → 16 | 4 → 4 | 3 → 2 | 143268 → 153188 | 210.373 → 265.866 |

External Browse on the same subset: 60 → 91 steps, 60 → 88 calls,
21 → 24 evals, 2 → 3 tool errors, 121558 → 141504 recorded tokens,
253.702 → 605.980 seconds. FINANCE alone took 410.745 seconds in the
new Browse block. Keep it in the total.

- MAPS asked for the default full view, expanded the region and used
  action 29 with the label. No compact preview appeared anywhere in this
  trace, so the four fewer calls cannot be credited to this change.
- RAIL's first compact navigation had no previews. A second had 14 but
  only three root references. Neither station action was among them;
  the agent found both via `state_find` and batched the fills.
- FINANCE started with a full view, inspected entities and clicked a menu
  control. A second navigation requested compact delivery with 12 action
  references. The next batch included previewed fields. This is compatible
  with use, not proof the agent relied on the preview.

This feature makes a direct action possible on some compact views, not
on all composites or during loading. A future controlled delivery comparison
should hold the requested rendering mode constant and measure how often
the first usable observation actually exposes the chosen action.
