# Diffs: state, observation patch, rendered snapshot

Issue: [#81 S6.51](https://github.com/butahlecoq/browser-state/issues/81)

Three different things can be called a “diff”. They are not interchangeable.

| Layer | What changes | Base | Consumer |
|---|---|---|---|
| State diff | canonical facts/entities/actions between two `state_id`s | state | engine/debugger |
| Observation patch | delivered records between two `observations` | `from_observation` | `ObservationStore` / context |
| Rendered snapshot diff | display lines of a page outline | previous snapshot of the same tab/document and options | the model reading `snapshot(diff: true)` |

The repo has an observation patch engine. Browse has rendered snapshot diffs.
Neither is a canonical state diff.

## Browse `snapshot(diff: true)`

Local page with a table row changed from `Rangers | 36` to `Rangers | 37`:

```text
      row "Team | Wins"
-     row "Rangers | 36"
+     row "Rangers | 37"
1 addition, 1 removal, 5 unchanged
```

The full snapshot was 156 bytes; the diff output was 109 bytes. Browse includes
the table header row as context, compares displayed lines, and requires the same
tab, document, and snapshot options. It is a read-only rendering; it does not
produce an applicable patch or state ids.

Raw:

- `docs/reports/browse-snapshot-diff-before-2026-12-04.txt`
- `docs/reports/browse-snapshot-diff-after-2026-12-04.txt`

## Repo observation patch

The same kind of table-row change through `state_core::patch::diff`:

```text
table patch: 527 bytes, 1 ops; full: 958 bytes
```

The patch is a JSON `Patch` with `from_observation`, `to_observation`,
`from_state`, `to_state`, `scope`, semantic/layout flags, and a `PatchOp::Upsert`
for the changed row. It is larger than browse's line diff because it carries
identity and application metadata, but it is still about half of the full
observation (527 vs 958 bytes) and can be applied and verified by
`ObservationStore`.

The test is `crates/state-core/tests/patch.rs::table_row_patch_is_smaller_than_the_full_observation`.

## Why our patch is an observation patch

The patch base is `from_observation`, not merely the previous `state_id`. A
client holds a delivered observation; a patch must update exactly that
representation. Applying it is checked against a full materialization, and a
lost base or a cheapness limit falls back to a checkpoint
(`max_patch_bytes = 8 KiB` by default).

A canonical state diff would be a different artifact: it would compare facts,
entities, and actions before projection. That is useful for debugging and
topology experiments, but it is not what the agent context holds.

## What is not exposed

The MCP bridge does not currently offer `state_observe diff=true` or a
`state_diff` tool. The engine and `ObservationStore` support patches; the agent
still receives full/compact observations. Exposing a patch without a
client-held base would invite stale patches, so a future tool must carry the
base observation id and require a checkpoint fallback.

## Recommendation

- Keep the **observation patch** as the delivery-level delta.
- Do not call it a state diff.
- If we expose diffs to the agent, start with an optional `diff` on
  `state_observe` that returns the patch only when the caller holds the previous
  observation, plus a checkpoint fallback; measure context savings on a real
  page change.
- Browse's rendered snapshot diff is a useful comparison point, but it is a
  line diff, not an applicable state update.
