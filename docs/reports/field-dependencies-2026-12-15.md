# What does a copied value establish? (#140)

[`FieldDependencies.lean`](../../specs/paired/FieldDependencies.lean) models
one declared pair of distinct physical bindings within a run. The observer
must map each original pin to an exact admissible string or `none`. A new
lookalike does not populate the old pin. A lost observation must contribute
a gap. The proof does not establish that a browser adapter meets these premises.

| Question | Evidence needed |
|---|---|
| Does the destination match the snapshot? | Original source and current destination |
| Are the fields equal now? | Both values from one current sample |
| Were they equal at every supplied check since copying? | Nonempty history including the last required check, without mismatch or gap |

`transfer` shows that given a matching snapshot, current equality holds
exactly when the current source still matches the original source. Both
fields changing together can also preserve current equality while breaking
the snapshot. Neither property proves where a value came from. Native
`value_from` remains an explicit snapshot transfer.

## What to retain

For **one fixed pair**, accumulate two independent flags per monitoring
interval: `conflict |= different` and `missing |= gap`. A later match
clears neither. `faithful`, `step` and `sound` prove that this update
recovers both history questions and that a clean nonempty history means
every supplied check matched. `reachable` and `one_bit_insufficient` show
why one bit cannot answer both, even given a successful latest check.
One bit would suffice for a simple all-passed decision. The bound excludes
pin storage, the snapshot, provenance, sample IDs and recovery diagnostics.

## Chromium mechanism check

Local debug `state-harness` at `bbb97ae`, four fresh page navigations in
one stdio session, no model. Start with source `a` and empty target. Fill
via `state_act(value_from=source_action_id)`, then click a fixture button
three times. In the first step optionally change the source to `b`; in
the second restore `a` and optionally detach the target; in the third
restore the original target object. After each action use `next` and
`state_read` on the same state to inspect both available input values.
The fixture retains the actual objects; an absent input counts as a gap.

| Change source | Detach target | After copy | Step 1 | Step 2 | Step 3 |
|---|---|---|---|---|---|
| No | No | equal | equal | equal | equal |
| No | Yes | equal | equal | gap | equal |
| Yes | No | equal | different | equal | equal |
| Yes | Yes | equal | different | gap | equal |

These are observed fact sequences, not an implemented monitoring API.
`no_future_oracle` allows unrestricted changes after a check: identical
histories can precede different values at dispatch. A clean history cannot
authorize a write on its own or prove continuous equality between samples.
An independent application receipt is still needed for a submission claim.
