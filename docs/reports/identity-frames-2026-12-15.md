# What survives a rerender? State and stock Browse (#94, #93)

**State rejected a replacement that Browse clicked. Both clicked the
original anchor after its destination changed.** In frames the main
difference was parent visibility: State could edit a same-origin child
even behind an opaque parent overlay. Browse refused that edit.

## Design and reproduction

State `129cb38` vs [stock Browse 0.3.1](stock-pointer-2026-12-15.md)
with the same release artifacts and a dedicated relay (19996, then
19995 with separate HOME). Chromium 155.0.8059.84, fresh profiles,
1440 × 900 in all 44 measured cells. Two blocks in the order below,
alternating arms per case, State first for move, reversed in block two.
Keep local conformance and real sites separate. No model or task scores.

```sh
cargo build --locked -p state-harness
python3 benchmarks/runners/identity_frames.py clone
python3 benchmarks/runners/identity_frames.py clone --browse /path/to/stock/browse
```

Use one case per fresh dedicated profile; discard the profile afterward.
Keep raw output private. State uses stored `find`, Browse snapshot find
then ARIA fallback if necessary. Only tool actions dispatch input.
An initial frame instrumentation attempt read a page-world global from
isolated JS (Browse null, State parser exception); both cells were
unobservable. Restarted that section with DOM evidence. Two Browse pairing
failures before navigation interrupted block two; resumed at the unstarted
cell. No replacement of measured failures.

## Local identity controls

Resolve the original link once. Between observation and click change
only the local fixture through isolated eval, without another capture.
The fixture cancels navigation and records trusted click target identity,
text and fragment in the title. No inference about actual destination
loads. Each outcome below repeated in both blocks.

| Case | State | Browse |
|---|---|---|
| `move` CSS position | original hit | original hit |
| `clone` exact replacement | stale, no click | **new object hit** |
| `destination` only `href` changes | **changed fragment hit** | **changed fragment hit** |
| `reorder` move sibling before target | original hit | original hit |
| `rename` change visible name | refused, no click | refused, no click |

After both State clone refusals one refresh and one find exposed a fresh
address. No automatic retry. Browse's [refResolve](https://github.com/anomalyco/browse/blob/v0.3.1/rust/crates/browse-page/js/helpers.js)
can resolve a unique substitute after detachment. That policy differs
from the State invariant; these runs did not exercise ambiguous matches.
Changing `#original` to `#changed` kept the node, role and name. The
current material check does not bind link destination. Track [#289](https://github.com/butahlecoq/browser-state/issues/289)
before generalizing to resolved URLs or handler intent.

## Local iframe controls

One inset child with a textbox and a button. Resolve the field, fill
`sample`, then resolve the button independently and click. The child
reports trusted input and button clicks via postMessage, checked by source
in the parent. Parent clicks recorded separately. Read after each step.

| Case | State | Browse |
|---|---|---|
| `same` same origin | Both addresses, input 2/2, clicks 0/2 (unsupported coordinates) | Input and click 2/2 each |
| `cross` 127.0.0.1 parent, localhost child | Partial, no child addresses, no input or click | Input and click 2/2 each |
| `overlay` same origin, opaque fixed parent cover | Input **2/2** and satisfied value checks, clicks refused | Both addresses but both operations refused in both runs |

No parent clicks observed. Verified focus and value are not evidence of
pointer reachability. This is a risk for user-like QA even if focus-based
editing is intentional. The comparison covers one child level, not arbitrary
frame chains. Supporting clicks requires route and epoch continuity, mapping
through frame geometry and checking the owner in each parent. A child-local
hit alone would miss the overlay.

## Public roots

- `selenium` — both found the named submit button inside the public
  Selenium iframe fixture twice. Read only.
- `tryit` — W3Schools HTML form editor: the child input existed in all
  four sessions. State found a fill address twice under partial coverage.
  Browse exact textbox lookup missed twice. A follow-up showed source
  code rather than a textbox in both default and ARIA searches. This is
  a lookup result, not a claim that Browse cannot address that frame.
- `maps` — Librería Desnivel, España then Pirineos, no submit. Both
  selected the country twice. Browse could request the dependent choice
  by label and reached it twice. In one run the original dependent select
  still had zero options immediately after the country receipt. State
  needed an exact option value from its stored observation. Neither run
  supplied it at the next lookup, so the operator sent no second action
  despite the independent live check seeing 27 options. Two **separate**
  State diagnostics found one control but no delivered option domain;
  one `state_observe(refresh=true)` exposed 27 choices in each, then both
  selected Pirineos. Original objects were retained. No timing guarantee:
  Browse takes a fresh snapshot and its label-based input contract differs.

Public pages were not rewritten. Their outcomes do not estimate how often
controlled identity or frame failures occur on production sites.
