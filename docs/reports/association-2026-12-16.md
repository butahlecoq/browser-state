# What must survive compression? (#94)

The [decision audit](decision-audit-2026-12-16.md) exhibited identical
first views with exchanged recipients. Keeping the two action IDs did
not preserve which item each action belonged to. Start with the narrow
question: **given an object and operation, is there exactly one associated
candidate in the observed scope, and if so which?**

## Result

[Association.lean](../../specs/paired/Association.lean) treats an association
as evidence supplied to the model, not an inference from proximity. Fix
the pin, object key, operation and evidence policy. A fragment contributes
positive candidate IDs and possibly unresolved coverage. An empty fragment
without a gap means known empty in its scope. Missing data must instead
contribute a gap. The following states are sufficient:

| Established distinct candidates | Gap | Current answer | Retain |
|---|---|---|---|
| Zero | No | Known empty | Empty |
| One | No | Unique `a` | `a` |
| Zero | Yes | Unknown | Empty + gap |
| One | Yes | Unknown | `a` + gap |
| At least two | Either | Ambiguous | Many |

Two known distinct candidates already refute uniqueness even with missing
coverage. Repeated evidence for the same identity does not. This summary
does not preserve which alternatives to show after ambiguity.

* `correct` checks the summary against membership in the original evidence.
  `partition`, `assoc`, `reorder` and `overlap` allow fragments to be
  combined in any order, with duplicate or overlapping evidence.
* `separate`, `minimal` and `reachable` show that **none of these states
  can be collapsed** when there are at least two possible IDs and exact
  answers must survive every additive continuation. With *n* possible IDs
  this gives 2*n* + 3 distinguishable states per key, not a byte estimate.
  The two unknown rows are the subtle case: add `b ≠ a` and one stays
  unknown while the other becomes ambiguous. A final verdict alone cannot
  replace the merge state.
* `allKeys` proves the boundary before the question is known. Two inputs
  sharing an exact resumable encoding must agree on the summary for every
  key. Shared dictionaries and implicit grouping are possible; keeping
  only independent inventories of actions and objects is insufficient.

## Limits and next falsification

The gap is sticky. A later page that **discharges** earlier omissions,
evidence replacing an old binding, a new observation or a new document
is not this merge operation. The result is neither a browser-side identity
check nor a claim about a hidden handler. A unique candidate does not grant
permission to act. A key is not a display string; homonyms need not be the
same object.

In the original 304 archived sessions, counting the first completed
navigation per session with the audit's `bindings` predicate, 123/125
table views exposed both item/code/action associations; two exposed text
without that full mapping. None of the 173 card views exposed both.
Six had no completed navigation. These are fixture-specific diagnostics,
not proof that these keys can be extracted reliably on arbitrary sites.

The next question is upstream: which **observed** relationships warrant
an association at all? A minimal negative control is to add an unrelated
neighbor, then exchange the two action owners without changing labels.
Require an explicit gap rather than a guessed owner when available
evidence no longer distinguishes the alternatives. Test against the
frozen positive pairs before considering a product change.

```bash
lean -DwarningAsError=true specs/paired/Association.lean
```
