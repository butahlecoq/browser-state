# Do observation diffs help the agent? A negative text-diff result

Issue: [#82 S6.52](https://github.com/butahlecoq/browser-state/issues/82)

## Byte savings are real

| Measurement | Diff | Full | Saving |
|---|---:|---:|---:|
| Our observation patch, table row | 527 B | 958 B | 45% |
| Browse rendered snapshot diff | 109 B | 156 B | 30% |

The byte-level patch is promising. But bytes are not task speed.

## Agent-level text diff

We tried a rendered `difflib` observation diff in `structured_probe` for B1:

- first turn full;
- later turns only unified `+/-` lines plus a list of current action ids.

The attempt failed:

- 12 actions in 209 s, then the model call exceeded the 90 s turn timeout;
- no answer;
- the prompt contained the same change in multiple sections (`ACTIONS`,
  `CONTROLS`, `DATA`) and a list of ~200 action ids;
- the diff was not smaller in practice, and the model spent its turn reconciling
  duplicated lines.

The full-observation B1 series at 240 s is 3/3. The text-diff attempt is a
regression, not a speedup.

The experimental flag was removed; it is not landed.

## Why the text diff hurt

1. **Duplicate sections.** Our observation renders actions, controls, and data
   separately. A line diff repeats the same semantic change in each section.
2. **Action-id list.** To keep visible-action admissibility, the diff carried a
   large current-id list; that list is almost as costly as the action lines.
3. **Reconciliation cost.** The model had to merge a diff against history while
   choosing an action, instead of reading one self-contained observation.
4. **No application semantics.** A line diff does not tell the client which
   records changed, which were removed, or which base it belongs to.

## What this means

- A rendered line diff is **not** the right delivery for our state surface.
- The observation patch is the right layer, but it must be delivered as a
  compact record-level patch with a held base and checkpoint fallback, not as a
  text diff.
- The primary goal is task speed. There is currently **no evidence** that
  diffs improve it; the naive version makes it worse.

## Next proper experiment

1. Add an optional `state_observe diff=true` backed by `ObservationStore`, with
   `from_observation`, patch ops, and checkpoint fallback.
2. Render the patch compactly (`upsert` rows, `remove`, `frontier_changed`) and
   keep the current action ids only when they are unchanged.
3. A/B B1 with 3 repetitions at 240 s: success, wall, tokens, expansions.
4. Keep full observations as the default until the A/B shows a speed win.
