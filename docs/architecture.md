# Architecture

This document records the boundaries and invariants that the code must keep.
It is subordinate to [`spec-v0.1.ru.md`](spec-v0.1.ru.md); when they disagree,
the specification wins and this document is corrected.

## Components

| Component | Responsibility | Must not |
|---|---|---|
| `BrowserAdapter` | Enumerate targets/frames, capture DOM/AX/layout, deliver known events, validate and dispatch input | Leak WebSocket/`chrome.debugger`/MCP types into the core |
| `StateBuilder` | Turn adapter observations into an immutable `CanonicalState`; record intervals, epochs, and races | Claim a globally atomic snapshot |
| `CanonicalState` | Versioned facts: DOM forest, AX forest, layout, scope status | Mix identities from different documents or epochs |
| `QueryEngine` | Evaluate structured predicates over known facts in three-valued logic | Click, scroll, focus, or trigger new capture |
| `SemanticProjector` | Deterministic regions, entities, facts, action descriptors, provenance | Use a separate LLM or depend on storage backend |
| `ObservationStore` | Materialized agent view: delivered scopes, fields, versions, delivery sequence | Treat delivery as model comprehension |
| `Executor` | Validate action context, hit-test, dispatch input, report dispatch/effect separately | Retry a side-effecting action after an unknown outcome |
| `TraceRecorder` | Capture inputs, decisions, costs, transitions, and oracle results | Put oracle data into the agent context |

Data flow: adapter → `StateBuilder` → `CanonicalState` → (`QueryEngine`,
`SemanticProjector`) → `ObservationStore` → state API → agent → `Executor` →
adapter. `TraceRecorder` observes every boundary.

## Identity model

| Value | Scope | Rule |
|---|---|---|
| `state_id` | Engine | Immutable logical version; reads pin to it |
| `observation_id` | Agent session + page | Base for deltas and context recovery |
| `connection_epoch` | Connection | Reconnect invalidates old routes |
| `document_epoch` | Frame | New document/ambiguous restore invalidates node refs; same-document URL changes do not |
| `node_ref` | Target + frame + document epoch | Valid only while runtime-node continuity is provable |
| `entity_ref` | Projection | Semantic identity; never proves DOM identity |
| `binding_revision` | Entity ↔ nodes | Changes when a virtual row reuses a node |
| `action_ref` + `action_revision` | Action | Material context is re-checked before dispatch |
| `snapshot_index` | One `state_id` | Topology position only; never an action target |

A virtualized row is the canonical trap: the same DOM node can become a different
business row. Keeping `node_ref` must not keep `entity_ref` or
`action_revision`.

## Invariants

1. **Pinned reads.** `expand`, `query`, and `read_batch` never trigger capture or
   mutate the browser. Missing fields return `NEEDS_OBSERVATION`.
2. **No false freshness.** A dirty or unobserved scope is never rendered as
   fresh. Unknown counts are `unknown`, not `0`.
3. **No false completeness.** `complete_in_scope` covers declared fields inside
   the captured scope only — not the application, the server, or unmounted rows.
4. **No silent generation mixing.** Nodes from different documents, frames, or
   connection epochs are never joined by coincident indices.
5. **Conservative action identity.** Removing and recreating a visually identical
   control does not transfer the old `action_ref`.
6. **Material-context validation.** Action checks compare role, name, entity,
   field/value, and declared preconditions — not the whole page version.
7. **Two result axes.** `dispatch_status` (`not_sent`, `sent`, `acknowledged`,
   `unknown`) and `effect_status` (`satisfied`, `unsatisfied`, `timeout`,
   `inconclusive`) are independent.
8. **No blind retry.** A lost response after send is `unknown`; the core observes
   before deciding.
9. **Backend independence.** Flat and BP produce identical logical queries,
   projections, and refs for the same input and configuration.
10. **Delta equivalence.** Applying a patch to the previous materialized
    observation equals a full projection of the new data in the same scopes.
11. **Unknown is first-class.** Predicates use Kleene logic; a negative result is
    conclusive only with full coverage, finished traversal, and no unresolved
    candidates.
12. **Reachability.** Every captured node is reachable through full expansion or
    carries an explicit exclusion reason. No hidden heuristic filtering.

## Scope and freshness

`ScopeStatus` carries source, capture interval, `Coverage`, `Freshness`, and
`Consistency`. The valid combinations are per scope and per data kind:

- `Coverage`: `unobserved`, `partial`, `complete_in_scope`, `unsupported`.
- `Freshness`: `observed`, `dirty`, `unknown`; the first two carry a check time.
- `Consistency`: `best_effort`, `drift_checked`.

`hidden`, `offscreen`, `disabled`, AX-ignored, detached, and unobserved are
different facts, not one boolean. The current crate models presence, visibility,
viewport position, and AX participation separately. `disabled` is a tri-state
fact once canonical state lands.

## Topology

The primary topology is a forest of normalized DOM trees from `DOMSnapshot`,
one root per captured document, with a synthetic root only for core navigation.
The iframe → child-document link is explicit. Shadow DOM follows source
flattening; host/slot links are kept separately when available.

AX is a separate forest with its own parent links and AX-to-DOM links. AX-only
nodes stay AX-only and never receive a fabricated DOM identity.

Flat and BP implement the same `Topology` operations: `parent`, `children`,
`descendants`, `subtree_range`, `ancestor`, traversal. `snapshot_index` values
and helper refs do not depend on memory layout.

## API envelope and errors

Every state read returns `state_id`, `observation_id`, `scope`, `coverage`,
`freshness`, `truncated`, `omitted_reason`, `next_cursor`, and a budget estimate.
Budgets apply to whole records; required identifiers and incompleteness markers
are never truncated. If the envelope itself does not fit: `BUDGET_TOO_SMALL`.

Cursors are opaque and bound to state, scope, query, projection version, and
order. Errors: `READ_EXPIRED`, `CURSOR_MISMATCH`, `BUDGET_TOO_SMALL`,
`NEEDS_OBSERVATION`, `RESYNC_REQUIRED`, `UNSUPPORTED_CAPABILITY`,
`STALE_TARGET`, `BINDING_CHANGED`, `PRECONDITION_CHANGED`, `NOT_ACTIONABLE`,
`AMBIGUOUS_TARGET`.

## Workspace layout (target)

```text
crates/
  state-core/       canonical state, query, projection, observation store
  adapter-api/      transport-neutral adapter trait and capability report
  adapter-cdp/      direct CDP adapter (or a thin browse adapter if the spike wins)
  state-cli/        local harness and MCP-facing tool surface
  eval/             TaskSpec runner, replay, oracle, reports
```

Only `state-core` exists today. The adapter decision is direct CDP, recorded in
[ADR 0001](adr/0001-adapter-choice.md); browse cannot expose the raw snapshot and
event stream required by Stage 1 without modifying browse itself.
