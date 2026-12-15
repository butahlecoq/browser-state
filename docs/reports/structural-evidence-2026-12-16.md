# Does a local heading identify the recipient? (#94)

**No.** It can identify useful page context. On the controlled fixtures a
paragraph between the heading and form erased the Native heading hint.
A structural branch recovered it, but a button belonging to another form
made the recovered heading a misleading prediction of the recipient.

## What changed

Follow-up to the [first-view collision](decision-audit-2026-12-16.md).
The current `state-core` rule in `projection/action_context.rs` scopes a
non-legend heading to the next element sibling's subtree, with additional
section boundaries. A paragraph consumes the hint before the form. This
is an orientation rule, not the action's accessible name or a claim of
ownership. No product behavior changed in this study.

On `e66f154`, use 11 local layouts × two orders × two domains × English
and Simplified Chinese = 88 fresh sessions. Each has two native buttons
with identical names. Read the actual Native `action.heading` in the
first navigation. Separately, probe the DOM in an isolated JS world:

1. **Branch:** climb from each button until its parent would include the
   other button. Take a heading only if the resulting subtree has exactly
   one nonempty heading with layout and visible computed visibility.
2. **Description:** read a single explicit `aria-describedby` reference.
   The fixtures use unique IDs. This is description text, not ownership.
3. **Guarded:** withhold the branch title if the browser reports a form
   outside the branch or an explicit description conflicts or is missing
   its referenced text. Do not silently substitute the description.

Click the **first** action on the fresh pin regardless of the hypotheses.
Require acknowledgement, a satisfied text wait and one independent server
record. Reverse order to exercise the other option. All 88 records matched
their configured fixture behavior. The probe never uses button values,
URLs, expected names or HTTP receipts to select a heading. It is not a
production algorithm for arbitrary controls, accessibility trees or frames.

## Results

Each cell describes all eight trials of that shape. `=` means the text
matched the recorded recipient's item name; `≠` means it differed; `–`
means no hint. A mismatch does not mean the heading text was read wrongly.

| Layout | Native heading | Branch | Description | Guarded |
|---|---|---|---|---|
| Heading immediately before form | = | = | – | = |
| Paragraph between heading and form | – | = | – | = |
| Paragraph and nested wrappers | – | = | – | = |
| Unrelated heading outside both cards | – | = | – | = |
| Second heading inside each branch | – | – | – | – |
| Headings outside both branches | – | – | – | – |
| External headings explicitly referenced | – | – | = | – |
| Description names the other item | – | = | ≠ | – |
| Button associated with opposite form | – | ≠ | – | – |
| Exchanged headings | – | ≠ | – | ≠ |
| Server swaps the recipient | – | ≠ | – | ≠ |

The last row and the paragraph row serve identical HTML on the same URL.
All eight pairs had equal parsed first views **and** equal probe outputs,
yet opposite server records. This limits even a perfect client-side
reconstruction. The external form case is different: a browser-observable
contradiction was available, and checking it avoided the misleading hint.
Withholding on description conflict also lost eight coincidentally correct
matches. Do not pool deliberately constructed counterexamples as an error
rate on real sites.

## Decision

Test a small **context** addition, not an inferred target: preserve the
original name and show a scoped heading separately. Withhold conflicting
evidence from an unqualified heading. Compare identical pages with and
without that context on reads as well as writes, and count unauthorized
submissions, completion and calls through the final answer. A closer
text match alone does not establish a model benefit or warrant dispatch.

```bash
cargo build --locked --release -p state-harness
python3 benchmarks/runners/structural_evidence.py target/release/state-harness
```

The runner prints counts only, in `same/different/absent` order. No model
calls, external submissions or artificial delays.
