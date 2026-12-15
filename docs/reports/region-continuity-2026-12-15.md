# What survives an opener click without ARIA? (#94)

State `260e31a` vs [stock Browse 0.3.1](stock-pointer-2026-12-15.md),
same verified npm binary. Operator evidence, not agent scores. Only local
fixtures and public documentation. No production changes.

## Eight loopback pairs

Fresh Chromium per arm, one pair per row, alternating first arm starting
with State. Exact Origin textbox then North button, or cell 17 in May.
Resolve via State find or stock snapshot then ARIA. No page JS for input;
the fixture writes only on trusted events. The independent observer pins
original objects and parents before opening. It counts newly shown elements
whose immediate parents are not also newly shown (client rect and CSS
visibility/opacity checks, **not** hit testing). It does not choose a ref.
Both arms retained focus on Origin after opening in every row.

| Case | Top gains in both observers | State value recipient | Browse value recipient |
|---|---|---|---|
| inline | original sibling, same parent | Origin | Origin |
| move | original sibling moved | Origin | Origin |
| clone | unseen object | Origin | Origin |
| new | unseen object | Origin | Origin |
| parallel | two moved; one former sibling | Origin | Origin |
| foreign | moved from other field | Other | Other |
| redirect | original sibling moved | Other | Other |
| calendar | original sibling moved, two tables | no direct ref | Origin = May 17 |

`new` inserts a previously disconnected object. A snapshot cannot infer its
creation time. The parallel distractor has a different button label. The
observer can distinguish the two prior parents even without the labels.
Both tools clicked the unique North in the foreign and redirect cases.
Former sibling evidence would exclude foreign here but also lose valid
clone/new cases. Move and redirect share the same measured transition.
Focus, visibility, reparenting and common ancestry do not prove recipient.

## Where State loses the address

Eight additional local Chromium runs through the Rust adapter, canonical
state and executor. Compare retained NodeRefs and parent edges across two
complete DOM/layout captures, counting positive-area gains. This differs
from CSS visibility, but yielded the same root counts and movement classes
in these fixtures. No JS observer in this arm.

On the calendar, both non-ignored AX cells named `17` had distinct DOM
`TD` nodes with positive layout area. Neither had a projected action.
State find exposed a single generic click named `April 16 17 18 May 16
17 18` on the delegated listener. Clicking its center would not express
the requested day. Browse ARIA provided a cell ref under the May table;
the resulting value confirmed the choice. This is a projection/addressing
gap, not missing capture. An AX cell alone does not establish clickability.

## Public operator diagnostics (not paired trials)

- [Element Select](https://element.eleme.io/#/en-US/component/select):
  State opened Basic usage → Select (readonly, no `aria-controls`).
  Two runs found five newly shown roots including one original div moved
  from a common ancestor three edges away. Four unrelated gains also shared
  ancestors. In the second run, refresh and `role=listitem`, `action=click`,
  `name=Option2` returned one visible choice. The original input property
  became Option2. No `value="Option2"` input attribute was found.
- [Element DatePicker](https://element.eleme.io/#/en-US/component/date-picker):
  Pick a week produced a previously unseen panel. For the range example
  choose the `-` wrapper action in the entity with case-exact Start Date.
  Six gains after refresh, two unseen, one containing two tables. October
  and November 2010 each had a visible 17. State exposed ancestor clicks,
  no exact day click. No date was submitted.
- [flatpickr](https://flatpickr.js.org/examples/): first readonly Select
  Date.. example, one retained gain without a changed parent or a common
  ancestor below body. Two laid-out spans had the same full date label.
  No exact day action among the returned results.
- Stock Element diagnostics: two pairing failures before navigation on
  separate ports. On the original relay the first Start Date click was
  blocked by a dialog. Two fresh attempts opened the range via ARIA.
  Both `cell "17"` lines lacked refs, including in an unfiltered ARIA
  snapshot with both month headings. On Select, three opener clicks
  succeeded but the immediate observer counted zero gains. One later
  sample after the current finite animations settled counted four, no
  moved root. ARIA showed `listitem: Option2` without a ref; default
  snapshot search missed it. No successful public Browse selection inferred.

## Reproduction

```sh
cargo build -p state-harness
cargo build -p state-eval --example region_continuity
python3 benchmarks/runners/region_continuity.py
python3 benchmarks/runners/region_continuity.py --canonical
```

For stock use `region_continuity.run(case, cli)` inside a fresh paired
session. Public diagnostics used the same `PIN` (replace FIELD with the
example input) and `DIFF` around ordinary ref clicks. Sampling times,
routes and animation state differ; do not compare latency or pool outcomes.

Next experiment: request a bounded descendant address with explicit
structural context, validate both the original descendant and its enclosing
context, and measure the actual field effect. Challenge with inert tables,
swapped headers, recycled cells and delegated handlers. Keep transition
evidence distinct from declared control and from authorization to send.
