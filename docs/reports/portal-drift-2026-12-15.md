# A click on the original option can change another field (#94)

**Both tools delivered six clicks to the original option that changed B
instead of A.** A separate preflight blocked the four with observable
relation changes. It also withheld some actions that would have written
to A. This is a designed counterexample set, not a production failure rate.

## Protocol

State `da10197`, [unmodified Browse 0.3.1](stock-pointer-2026-12-15.md),
fresh Chromium profiles, 1440 × 900. On loopback, resolve North once for
field A. Change the page between lookup and action, without refreshing the
pin or ref. The page records trusted clicks, object equality with the
original option and list, and the two final field values. Only the tool
click can write a field. A and B are operator intent and witness labels;
neither tool was told the intended recipient in the click request.
An acknowledgment is not a claim about that recipient.

Run `python3 benchmarks/runners/portal_drift.py swap` after building
`state-harness`; add `--guard` for the diagnostic. For stock use
`run(case, cli)` with a fresh dedicated profile. Each primary block used
State / Browse / Browse / State. A browser shutdown timeout after saving
cell 22 and two pre-navigation pairing failures interrupted the run.
Kept the saved prefix and resumed at the next unmeasured cell. Separate
guard block: two fresh State sessions per case. Checked 60 rows, two per
case and arm. No model or public site.

## Outcomes

Each entry repeated twice. A/B means exactly one trusted click and North
in that field only. Stop means no trusted click or field change.

| Change after lookup | State | Browse | State + external check |
|---|---|---|---|
| `stable` | A | A | A |
| `hidden` | Stop, no layout | Stop, hidden | Stop, not shown |
| `reopen` hide, force layout, show same nodes | A | A | A |
| `option` clone only the option | Stop, stale | A on clone | Stop, option lost |
| `list` replace list, move original option into it | A | A | Stop, list lost |
| `transfer` A loses reference, B takes it | B | B | Stop, unresolved |
| `swap` exchange only the two controls references | B | B | Stop, changed |
| `duplicate` another role has the list ID | A | A | Stop, duplicate ID |
| `missing` A loses reference, fixture falls back to A | A | A | Stop, unresolved |
| `redirect` handler closure changes, declarations unchanged | B | B | B |

All B writes had a positive click receipt and retained the original
field, list and option objects. The external check admits only the
original connected objects, nearest list membership, an expanded field,
option layout, one IDREF with one matching ID across all roles and one
declaring controller. It does not consult the handler or outcomes. One
extra isolated eval after mutation took median 7.67 ms (3.06–36.74 ms,
20 samples, concurrent local work). This excludes initial pinning, reads
for measurement and recovery. No estimate of native validation overhead.

The check withheld 14/20. Six of these had written A in the unguarded
State block: two via a new list and four despite ambiguous or missing
declarations. Four correct unchanged/reopened choices remained possible.
This argues for an explicit scoped intent rather than globally disabling
clicks without ARIA. No evidence that closing alone must expire a ref.

## Six additional sessions

Each command below ran twice in independent State profiles:

- `recover`: after a list replacement refusal, one refresh, a scoped DOM
  read, one stored find and another relation check enabled a new action.
  A changed once; no input preceded the refusal.
- `twins`: two visible North options, separate lists, same projected
  region. An exchange of declarations invalidated the pinned relation.
  Even after refresh the observer could identify the scoped DOM option,
  but exact MCP lookup returned two addresses. No ordinal guess or click.
  This tests addressability, not delivery of an old twin ref.
- `late`: a trusted pointerdown swaps the declarations. Preflight passed;
  B changed, and the post-action relation check saw the swap. Even a
  check immediately before pointerdown cannot rule this out.

The fixture has one document and light DOM. These observations justify
testing [#295](https://github.com/butahlecoq/browser-state/issues/295):
resolve a declared scope on demand and bind it during validation. A
permanent graph was not compared. Neither representation can guarantee
handler behavior. Check the original field after delivery; a mismatch is
not permission to replay the action.
