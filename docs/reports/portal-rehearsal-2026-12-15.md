# Can rehearsing an option click predict its recipient? (#94, #295)

**A fresh Chromium caught a hidden redirect when we gave it the same
hidden behavior. Matching HTML and field values did not establish that
assumption.** Compute scope for addressing; use a replica as a laboratory
control, not as authorization to act.

## Design

Run `cargo run -p state-eval --example portal_rehearsal` (append
`-- twins` for a single case). Local debug build on `d536065`, one
light-DOM data document per browser, no external traffic needed. The
example accepts no target URL. It uses the actual Rust capture, projection,
preparation and CDP executor, not a model or the MCP transport. This is a
new experiment, not a pooled extension of [the stock comparison](portal-drift-2026-12-15.md).

Intent: choose North in A. Both arms start with the same captured
document, use a unique projected field and nearest containing listbox,
and keep the original action. After the fixture stimulus, check a fresh
canonical capture for original field, list and option identity, membership
and list ID. Reject a replacement, never rebind it. Both use the normal
live click checks. Record trusted events and both primary field values
even after a refusal.

- **Scope** resolves a unique `aria-controls` token, unique target across
  all roles, sole declaring controller, expanded field and unique option
  within that list. Require the same binding on fresh resolution. No
  persistent graph, special popup epoch or pretense of atomic dispatch.
- **Rehearsal** uses the initial declared ID when available to identify
  a candidate; without it a unique candidate may still qualify. It does
  not require the declaration to remain valid. Launch a second fresh
  Chromium, independently resolve that candidate on the initial fixture,
  apply the stimulus and try the click there. Require acknowledgment and
  the transition from two empty inputs to North in A alone. Recheck
  retained primary objects, exact pre-click `outerHTML` equality and
  empty primary values before allowing the primary click. No cross-session
  node references. This is reconstruction by the evaluator, **not** copying
  a JavaScript heap, user session or backend. Matching stimuli give this
  method an advantage unavailable on arbitrary sites.

## Results

Scope / rehearsal / rehearsal / scope per row. 64 primary profiles plus
28 additional replica profiles. Each cell below represents both repetitions
unless split explicitly. A or B means one trusted click on the original
option in its original list and North in that field alone. Stop means the
policy withheld primary input; it does not mean a wrong write was inevitable.

| Stimulus | Scope | Rehearsal |
|---|---|---|
| Stable | A | A |
| Hide list | Stop | Stop (replica lacked layout) |
| Hide then reopen same objects | A | A |
| Replace option | Stop | Stop before replica |
| Replace list retaining option | Stop | Stop before replica |
| Transfer list to B | Stop | Stop |
| Exchange declared lists | Stop | Stop |
| Duplicate list ID on another role | Stop | A |
| Remove declaration, handler defaults to A | Stop | A |
| Hidden redirect in both | B once, one preparation timeout | Stop |
| Two simultaneous North options | A | A |
| Exchange declarations on those twins | Stop | Stop |
| Exchange on trusted pointerdown | B | Stop |
| Hidden redirect only in primary | B | **B** |
| Hidden redirect only in replica | A | **Stop** |
| No initial declaration, one North | Stop | A |

Both policies allowed 14/32 and withheld 18/32. Scope produced eight A,
five B and one visible-frame timeout after scroll, with no trusted event
in the timeout cell. Rehearsal produced twelve A and two B. In the 28
cells per arm **without deliberate divergence** rehearsal produced no B
writes. In both divergence directions the serialized markup and input
values matched. The hidden redirect changes only a closure. The first
direction defeats safety; the second defeats completion. The handler
fallback for absent declarations is a fixture choice, not a general rule.

## Cost and decision

Initial scope resolution on the in-memory projection took median 40 µs.
Median preflight was 14.892 ms for scope and 946.144 ms for rehearsal
across all cells. This interval starts after the primary stimulus, includes
recapture when a candidate exists and all replica work including startup
and teardown, and ends before primary execution. On just stable, reopen
and twins (six cells each), medians were 16.359 and 956.685 ms. No
claim about production latency or full task duration.

The scoped prototype distinguishes same-label options which previously
shared one MCP region. Its authority stops at the observed relation.
Rehearsal adds a behavioral test, but also a new assumption about identical
unobservable state. Neither approach can replace a separate observation of
the requested field after dispatch. A mismatch must not trigger a retry.
