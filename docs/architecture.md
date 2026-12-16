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
adapter. `TraceRecorder` observes every boundary. Inside the bridge,
`BrowserSession` composes `TabLease` (owned target) and `ObservationLedger`
(state, projection, context, binding, registry); a tab switch resets the ledger
and keeps observation and state ids monotonic. A successful capture replaces
one `ObservationRecord` and returns the previous record for delta and effect
checks. A failed post-action capture has no destination record: a requested
delta requires a checkpoint, even when the previous record is still held.

The capture envelope owns its input through builder acceptance. The returned
observation and its build outcome share the immutable DOM and AX forests for
that version only. The CDP accumulator keeps target-local ranges into a
single ordered AX vector. Parent resolution and link audits stay scoped;
neither an equal backend ID on a different target nor an old document index
can identify a new node. Ledger search scores an entity once, then its
actions, using their IDs and checking ownership. The delivery cap is applied
after matching. No cached match or observation crosses a capture boundary.

`ToolDeclaration` pairs each advertised definition with its handler. Both
catalogs use the same top-level object, property-name and enum checks;
handlers decode values and enforce tool-specific constraints. In compat mode,
`within` supports only `body`, and `waitUntil=settle` uses the session's
bounded wait and reports `wait_status`. `snapshot.rs` renders the browse-shaped snapshot from the same
`SnapshotView` as `state_snapshot`. A session never reissues a browse handle;
resolution requires the current state even after a native tool call. Tab resets
expire the registry's bindings but retain its token sequence. A saved cursor
therefore remains `READ_EXPIRED` after another tab issues a continuation.

`ActionTransaction` pins one observation for both single and batch dispatch.

The state MCP checks a supplied `state_id` before entering the handler.
On mismatch `session/recovery` inspects the current ledger without a
capture, cursor allocation or journal access. An absent, dirty, gapped or
failed navigation record requires explicit refresh. A failed capture
also suppresses recovery suggestions until a commit, even though the
original pin stays available for journal lookup. An observed record
can identify the current state and observation, preserving partial
coverage. Only stale action requests receive a bounded page-order sample
of current actions, never a mapping from old IDs. This sample is not a
page delivery or an acknowledgment. `request_executed=false` concerns
only the rejected call; a prior unknown send remains unknown.

The executor journal key identifies the state, action, operation and inputs,
independently of the tool and batch position. After a capture failure, replaying
the same input on that state returns the journaled outcome. Batch verification
matches the original node ref and action kind in the next projection; a local
action id alone cannot establish continuity.

An ordered `state_act_batch` is an explicit caller request, not a claim
that effects commute. Distinct actions and non-overlapping DOM owners
cannot rule out a handler that edits a peer. Do not infer a batch from
separate goals, reorder writes or suppress intermediate decisions.
Same-version stored reads can be combined with `state_read.entity_ids`
because they have no browser transition. See the [independence
experiment](reports/independence-2026-12-13.md).

Captured `current_value` is distinct from markup defaults. For text entry
CDP reads the sparse input/textarea properties from the existing snapshot;
an explicit empty value is known, missing or withheld data is not. Password,
hidden, file and credential/payment autocomplete fields do not supply this
property. Projection and material validation use the live property. Batch
fill verification requires the original node and matching current text;
substring presence cannot prove an insertion without the selection.

`session/evidence.rs` evaluates the prepared action against the pinned
observation and the existing final capture. Single and batch use the same
comparison. `evidence.from_observation_id` and `to_observation_id` name
observations, not state IDs. All dispatched items in a batch share the same
endpoints, so a change cannot be attributed to an individual item by timing.
URL, title and original-control changes are observations, never sufficient
to verify an action. A click, press or insertion without a predicate stays
`inconclusive`, even if `control` reports a checkbox transition.

For fill and select the `value_equals` predicate compares the prepared
value (canonicalized for select) with a fresh, directly observed property
on the original node and action kind. `satisfied` and `unsatisfied` apply
at capture time only. A matching value does not prove causation or application
completion. Partial coverage is disclosed and can support a direct field
observation, not a claim about missing nodes. `observed_value` is limited
to 128 Unicode scalar values **after** comparison; `value_truncated` flags
an omitted suffix. `source` records the projected fact provenance.

For a native single select, Chromium's existing `optionSelected` snapshot
column identifies the live option, independently of the markup default.
The adapter records its document-local backend ID on the owning select
(direct child or via an optgroup). Exactly one live option with an explicit
`value` supplies a scalar, including `""`. Absent or malformed observations,
withheld inputs, multiple selects, conflicting rows and implicit text values
remain unknown. The same property participates in material validation.

`evidence.selection` identifies the final action, its bounded name and
optional heading and selected label. Option identity, not first matching
value, resolves duplicate values. A label outside the projected option
domain is omitted. Labels are limited to 128 Unicode scalars with
`label_truncated`; names longer than 128 are omitted. Only the full live
value feeds `value_equals`. A label, heading or preview never verifies a
predicate. A replaced select cannot inherit the original action.

`selection_changes` uses the shared capture guards below and names both
observations. It reports at most three other surviving single selects with
different known scalar values. Each `from` and `to` must fit in 128
scalars; overlong pairs and extra candidates count toward `omitted`.
Batch targets with dispatched attempts have per-item evidence instead.
Neither ordering nor proximity establishes a dependency between fields.

`gap` reports `capture_failed`, `unobserved_scope`, `not_fresh`,
`dispatch_unknown`, `target_unavailable`, `value_unavailable` or
`no_postcondition`. Missing changes do not mean the page was unchanged.
Missing or masked properties, including native selections without live
value evidence, are not inferred from markup. A failed capture has no
destination observation. Rejected and skipped items have no evidence.
No evidence path performs a browser read, wait or retry.

### Local assertions

`expect.same_value` compares two distinct original entities using their
physical node refs, roles and direct live string values, with no text
fallback. For example, `state_wait` can check a copy against its source:

```json
{"state_id":4294967297,"expect":{"op":"same_value","entity":7,"other":9}}
```

`DependencyHistory` tracks two sticky bits per equality leaf, indexed by
the same depth-first order as `basis`. The session records the stored pin
for waits and every evaluated refresh for waits and actions. Failed checks
mark all monitored leaves missing. It never retains field contents, changes
the wait stop rule, requests another capture, or authorizes a write.
`history` is independent of the flat point-property `obligations` summary.
See the [sampled evidence bound](../specs/paired/FieldDependencies.lean).

`state_core::expectation` evaluates bounded expressions over projected
entities using the same Kleene logic and query filters as stored queries.
`session/checks` binds the observations and guards stale, dirty, gapped,
unacknowledged or cross-epoch evidence. The result is independent of the
engine's postcondition. A false caller assertion never replays input.

For a flat `and` of point properties (`equals`, `contains`, `visible`,
`enabled`) on a valid pair, `obligations` indexes all current false and
unknown leaves separately, even after a decisive false. `prior_true` uses
the same scalar tests on the original projection. A replaced node cannot
inherit a confirmation. For example, `prior_true:[1,2], conflicts:[1,3],
gaps:[2]` means that condition 1 regressed, 2 lost evidence and 3 fails
without a confirmed prior success. This is diagnostic only. The
[Lean model](../specs/paired/Obligations.lean) checks reconstruction of
current truth, not browser continuity or causation.

For example, `state_read` with a current `state_id` and this `expect`
checks two conditions in one stored read:

```json
{"op":"and","args":[{"op":"enabled","entity":7},
                    {"op":"count","filter":{"role":"button"},"at_least":2}]}
```

`state_act` can instead include
`"expect":{"op":"changed","entity":7,"field":"value"}` using the
pre-action **entity**, not an action ID. Entity facts describe the
projection, including its normalization and text bounds, not arbitrary
DOM properties or visual hit testing. The `value` field requires a live
control property. Query counts are lower bounds until coverage and
resolution are complete. A leaf witness gives its final entity or the
first matching entity, counts for queries, or a gap reason. Reading
stored state does not create a baseline for `changed` or `unchanged`.

`specs/paired/Predicates.lean` proves that definite truth survives all
Boolean completions consistent with the leaf evidence, and that lower
bounds suffice for positive count thresholds. It does not prove that a
particular page or adapter supplies correct facts.

### Predicate waits

`state_wait(state_id, expect, timeout_ms)` and `state_act(..., expect,
wait_ms)` use one refresh loop in `session/checks`. For example, after
receiving entity 7, `{"state_id":42,"expect":{"op":"enabled","entity":7},"timeout_ms":1500}`
requests a fresh check against that original owner. The first capture
displaces the baseline; later captures replace only the current record.
The final observation supplies `next`, delta and evidence. A failed
refresh yields no `next`. The action executor never enters the loop.

The monotonic budget starts at the first refresh, after any ordinary
navigation wait. Pauses grow from 25 ms to 250 ms, capped by remaining
time. Repeated identical unknown verdicts may back off to 500 ms when
more than 500 ms remain. Only an in-budget positive sample satisfies the wait. Read
`expectation.wait.status` separately from the sampled truth, dispatch
and effect. Late truth is evidence about the observation, not timely
success. `PredicateWait.tla` checks termination under fair, finite
refreshes, no redispatch and rejection of late successes. It does not
bound a blocking adapter call or guarantee detection between samples.

`Wait::advance` is a local state machine. Each capture yields `Poll(delay)`
or `Done(status, reason)`. A gap ends the wait, a late sample cannot
succeed, and a timely true sample wins. Otherwise the wait stops early
only if no future observation can prove the requested polarity against
the original baseline (`baseline_unavailable`). This decision never
changes the sampled verdict or the executor journal.

`Expectation::can_satisfy` computes a conservative reachability bound.
Missing pinned entity IDs and missing original scalars for comparisons
cannot be repaired by observing the future. Other leaves, including a
temporarily unavailable original owner, allow both polarities. Negation
flips the required polarity; conjunction requires all positive branches
or any negative one, and disjunction is dual. Lean `future_covered`
proves this abstraction under the immutable-gap assumption. It need
not discover contradictions between individually possible leaves.

The `expect` evaluator carries truth and two bounded leaf masks through
one depth-first fold (#248). A false conjunct or true disjunct selects
its own support, first in expression order on ties. Otherwise a definite
result requires both supports. An unknown result keeps the unknown
children only. Negation flips truth without changing support. All leaf
witnesses remain available. The `basis` indices refer only to this verdict.

Unresolved support distinguishes missing pinned inputs from missing
observations. These are local dependencies, not instructions to refresh
or a claim that every branch must be resolved. Each poll starts from an
empty mask. A missing observation pair exposes no support. The wait
deadline, dispatch journal and action effect remain independent.

### Observed entity changes

Only explicit `base_observation_id` requests compute `delta.changes`.
The summary and the existing action witnesses share a clean pair guard:
same scope, projection algorithm, connection and target/frame/document
epochs, observed freshness, no dirty scopes or incoming capture gap.
Action witnesses also require acknowledged input. A summary is observational
and carries no causal credit.

Match projected owners by `NodeRef` and require role continuity. Compare
known scalar facts (live values only for `value`) and observed direct
parents. A move means reparenting, not sibling renumbering. A replacement
is a removal plus an addition only when both scopes are complete; otherwise
unmatched owners are unresolved. Missing facts are not transitions.
Report endpoint coverage and freshness, source classes and local entity
IDs without copying values. Eight witnesses fit; excess witnesses increment
`omitted`. Empty summaries never certify page equality. Positive witnesses
can accompany a checkpoint, but cannot be applied as a patch.

An explicit network-idle wait pumps events from the blocking CDP socket
between predicate checks. Draining only events buffered by earlier commands
would miss request completions during the wait. Socket polling is bounded
by the remaining deadline and does not issue browser commands.

`content_changes` samples positive rendered text from the same observation
pair as `control_changes`. Both require an acknowledged dispatch, no unknown
dispatch, fresh clean observations, matching epochs and no intervening gap.
This is one final sample for a batch. It cannot verify an item or establish
causation. Partial coverage can support an excerpt, never a deletion claim.

`state_core::content` assigns text with nonzero layout to the nearest
recognized block or its direct parent. It skips hidden and editable
subtrees and never reads field values. This is a layout-based approximation,
not a screenshot or a verbatim copy: ordinary text fragments are joined
with spaces. Alerts, status messages, outputs, rows, preformatted previews
and other text compete in that order for four slots. `omitted` counts
additional candidates. A surviving owner of the same kind with different
sampled text gives `changed`; missing old text or a new owner gives
`first_observed`, not proof of insertion. Each excerpt carries up to 160
Unicode scalars around the first difference; `prefix_omitted` and
`suffix_omitted` mark clipped ends. No field means no delivered evidence.

On a direct text query with zero action (`state_expand`) or entity
(`state_entities`) matches, `rendered_text` can supply separate positive
evidence from the first stored document. No capture, browser command, ID
allocation or cursor change is needed. It requires observed clean coverage
(possibly partial), no pending capture and no checkpoint gap. The enclosing
state ID and excerpt observation ID identify the sample. No result is not
proof of absence. Primary counts, omission ledger and addresses exclude
excerpts. No fallback on region, ID or continuation reads.

This reuses the rendered block exclusions above. Search also groups inline
text in paragraphs and headings. Substring comparison lowercases both sides;
it does not translate or stem. Return the first match per block in stored
order, up to `min(cap, 4)` blocks, counting additional matching blocks in
`omitted_blocks`. At most 160 original Unicode scalars per excerpt; skip
queries over 160 normalized scalars. An immediately preceding sampled
heading of at most 100 scalars is context, not a relationship assertion.

**Declared option scope (#295).** `state_find(state_id=S, controlled_by=C,
name=...)` reads only the stored observation. C is a projected combobox
action ID, even when its default operation is fill. The only compatible
filters are `role=option`, `action=click`, name and cap; no region. Matches
count actions, not entities. Name is a case-insensitive substring of the
option's own name. Delivery is in projection order, at most 32; a single
shown result need not be unique. Neither list order nor proximity proves a
relationship.

`OptionScope` requires fresh complete DOM evidence, an explicitly expanded
ARIA combobox, a single `aria-controls` token, one matching ID across all
roles in that document, one declaring controller and a listbox. The option's
nearest explicit listbox must be that node. Disabled declarations are rejected.
This is a structural claim, not evidence that the option can receive input.

Repeat `controlled_by=C` on `state_act(state_id=S, action_id=O)` to assert
the scope. Reads install no implicit guard. The transaction resolves it anew
on the pin; CDP samples the original three objects together during pointer
preparation, in addition to normal material and hit checks. Unsupported
adapters fail closed. No scope on batches. The guard adds no retry identity:
an earlier unknown send stays unknown. Verify the intended field separately;
handlers can still redirect the write. Never repeat a mismatched write
automatically. Semantic replay rebinds both action IDs and still requires
unique recorded material for each; a successful scoped lookup alone cannot
disambiguate twins in the replay inventory.

`state_find` and non-predicate `state_read` can add `link_evidence` for
delivered link actions. This is a read of one pinned observation, not
navigation. Find also checks the action's own name, kind and role against
the requested filters. Each item keys a paragraph to the source `action_id`,
not the enclosing entity, label or rank. State and observation IDs and
aggregate coverage accompany the items. Require fresh complete DOM and
layout evidence in the stored scope, no navigation error, dirty scope,
checkpoint gap or pending capture. Aggregate coverage can still be partial.

Only literal local fragments in the first document qualify. Skip base href,
downloads, percent escapes, text directives and ambiguous or absent IDs.
Count all IDs before excluding hidden or editable subtrees. Use the first
rendered paragraph of a section/article, a term's single following
definition, or the body after the first summary of a disclosure. Stop at
an excluded first paragraph or nested section boundary rather than
borrowing a later description. Apply the same layout text rules as search.
At most four excerpts per response in delivery order, each at most 160
Unicode scalars, with `truncated` and a shared `omitted` count of additional
eligible actions. Missing evidence is unknown. A DOM relation does not
establish what a handler will do or which matching link the user meant.

`crates/harness/tests/mcp/retry.rs` checks the single/batch composition at
the MCP interface, counting calls at the adapter even when a response is lost.
The [verification skill](../.agents/skills/verify-mcp-retry/SKILL.md) records
the finite domain, exclusions and last reviewed implementation.

The repository ships the **state bridge**, not an agent harness. The bridge
never calls a model, owns a prompt, or knows a task; it exposes state and
validated actions to any external harness (Claude Code, OpenCode, a custom
agent, or a test runner). `scripts/structured_probe.py` and the B1/B3/T1 tasks
are evaluation tools kept outside `crates/`; they must not define the tool
contract.

## Product boundary on the stand

The optional compatibility surface accepts `browse_fill` only for text
values by ref. `checked` cannot be safely translated to a click based on
a stored bit. Validate every field before executing the batch. `browse_select`
accepts one unambiguous enabled option on a single select. CDP rechecks
the connected control, multiplicity and disabled state immediately before
assignment. Native selection by value retains HTML first-match semantics;
compatibility rejects duplicate values in its snapshot. Dispatch acknowledgment remains independent
of observed effect.

The [native recorder](native-replay.ru.md) runs outside the MCP process.
Exact replay compares state IDs. CDP timestamps use monotonic milliseconds:
when the most recently drained event and capture start share a tick, the
adapter waits for the next real tick before starting capture. An event
delivered during capture still invalidates at the inclusive start boundary.
This avoids timing-dependent extra states from already drained events
without renumbering states or relaxing exact replay.
The host may opt into a separate authenticated input vault. The trace
digest and a domain-separated HKDF bind its encryption key to one complete
recording. The host resolves bindings before browser launch and strips
key, vault path and input list from the child environment.
Only its `--trace-material` child attaches a bounded action inventory from
the current ledger to successful responses. Ledger reads, plan operations
and screenshots can reference the preceding inventory by exact tab, state
and observation identity. A missing or mismatched base cannot authorize
an action. The recorder strips that metadata
and persists keyed material comparisons. Replay rebinds against the new
inventory; the engine still validates the current action before dispatch.
Native semantic and workflow replay require exactly one candidate matching
both keyed identity and the context set frozen at recording, even when only
one namesake survives. The only optional second digest represents loss of
a heading identical to the nonempty region name when the region already
distinguished the action at recording. Legacy intents have no second digest.
[`ReplayWitness.lean`](../specs/paired/ReplayWitness.lean) proves that
deleting candidates without changing their material cannot switch a successful
binding. It does not prove a handler's behavior or an application's outcome.
`state_act.value_from` explicitly identifies a stored source property. No
string equality heuristic establishes provenance.

Workflow replay derives an ordered executable subsequence from the signed
audit log. Only stored exploratory reads without predicates or relative
delivery may be omitted, including explicit tool rejections. Gaps, eval,
failed writes and missing executable bindings block launch. The adapter
keeps aggregate coverage partial for duplicate AX IDs; independent full
DOM and layout evidence permits unique ordinary literal fills (optionally
checking value equality) and anchor hover when that is the sole capture
issue. Workflow observations request checkpoints instead of forwarding
the original client's acknowledgments. The private inventory rejects overflow
instead of resolving against a truncated prefix.

An acknowledged batch item with no postcondition may carry a typed
`checked_transition` on the same node across comparable observations.
Replay requires identical direction at the same ordered item; missing or
opposite transitions stop execution. The batch remains unverified. A final
control transition does not establish which dispatch caused it.

`state_interact` shares the pinned transaction, executor, journal and
post-action capture with ordinary actions. Hover and drag use live click
preparation; drag rechecks the source after preparing the destination.
File access requires a configured local upload directory and managed browser.
`state_screenshot` returns a live viewport PNG and does not advance the ledger.

One `state-harness` process has one `BrowserSession`. The CDP adapter
launches Chromium or attaches to it; `state-core` is transport-independent.
`--browse-compat` adds eight local translations to the native catalog.
It does not start Browse, import its shell or implement its full MCP
contract. The separately launched `browse mcp` is the comparison arm.

ADR 0005's [fork plan](browse-fork-plan.ru.md) is a proposed integration
path, not the current dependency graph. See the [parity audit](reports/browse-parity-2026-12-13.ru.md)
for overlapping ownership and unresolved contracts. The earlier layer
contracts remain in [`spec-state-layer-v1.ru.md`](spec-state-layer-v1.ru.md).

## Shared browser and tab ownership

When running external Browse and browser-state on one Chromium profile,
use separate tabs to avoid competing debugger attachments. The default for an
attached browser is therefore to open an owned tab (`Target.createTarget`), not
to take the first page. `state_tabs` lists/opens/switches/closes page targets;
an explicit switch activates the page before binding and capturing it.
Routing a compatibility read by tab does not activate that target. Changing
the binding resets the current observation ledger, so refs from the previous tab are
rejected by `state_id`. `BROWSER_STATE_TARGET_URL` is the explicit lease on an
existing tab and is a swap, not a coexist. Refs and observations are per tab and
document. The full contract is
[`browse-state-interop.ru.md`](browse-state-interop.ru.md).

CDP enumerates out-of-process iframe targets browser-wide. A page-scoped
capture excludes a frame from the unsupported count only if its `parentId`
chain in the same inventory ends at another enumerated page. Missing parents,
unknown targets and cycles remain possible gaps. Child target identity is
not `parentFrameId`: siblings can share that field. Full capture attaches
direct children when `parentId` and `parentFrameId` identify the selected
page and the child's frame tree confirms both endpoints. A child retains
its own target, session, frame and epoch. Deeper OOPIFs remain gaps.
The experimental scoped capture path
still declines reuse when any out-of-process frame is present.

Same-origin points climb accessible frame owners with border/padding and
parent hit checks. A direct OOPIF additionally needs an axis-aligned,
unit-scale content quad matching its viewport, a parent compositor hit on
the owner and a child hit on the requested route. Dispatch pointer input
through the page session; focus and edit in the target session. CDP fill
and type require live pointer preparation before focus, without synthesizing
a click. For remote keyboard input, after bringing the owner to the front,
sample its visibility and document focus in an isolated world before
calling `DOM.focus` once in the child. Allow 100 ms for propagation, with
10 ms between checks. Owner focus never substitutes for the child's own
connected, focused, active-element check. This cannot rule out changes
after the last sample.

Anchor/area clicks bind raw `href` presence and text plus the document
`baseURL` captured by Chromium when the attribute exists. Reject changes
even for equivalent URLs; never infer handler behavior. A late select
option may be sampled on the pinned live object for one second before
dispatch. Exact label/value matching must be unambiguous and enabled,
with a unique submitted value. Recheck both strings in the mutation turn.
No option sample advances the observation ledger or sends input.

Frame detachment invalidates the document epoch immediately. Keep the
detached route for stale-ref rejection. If still absent, report the detach
once on the next full frame inventory for that target; enumeration alone
does not consume it. A later successful inventory need not mark unrelated
documents partial for historical frames. A snapshot document outside
the current tree remains an unsupported route even if its ID was interned.

## State, observation, and context

Projection retains comment nodes in the document topology but excludes
their node values from descendant text and fallback names. Literal text
punctuation is material. A controls dependency is not a visibility witness.

The word "state" is overloaded. The project keeps four layers distinct:

1. **Browser world** — the live browser and pages as they are, including what
   we did not capture.
2. **Browser state** — an epoch-bound, purpose-relative model of that world:
   facts, affordances, coverage, and freshness for a declared scope.
   `CanonicalState` is this layer; it is not the world.
3. **Observation** — the browser-derived evidence selected from the state for
   one decision. A projection is a deterministic view used to build it.
4. **Decision context** — everything the model sees at a turn: task,
   instructions, observation, history, notes, plan, and tool results. The model
   acts on this, not directly on state.

The chain is world → state → observation → decision context. Each step loses
information deliberately; a correct state can still be rendered into a bad
observation, and a good context cannot invent evidence the state never captured.

Two independent axes follow. **State correctness** covers scope, freshness,
identity, action validity, and data facts. **Context management** covers what is
selected, compacted, ordered, and re-injected. Neither substitutes for the
other.

The state exposes two surfaces: an **action surface** of admissible actions and
a **data surface** of readable facts such as text, labels, values, and table
cells. The three text surfaces — `state_find`, `state_entities`, and
`state_expand` — share field scoring and the `MAX_QUERY_FIELD_CHARS` bound
in `state_core::search`. Ordinary `state_find` ranks matching actions ahead
of entity context and applies the per-entity cap after filtering. A combined
role and operation query requires one action to satisfy the filters. An exact
readonly text input value hit uses the stored property in a fresh complete
DOM; it does not rename the action. Find responses mark repeated `(NodeRef,
kind)` pairs relative to the first delivered ID, preserving each owning
entity and its validation context. Previews and read views render
`state_core::delivery::DeliveredEntity`: kept facts, omissions, and truncations
are decided once, so no surface scans raw projection facts. Compact observations carry a bounded data preview ranked by structured
facts (price/prices, then cells, then text), plus per-region data counts, so
readable cards and rows are visible without a task-specific section. Execution
capability (CDP, JavaScript, input dispatch) is broader than the action surface;
an exposed action is a candidate, not a guarantee.

Repeated actions (same document, kind, role and nonempty accessible name)
may expose a separate `heading` hint. The projector associates a heading
with its immediately following sibling subtree, ignoring comments and
whitespace. A fieldset legend supplies context inside its group. New
sections, forms and landmarks stop inherited context. Only rendered,
non-hidden text contributes; previews use up to 64 Unicode scalars plus
an ellipsis when clipped. The hint is searchable as context, below a
direct name hit. Observations, control previews, expanded action lines
and delta records carry it independently of the accessible name. It is
neither an identity key nor a material validation predicate. A missing
or identical heading does not disambiguate controls.

Observation, inference, and plan are different epistemic statuses. Evidence is
what the page supports; inference is a conclusion or prediction drawn from it;
a plan is an intended checklist. They may share the same context, but the model
must not treat inference or plan as observed fact.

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
   field/value, and declared preconditions — not the whole page version. Role
   and name each have one mapping: `role_from_parts_with_type` and
   `computed_name_from_candidates`. Projection, stored validation, and the live
   adapter read call the same cascade; the adapter gathers raw name sources and
   never orders them. The shared fixture `fixtures/material-names.json` pins the
   order, so a live `<button>` cannot be projected as `button` and validated as
   an accessibility role of `none`.
7. **Two result axes.** `dispatch_status` (`not_sent`, `sent`, `acknowledged`,
   `unknown`) and `effect_status` (`satisfied`, `unsatisfied`, `timeout`,
   `inconclusive`) are independent.
8. **No blind retry.** A lost response after send is `unknown`; the core observes
   before deciding.
9. **Backend independence.** Flat and BP produce identical logical queries,
   projections, and refs for the same input and configuration.
10. **Delta equivalence.** Applying a patch to the previous materialized
    observation equals a full projection of the new data in the same scopes. The
    live delta view and the eval observation store call the same
    `delta_checkpoint_reason`; base, state, epoch, coverage, and freshness
    eligibility are one policy.
11. **Unknown is first-class.** Predicates use Kleene logic; a negative result is
    conclusive only with full coverage, finished traversal, and no unresolved
    candidates.
12. **Reachability.** Every captured node is reachable through full expansion or
    carries an explicit exclusion reason. No hidden heuristic filtering.
13. **Goal independence.** State and projection never receive task text or user
    intent. Task-shaped rendering belongs to the decision context, not the
    state; a task-specific observation guard is a harness concern and must not
    be counted as a state result.
14. **Visible actions.** A harness may execute only actions present in the
    current observation. An action hidden by the cap or a region is not
    admissible until the agent expands the relevant part of the state; the state
    may expose more than one observation shows.

### Formal protocol checks

`specs/tla/` models invariants 4, 5, 7 and 8 as small TLA+ state machines:
epoch-scoped refs, lookalike rejection, independent dispatch/effect axes, and
no retry after a possible send. TLC runs in the `tla` CI job. Each guard has a
mutant config that removes it; the mutant must be rejected, and each spec has a
no-progress mutant that must fail liveness. The models check protocol ordering
and terminality only. They do not verify Rust, the DOM, CDP, hit-testing or
wall-clock behavior; `scenarios` remains the runtime gate.

Scroll is a viewport operation, not a DOM action. `state_scroll` dispatches a
wheel event, recaptures, and returns a new observation and `state_id`; it does
not consume an action id or change the semantic state. The caller acts on an id
from the new observation, so a viewport move cannot make an old id look valid.

## Scope and freshness

`ScopeStatus` carries a status per data kind (DOM, accessibility, layout,
derived). Each kind has its own source, capture interval, `Coverage`,
`Freshness`, and `Consistency`:

- `Coverage`: `unobserved`, `partial`, `complete_in_scope`, `unsupported`.
- `Freshness`: `observed`, `dirty`, `unknown`; the first two carry a check time.
- `Consistency`: `best_effort`, `drift_checked`.

A capture declares which kinds it requested and which it achieved. The builder
audits the claim: a complete DOM claim needs a captured document, complete AX
needs captured AX data, and complete layout cannot coexist with elements that
have no box at all. A failed claim is downgraded and recorded as a capture
issue. A complete claim without evidence is never invented.

The builder remembers every known scope. A capture that omits a known scope
publishes it as `unobserved`/`unknown` instead of dropping the entry. An
invalidation for a scope that was not captured stays pending and keeps the
omitted scope dirty; only invalidations accounted for by a capture are cleared.
A global invalidation dirties every known scope that the capture did not cover.

`hidden`, `offscreen`, `disabled`, AX-ignored, detached, and unobserved are
different facts, not one boolean. Each entity records `visibility`, `viewport`,
`disabled`, `ax`, `attached`, and `detached` separately; a missing observation
stays `unknown`, so an absent viewport is not reported as offscreen. A control
that is hidden by itself or an ancestor, or has no layout box, keeps its facts
but gets no action. Live capture always requests the `display` and `visibility`
computed styles so that rule is enforceable; without them a `display:none`
control still carries a layout box and an action, and a model can act on a
closed calendar or a stale hidden form. A disabled control keeps its reason and
also gets no action.
Adapter-observed click-handler evidence is separate from semantic role:
`DomNodeCapture.click_listener: Option<bool>` passes unchanged into canonical
nodes. CDP decodes the sparse `nodes.isClickable` table; an absent table stays
unknown, while an index absent from a captured table is false for that signal
only (delegated handlers are not ruled out). Projection exposes the evidence
as a fact with `adapter-observed-click-listener` provenance. A positive signal
adds a Click candidate only when no native/role action already exists, under
the same layout, hidden, and disabled guards. It invents neither a button role
nor a name from classes or image filenames. Cursor and tabindex alone do not
add click actions. Live validation and dispatch/effect separation are unchanged;
a handler signal is not proof of reachability or an eventual effect.
Chromium also marks native activation labels with this signal: their Click
and the associated input's Fill are distinct actions even if their names match.
Consumers must use action kind and opaque identity, not name uniqueness.
Canonical geometry keeps `layout: None` distinct from a zero-area box; a missing
field is not rendered as "hidden". An `aria-labelledby` name is the text content
of the referenced element, including descendants, not only a direct text-node
value. The computed name follows `aria-label`, `aria-labelledby`, `<label for>`,
an ancestor `<label>`, then the placeholder of an `input` or `textarea`; the
placeholder is the browser's last-resort name for a text entry, so a search
field whose only visible name is `placeholder="Where to?"` is addressable by
that name. A placeholder on any other element is not a name. The adapter keeps
the first occurrence of a repeated AX id and records a `DuplicateAxNode` issue;
Chromium can repeat generated or ignored ids in one tree. DOMSnapshot encodes an
empty attribute value as index `-1`; the parser maps that to the empty string, so
boolean attributes such as `readonly`, `disabled`, and `hidden` survive capture
and keep their projection semantics. Virtual-list counts carry `exact`,
`lower_bound`, or `estimated` precision, and an unknown count is never rendered
as zero.

A capture that stays dirty after the bounded retries has two explicit outcomes.
`CaptureSession::observe` returns `DirtyAfterRefresh`. `observe_best_effort`
returns the last state with the dirty scope statuses and
`checkpoint_required = true`; it never presents the state as fresh. The MCP
snapshot exposes the same scopes as `dirty_scopes`.

Result lists are projected structurally, without site names, selectors, or
class values. A card root is a block container that repeats as one of at least
three siblings with the same tag and class, each holding media and enough text
to carry a record. A card keeps `label` (its heading or first text leaf),
`text`, `labels` (short observed leaf texts such as a cancellation note),
`price` when exactly one currency amount is observed, and `prices` when several
are. Several amounts leave `price` unknown rather than choosing one, and a card
with no amount reports `price: unknown`, not zero. Only a decimal amount next
to a currency symbol or ISO code counts.

A control that can be acted on is an entity root even when its tag is plain:
`role=combobox` on a non-text element is a click, `role=option` is a click, and
a burst-length control with an action is addressable. A structural wrapper
around named regions becomes a residual region when it holds an entity that no
region covers; otherwise that control would be reachable as a node but not as
an entity. Wrappers with nothing uncovered stay skipped, so entities and
actions are not duplicated.

`state_snapshot` returns summaries; card facts such as `price`, `prices`, and
`labels` are read with `state_read`. The projection preserves an observed
cancellation label but does not infer one: if the page never renders it, the
fact is absent.

A dialog region takes precedence over any landmark, form, or table that encloses
it. Dialogs are discovered in a first pass, so an open consent sheet or promo
inside a page section becomes its own region and its close/accept control is an
action. The enclosing region still covers the rest of its subtree. Without this
precedence the ancestor marks the dialog covered and the overlay is reachable as
a node but not dismissible as an entity.

## Topology

The primary topology is a forest of normalized DOM trees from `DOMSnapshot`,
one root per captured document, with a synthetic root only for core navigation.
The iframe → child-document link is explicit. Shadow DOM follows source
flattening; host/slot links are kept separately when available.

AX is a separate forest with its own parent links and AX-to-DOM links. Each AX
node keeps its target and frame; duplicate ids in different frames do not merge,
self-parents and cycles become explicit issues, and a DOM link is trusted only
when the AX node's backend id matches the DOM node. A link whose backend id
names a different DOM node is `mismatched`, contributes no role, name, or fact,
and is reported as an AX issue. AX-only nodes stay AX-only and never receive a
fabricated DOM identity.

Flat and BP implement the same `Topology` operations: `parent`, `children`,
`descendants`, `subtree_range`, `ancestor`, traversal. `snapshot_index` values
and helper refs do not depend on memory layout.

## API envelope and errors

Every state read returns `state_id`, `observation_id`, `scope`, `coverage`,
`freshness`, `truncated`, `omitted_reason`, `next_cursor`, and a budget estimate.
Budgets apply to whole records; required identifiers and incompleteness markers
are never truncated. If the envelope itself does not fit: `BUDGET_TOO_SMALL`.

A read that can hide items also returns an omission ledger: unit, page scope,
captured/delivered/omitted/remaining counts, entries with a reason and fetch
path, truncated values, query-matched omissions, and a status. The invariant is
`captured = delivered + omitted`; truncation is a subset of delivered, never an
omission. Query and find preserve the omission of every captured item matching
the query, even when that item was not delivered. Status distinguishes
`complete`, `no_match`, `not_delivered`, `scope_unknown`, and `budget_too_small`;
an unknown scope is never rendered as an empty success.

`state_act_batch` executes ordered items against one state. Each item is
prepared and validated independently; a normal failure is reported and the
batch continues. A possible send with an unknown outcome stops the batch and
later items are `not_attempted`, never dispatched. The aggregate is `complete`
only when every item is filled and verified; `unknown` wins over every other
aggregate. A final capture verifies values that are still addressable by the
original action ids. The single-action `state_act` path and its journal are
unchanged.

`state_act` and `state_observe` accept an optional `base_observation_id`. When
the base matches the observation the caller held, the result carries a patch
from that base to the new observation; removed records are explicit operations,
and a no-op is an empty patch. A stale base, a document or connection epoch
change, incomplete coverage, unknown freshness, a failed capture, or a patch
larger than the full view returns `checkpoint_required` with a reason and no
patch. The delta path reads stored projections only; it never observes or
mutates the browser.

A native `<select>` carries an `options` fact with the captured value, label,
disabled and selected flags. Action preparation rejects a value outside that
domain, or a disabled option, before dispatch; the error names the observed
options and the control is not mutated. Custom comboboxes remain
click-observe-click; they are not given a fabricated native domain.

`state_wait` exposes explicit text appear/disappear and URL substring/regex
conditions with a bounded timeout in the top document by default. A text match in the
shell says nothing about a child frame, and absence excludes only top-level
body text. `expect` checks projected entities, not rendered visibility.
A timeout is not success. An optional settle
first requires the adapter's pending network request count to stay at zero for
120 ms, then two captures 120 ms apart with the same document epoch and the same
full-view records. It runs at most once per document and returns `scope_stable`
with the observed document; it does not claim application completeness.
CDP tracks outstanding request IDs per target, counting a redirect chain
once. Even on network timeout, the returned observation is captured after
the network wait. Updated rows do not turn the timeout into success.

`state_wait(state_id, document_of, text)` pins the captured document root
via a projected action in a fresh complete DOM. The adapter resolves that
root once in an isolated frame world, checks the rendered body and
same-origin owner chain, and samples `innerText` without repeating input
or capturing a full snapshot on each poll. Only a timely sample counts.
One final observation must preserve the root, route and document epoch.
Hidden or inaccessible owners cannot certify absence. Semantic replay
rebinds the action by unique material before deriving the new root.

`state_eval` is an explicit fallback for custom widgets. It runs in a fresh
isolated JavaScript world by default; `world=main` is an explicit opt-in. The
result names the world, carries the serialized value or exception, and reports a
timeout as dispatch `unknown`. A timed-out evaluation may have had side effects
and is never retried automatically. The tool is never used implicitly by
projection, observation, or action discovery, and a DOM mutation remains visible
in the next capture.

Cursors are opaque and bound to state, scope, query, projection version, and
order. Errors: `READ_EXPIRED`, `CURSOR_MISMATCH`, `BUDGET_TOO_SMALL`,
`NEEDS_OBSERVATION`, `RESYNC_REQUIRED`, `UNSUPPORTED_CAPABILITY`,
`STALE_TARGET`, `BINDING_CHANGED`, `PRECONDITION_CHANGED`, `NOT_ACTIONABLE`,
`AMBIGUOUS_TARGET`.

## Delivery and patches

An `ObservationStore` is per agent session and page. It records delivered
scopes, fields, state/observation versions, and a delivery sequence; two agents
never share one view. Applying an observation rejects a sequence gap, a base
the store does not hold, a competing update on one observation id, and a stale
state. Replaying the same observation or patch is idempotent. A read lease
expires into a required fresh overview.

A `Patch` is based on `from_observation`, not only `state_id`. `upsert`,
`remove`, `invalidate`, and `frontier_changed` update exactly the held view.
Removing a node removes its actions and dependent records, or invalidates them
explicitly; an unexpanded region reports only that it changed. Semantic and
layout changes are separate flags, and subtree hashing is never identity.
Checkpoint-versus-patch is chosen by serialized cost from configuration; a lost
base always returns a checkpoint path.

`ObservationStore::apply_verified` owns the fallback policy. It accepts an
idempotent replay, rejects a patch whose `from_state` is not the store's state or
whose `to_state` is not the projection's, applies a held patch, then compares
the stored records with the projection's full view. A lost base, sequence gap,
stale state, expired lease, or record mismatch returns
`VerifiedApply::Checkpoint` with the reason and applies a checkpoint built by
the caller's constructor; a mismatch is a desync, never a cheap success. The
eval path uses this seam. An expired read cursor cannot supply a held patch
base; its patch arrives as a lost base and takes the checkpoint path.
`apply_patch_unchecked` remains the low-level primitive for patch-shape tests
and does not claim verification.

### Acknowledged page sections (MCP)

`mcp/delivery` retains one materialized set of reusable **rendered**
fields per server. It cannot infer receipt from a state ID. When a
client explicitly supplies `applied_observation_id` on `state_act` or
refreshing `state_observe`, require a usable delta basis and that exact
last delivery. Two different sets of sections rendered under the same
observation ID make that ID ambiguous until a new observation. Stored
entity reads, expansions and agent memory are not page checkpoints.

To materialize the result, take the new page object (`next` on action),
remove `reuse`, then copy **only** the keys in `reuse.fields` from the
materialized page named by `reuse.observation_id`. Do not merge any other
keys. Only identical delivered actions, entities, regions, controls, data
and surface are eligible. Metadata, omissions, current IDs and evidence
remain explicit. A `checkpoint` reason accompanies a full bounded page
if reuse cannot be proved or its marker would erase the byte savings.
Without acknowledgment return the ordinary view. A caller that lost its
base can recover with `state_observe(refresh=false)` without replaying input.

`specs/paired/Delivery.lean` proves reconstruction for any section map
under the acknowledgment assumption, and checkpoint recovery without
that assumption. It includes a counterexample for two different held
views. Tests compare actual MCP replies with separate full rendering.

## Topology

`FlatTree` and `BpTree` share one `Topology` trait and one payload; only the
topology encoding differs. BP uses `2n` bits plus a rank directory, and that
bound is topology-only, not total RSS: DOM payload, refs, text, and indexes are
counted separately. `TopologyMemory` reports encoded bits, word bytes, rank
bytes, retained bytes, temporary construction bytes, and peak build bytes.
Word-boundary forests (63/64/65 and further multiples) and a large chain are
checked against Flat for parent, children, subtree range, descendants, ancestor,
root, and traversal. The semantic projection never records which backend built
it, so a caller cannot branch on the backend through a semantic API.

## Live capture session

The run path does not call `capture` in isolation. A `CaptureSession` owns the
builder and the `ResyncCoordinator`; it drains adapter events before and after
each capture, records them as invalidations, and accepts the resulting state.
An event that races a capture makes the affected scope dirty and triggers one
bounded refresh. An event that carries an optional document epoch older than
the route already assigned is recorded but not applied. A queue overflow or
disconnect marks all scopes unknown and returns `checkpoint_required`, so delta
delivery restarts from a checkpoint.
The session assigns captured routes to the page scope before the coordinator
routes the next event.

The observation ledger retains the engine's checkpoint decision. Even when
the replacement capture is identical, a queue gap forbids emitting a patch
from the previous observation. Both endpoints must have complete, observed
coverage. A partial checkpoint cannot become a delta base just because the
next observation is complete.

### Experimental one-shot input scope (#103)

The CDP adapter reads `BROWSER_STATE_CAPTURE` at construction. Unset means
full capture. `scoped` (A1) and `mirror` (A2) are experiments. A complete
single-document capture with one observed input and a matching included
AX node seeds a candidate local to this adapter connection. Only one
acknowledged fill of that exact `NodeRef` can consume it. A second dispatch,
lost reply, intervening capture or route change precludes reuse. The next
refresh after consumption is full. Stored reads never consume a candidate.

A2 folds same-target AX updates into the candidate. DOM changes invalidate
the leaf rather than guessing the backend identity of a frontend event.
Transport errors, overflow, navigation, ambiguous frame changes and races
during scoped reads invalidate it. Absence of events is not a freshness
witness. Both modes resolve the original backend node in an isolated world,
require a visible focused light-DOM input with unchanged attributes, read
the property, requested styles and geometry, and check partial AX identity,
name and role. Any failed check takes the ordinary full path. The reads
are best effort, not atomic with the page.

Only the witnessed leaf enters `PageCapture` and the normal builder,
projection and ledger. The issue ledger explicitly excludes everything
outside it, including ancestors, shadow trees and listener facts. Coverage
is partial. A local value can support action evidence; it cannot establish
page completeness or deletion of other entities. `state_snapshot` restores
the full inventory. There is no general page mirror or navigation fast path.

## Input binding

The MCP JSON action view names its default required argument in `requires`;
the bounded surface prints the same `requires=value` (fill/select) or
`requires=key` (press). Click has no required input. `operation` overrides
the default with `press` or `type`. `click`, `fill` and `select` may also be
supplied as assertions of the projected default, never as overrides. Those
assertions require the matching kind, exactly its default input and no
keyboard arguments. They use the same journal identity as omission or
`default`. A mismatch anywhere in a batch rejects it before any dispatch.
Single and batch calls parse the same operation and string fields. A malformed
item (including null or non-string input) rejects the request before the
first dispatch. Per-target preparation and validation failures remain
individual outcomes; a batch is not an atomic transaction.

An action can belong to a row, list item or other container. Verification
reads the canonical live property by the original action's node reference
after matching the projected kind and identity. The owning entity cannot
lend its own value or checkbox transition to a nested control.

Single and batch action results may include a shared `control_changes`
summary. It compares pinned captures locally after acknowledgement, never
after unknown dispatch, a resync gap, dirty state or epoch change. It
matches accessible controls by scoped DOM identity, backing AX node and
role. Both ends must explicitly report a known checked, selected, expanded
or pressed flag. Partial coverage permits individual positive witnesses,
not negative conclusions. Each item points into `next` by action ID and
includes a name preview when available (48 Unicode scalars, explicit
truncation), even if the action is outside the returned inventory cap.
At most six transitions are shown; `omitted` counts additional eligible
transitions, not unobserved controls. Missing summary means no evidence
delivered. This is neither a patch nor causal attribution; it cannot change
dispatch, effect or verification. Batch intermediate states are unknown.

`control_changes.focused_action` is a fact about the final capture, not
a transition. It can appear with an empty `items` list. Exactly one
distinct addressable node must have an explicit positive AX focus flag.
The document root is not an action, and multiple actions for one control
count once. Absent or ambiguous evidence yields no focus hint. The ID
belongs to `next.state_id`; it does not certify selection, a successful
key effect or continued focus after capture. The same freshness and
dispatch guards apply as for the transition list.

`Input::Text` inserts at the current selection and is documented as such.
`Input::Fill` focuses the validated node, selects the current value, and then
inserts the replacement, so Fill replaces instead of appending. `Input::Key`
focuses the descriptor's node before dispatching the key. The adapter capability
check follows the input kind; a pointer capability is not required for text.
A readonly text entry projects as a click, not a fill: typed input cannot change
it, and the click is how a date or autocomplete picker opens.

Every page target is attached with a pinned `1440x900` viewport
(`Emulation.setDeviceMetricsOverride`, scale factor 1). Geometry, hit-testing,
and token counts therefore do not depend on the window manager, and the live
protocol records one viewport instead of inheriting a default. Click preparation
scrolls a target explicitly and samples the visible part of its client rect,
rather than requiring its entire box or captured center inside the viewport. A
point with no hit-testable node is `NEEDS_OBSERVATION` for `geometry`; only a
different node actually returned by hit-testing is "covered".

CDP rejects live click points on hidden documents (#249). A background
page may report stable, scrolled coordinates while its scroll event is
still pending. Activation is an explicit tab operation, not a side effect
of geometry sampling. A visible document is necessary but does not prove
that every pending handler has run.

Projected action display names and material name evidence are distinct (#93).
`ProjectedAction::name_provenance` preserves the computed-name source: an empty
display fallback without provenance contributes no invented empty-name constraint;
an observed empty attribute remains a known empty name. Legacy nonempty names
remain constraints even without provenance. Unknown live names never satisfy a
known expected name. CDP preserves explicit-empty `aria-label` precedence rather
than replacing it with descendant text. Attachment, epoch, role, route and all
other known material checks are unchanged.

`BrowserAdapter::live_click_point` is a read-only geometry sample and returns
`LiveClickPoint::{Unsupported, Ready, NotReady, HiddenDocument}`. A hidden
document stops preparation at that sample, before any further scroll or
retry. The first sample can therefore reject without moving the page.
The session's current tab need not be visible. Switching activates a tab
without changing window state; live PNGs use the selected target and
require the current pin, without activating the tab. Only Unsupported permits the
legacy captured-point fallback with hit validation. Known missing/hidden geometry
never falls back to stale coordinates. For live adapters the executor validates
route, attachment, disabled and material context before scroll; then it allows
at most three preparation attempts, 50ms apart. Each attempt scrolls, resamples,
and validates again. Between pointer scroll and sampling, CDP requires a
visible animation frame in an isolated world. A 500 ms fallback timer
rejects rather than authorizing input. This gives pending scroll handlers
a rendering opportunity, not a guarantee of application quiescence.
Two consecutive points within 0.5 CSS px on each axis plus
a current successful hit test permit dispatch. Only point readiness/stability
and occlusion are retried; material, route and adapter errors abort immediately.
Exhaustion names the geometry/cover/motion reason and the attempt limit.
This bounds attempts, not the combined wall time of adapter command deadlines.

The CDP sample clips client rects to the visual viewport, chooses the largest
visible area, and tests its center plus four inset quadrant points against the
DOM target/descendants. For clicks it prefers a direct hit, skipping recognized
nested controls, inline listeners and direct list items under a list target.
The executor independently rejects hits crossing a stored control or click
listener. A decorative descendant can still be a delegated recipient; these
checks cannot infer handler semantics. The selected point is still independently checked by
CDP and the executor; this is neither a JS click nor cover dismissal. When all
candidates are covered, the center is kept for the actual blocker diagnostic.
Hidden, pointer-events:none, zero-area and offscreen geometry return NotReady.
Nested-frame coordinates explicitly return NotReady until frame-chain conversion
is implemented; child-local coordinates are not passed off as top-level points.
Validation rechecks its frame epoch after live protocol reads as well.
The dispatch call remains outside the preparation loop, and a possible-send
failure is journaled as unknown without either re-preparation or redispatch.

Before capturing an acknowledged single click without an explicit expectation,
CDP gives the visible top document two rendering frames. It samples running
transform, scale and translate animations on controls or their ancestors once,
awaiting only forward animations with an end time up to 500 ms. The isolated
probe has a 500 ms budget including the frames; an unrelated short animation
can also contribute. Failure or timeout falls through to ordinary capture.
This is neither `settle` nor evidence of effect. Explicit predicate histories
start without this delay.

On `state_act`, a final hit outside the verified target subtree is an MCP
tool error with JSON text: `error=target_obstructed`, `dispatch=not_sent`,
`state_id`, `action_id`, preparation `attempts`, `detail` and `stored_context`.
CDP must confirm the hit frame matches the requested frame; missing or
foreign routes cannot authorize dispatch or supply a covering identity.
The engine carries the hit ref internally. The bridge looks it up only in
the clean, complete pinned DOM, without another capture. Unknown identity
or coverage yields null context. Otherwise the context identifies the
observation and hit tag (first 48 scalars), and optionally the nearest
projected dialog in the stored ancestry. Its region is a `state_find` or
`state_expand` read address; the name is capped at 120 scalars with
`clipped`, and `aria_modal` reports only an explicit boolean attribute.
None of these stored facts proves current visibility or a remedy.
Preparation may already have scrolled. No dismissal, alternate input,
rebind or retry follows the refusal.

## Resync

`ResyncCoordinator` maps adapter loss, document/node events, epochs, unknown
references, invariant violations, expiry, and a capture's own dirty or unknown
scopes into a request naming affected routes and scopes. A dirty or unobserved
scope is never marked current just because its capture was accepted. A queue
overflow or connection loss marks every scope unknown and requires a
checkpoint; a single-route change dirties only the scope assigned to that
route. Re-capturing one scope leaves scopes absent from the new state in their
previous health; a builder-known scope that the capture omits is explicitly
unobserved/unknown and is not kept current. An expired current scope is dirty,
never fresh; a scope that cannot be recovered is `unknown`. A cold context requires a checkpoint,
and a patch older than the last checkpoint is replaced by it.

## Bitmap indexes

`QueryIndex` builds value bitmaps for roles and boolean flags selected from a
recorded query workload. Each flag has a separate valid bitmap; an unknown value
is not a zero bit. Composite AND/OR/NOT composes truth, falsity, and unknown
bitmaps, and non-indexable leaves fall back to per-entity evaluation. The scan
path stays behind `query_with_index(..., None)` and returns the same result.
`IndexMemory` reports value/valid bits, retained bytes, temporary build bytes,
and peak build; `QueryCost` reports the indexed mode, composite AND count,
candidates, and scan count. An unused index is removable without a semantic
change.

## Stage 5 evidence

`docs/reports/stage5-results.md` records scripted O0–O4 runs on the available
task, keeps per-run outcomes, and marks H4–H7 insufficient because no model
participated. The default stays O0 as a conservative insufficient-data
decision. `docs/spikes/0001-post-v0.1.md` records the measured capture/rebuild
cost and rejects partial capture, base+delta topology, and succinct/SIMD
variants for v0.1. The live series now has confirmed tasks, oracles, a model
harness, and a structural holdout; results stay insufficient until #30–#34 land
and the measured series runs.

## Live comparisons

A live pair pins a complete manifest, alternates A/B order, and verifies the
initial application state before and after each attempt. The post-run check is
an observation, not a copy of task success: a successful task with a failed
reset is research-only. A pair with a failed reset, an incomplete manifest, or
an external site change (captcha, forced login, outage, locale/currency switch,
or a material page change) is research-only, not causal. The report keeps paired
deltas, median, range, and n, and reports each site and task family separately;
it makes no p95 or significance claim without enough data.

`run_series` gates on the complete manifest before the first attempt, skips a
blocked bundle with a note, runs pairs back-to-back in alternating order, and
stops when the candidate loses two tasks the baseline completed. An attempt
result names the scenario, mode, pair, and position it actually ran; a mismatch
aborts the series instead of being paired silently. The stop rule counts only
paired causal candidate losses, not research-only pairs. Every attempt stays in
the report, including setup, reset, timeouts, and failures. The
callback that performs an attempt must create a fresh browser context and a
fresh agent session; the runner owns order, pairing, reset interpretation, and
the stop rule, not the driver's reset mechanics.

A live task is judged by **time-local truth**: the results visible during that
attempt, not a property list captured earlier. Reset is verified both before and
after every attempt. The browser reset is the one the adapter can verify; the
harness clears agent history by starting a fresh session and a fresh browser
context.

The adapter launch is configurable without site knowledge. `BROWSER_STATE_PROFILE`
names a persistent user-data directory that survives the browser process, while
an unset value keeps the temporary per-launch profile. `BROWSER_STATE_HEADED` and
`BROWSER_STATE_DISABLE_EXTENSIONS` change presentation only, and a headed launch
without a display is a launch error rather than a silent headless fallback.
`BROWSER_STATE_CDP_URL` attaches to an existing browser and leaves it running;
`BROWSER_STATE_TARGET_URL` selects one page among several tabs and reports an
explicit error when nothing matches. The capture request names the selected page
target, so another tab in the same browser is never merged into the delivered
state; a target that disappears is an explicit capture issue. A persistent
profile or attached browser is recorded per attempt and is a reset limitation:
cookies, clearance, and history are reused, so that attempt is not a
fresh-context result.

The live bundles live in `docs/live/tasks/`. Six cover the travel matrix
(B1–B3, T1–T3); AB1–AB4 add a hard multi-page AssistantBench block; S1–S3 add a
menu-listing extension on shashlikovich.ru. AB and S results are reported
separately. A bundle names the site root, not a pre-filled search URL; the agent
sets destination, dates, guests, filters, and sort through the page's own
controls. `allowed_actions_ref: "agent"` means there is no scripted step list.
The goal is agent-facing; `oracle.js`, `reset.js`, and `live.json` are
operator-only. The travel oracle receives the reported answer and the final page
and checks visible names, prices, dates, guests, free-cancellation labels,
category membership, or ascending order without naming an expected property.
The `benchmark_answer` family uses `{ "answer": ... }`; its deterministic oracle
checks a numeric tolerance, normalized names, or a URL and does not expose the
reference answer in the goal.

A bundle declares its coverage status. `measurable` may enter a series;
`blocked` loads so the report can name the missing fact but is not runnable. The
free-cancellation family is `blocked` on both sites because the reachable
results pages do not render a per-card cancellation label.

## Live agent harness

Each attempt runs as one fresh OpenCode session on
`opencode-go/deepseek-v4.1-flash` with the pinned tool-free agent
`browser-state-eval`. The session receives the task goal and the projected
observation; it decides through a JSON `act` / `answer` / `give_up` protocol. The
runner executes the action and records session id, wall time, and token usage.
The session never receives the oracle, reset check, hidden annotations, or raw
browser tools. A dedicated workspace avoids project instructions leaking into
the prompt.

## Mode contract

The live sequence is projection-first. `ObserveMode` in `state-eval` maps the
modes to three independent axes:

| Mode | Fact set | Form | Delivery |
|---|---|---|---|
| O0 | full | flat fact rows | full |
| O1 | decision | flat fact rows | full |
| O2 | decision | entities and action ids | full |
| O3 | decision | entities and action ids | patches after the base |
| O4 | decision | entities and action ids | overview plus on-request expansion, with patches |

Adjacent modes change one axis: O0→O1 the fact set, O1→O2 the form, O2→O3
delta delivery, O3→O4 lazy delivery. Addressing and action arguments are
identical across the fact-set and form changes, so a live comparison isolates
the projection change rather than measuring a different executor path.

The decision fact set keeps the decision allowlist (`label`, `value`, `price`,
`prices`, `labels`, `text`, checked/selected/expanded state, and `disabled`)
and removes capture-health facts (`ax`, `attached`, `detached`, `viewport`) and
the normalized subtree `text` when a non-empty `label` already names the
entity. Cards keep `price`, `prices`, and `labels`. An entity without a label
keeps `text`, because it is the only identifier. The H4 gate
(`check_reduction`) rejects a reduction that drops a fact the task declared
needed; a missing fact is a loss, not `unknown`.

The projection itself stays lossless. One delivery policy
(`state_core::delivery`) applies the fact set, clips long values, hides a false
boolean, keeps `unknown` as unknown, and merges an equal `prices` into `price`.
It returns every kept fact plus a reason for each hidden or clipped fact, so
`state_read`, compact observations, expansions, and the H4 gate read the same
result. A fact that was never projected has no omission entry; a fact hidden by
the policy always does.

The MCP bridge accepts `--fact-set full|decision`; the default is `full`. The
flag changes delivered facts only. Entity ids, action ids, and validation
material stay the same, so one arm can be launched with `decision` without
changing how actions are addressed.

## Trace evidence

A trace pins a schema version and records, for every capture, its generation,
connection epoch, invalidations, dirty scopes, and per-kind scope statuses. It
also records materialized observations and reads with their serialized request
and response. `Trace::replay_captures` uses the recorded epoch and invalidation
sequence, starts a fresh builder after a reconnect, and verifies state ids,
scope statuses, and dirty scopes. A capture also records how many attempts the
session accepted for its observation; a dirty-scope retry consumes state ids
without delivering those states, so replay reserves the same ids before the
delivered capture. That keeps replay deterministic instead of depending on
whether a retry happened under load. The agent view contains only versions and
agent-facing events; observations, reads, captures, and oracle data stay
operator-side.

## Replay comparison

`replay` rebuilds recorded captures and runs the same predicates through Flat
scan, Flat+bitmap, and BP+bitmap. Every state is checked for identical state id,
node/ref counts, projection, and query results before any verdict. Per-state
rows keep decode, build, projection, index, query, and serialize latency
separately, plus CDP bytes, nodes, text, payload, topology, bitmap, and peak
build. Backend totals stay separate; a hardware-counter claim is only made when
counters were measured (currently `None`). H1–H3 verdicts use the measured
basis and n, and an empty replay is insufficient data.

## Delivery comparison

O3 is O2 delivery plus patches; O4 is O3 with overview/expand selection. Both
run the same bundle through the same executor and success check. After every
patch application the delivered view is compared with a full materialization;
a mismatch is a desync, not a cheap success. `DeltaReport` keeps every pair,
counts lost bases, checkpoints, resyncs, and redundant history tokens, and
states supported / no advantage / regression / insufficient data with n and a
token range. It never changes the default mode.

## Workspace layout

```text
crates/
  state-core/       canonical state, projection, read envelope, cursors
  adapter-api/      transport-neutral adapter trait, capability report, mock
  adapter-cdp/      direct CDP adapter and blocking transport
  engine/           capture session, action executor, TaskSpec, trace recorder
  eval/             task bundles, OpenCode session harness, baseline runner, reports
  harness/          minimal MCP tool bridge over canonical state and CDP
```

The adapter decision is direct CDP, recorded in
[ADR 0001](adr/0001-adapter-choice.md); browse cannot expose the raw snapshot and
event stream required by Stage 1 without modifying browse itself. `eval` is the
local harness for the Stage 1 gate.

`harness` is the MCP surface. It owns one adapter, one capture session, and one
executor, and advertises nine tools: `state_navigate`, `state_snapshot`, `state_scroll`,
`state_observe`, `state_expand`, `state_entities`, `state_plan`, `state_read`,
and `state_act`. A snapshot
carries an opaque `state_id` and opaque action ids. `state_core::bounded` owns
the delivery decision: it selects actions from the projection, applies the cap,
and returns an `Envelope` (`state_id`, distinct `observation_id`, scope,
coverage, freshness, truncation, cursor, budget), per-action fetch hints, and an
explicit reason and count for every hidden action or fact. `harness::surface`
only formats that result: action lines and long-run collapse. `state_observe`
captures and returns region counts plus a page-order sample; with
`refresh: false` it formats the stored state instead of capturing again, so an
operator tool can render the same observation it already holds. `state_expand`
reads the stored projection and returns one region, a case-insensitive query
match, or the page after a continuation cursor under the same envelope; it never
observes or mutates the browser. A cursor is bound to the observation's state,
scope, projection, query, and order, so a new capture cannot resume it.
`state_entities` reads the stored projection and lists entities by region,
substring query, or explicit ids. Unlike `state_expand`, it is entity-first: a
text-only table row with no action is still addressable and readable. Table rows
carry `key` (first cell) and `cells` (cell texts in order) in the decision fact
set, so a row is not reduced to a clipped `text` fact. `state_entities` can also
return header-keyed `fields` (including group prefixes such as
`Precipitation (mm) 24-hr Total`) when asked with `include_fields=true`; fields
stay out of the default delivery so compact observations do not grow. This is a
read surface: it never captures, scrolls, or clicks.
The MCP `state_entities` text payload, including plan and omission ledger,
fits 16 KiB of compact UTF-8 JSON. This is not a provider token limit.
The count cap remains an upper bound. `matched` covers the selection;
the page ledger counts the suffix starting at `offset`. Repeat the same
selection with `state_id` and `offset=next_offset`. The offset is a position,
not an opaque query cursor. Oversized single items return an explicit
`oversized_entity_id` for direct reading; the next page advances past it.
Fact omission reasons are aggregated in the ledger, with exact names still
on each entity. If metadata alone cannot fit, the tool returns an error.

`state_find(state_id, child_label)` searches direct leaf children
of projected generic click listeners in the stored fresh complete DOM.
An ordinary name search without a role, for clicks or without a kind,
also returns any such matches under `delegated`. Its cap and counts are
independent of entity candidates. Both paths accept the parent region.
Exact trimmed text or an exact `aria-label` locates focusable candidates
with a unique declared label. Plain `ul/ol > li` leaves without `role`,
`tabindex`, `aria-label` or `aria-labelledby` can instead use trimmed
text, checked against sibling subtree text and labels, even if hidden.
Each returns its canonical `child_label` and the parent's `action_id`.
Both text and label are limited to 400 UTF-8
bytes. These are pointer addresses, not inferred actions. No default
projection growth. `state_act` accepts only the canonical label with that
parent and pin, excluding `controlled_by` and batch input. The original
child is the geometry and hit target. CDP checks the original parent,
direct membership, listener presence, enabled state, label, direct text,
`aria-current`, uniqueness and address-specific attributes at each sample. Handler identity and
recipient are unknown. A changed node under the same journal key conflicts;
the parent cannot supply child effect evidence. Semantic replay rejects
child bindings pending independent material support.
`state_plan` keeps an optional in-memory checklist. The current plan is attached
to every read/observe/act response and a short hint appears while no plan
exists; plan updates never change state, observation, entity, or action ids.
This is a memory buffer, not an answer gate. `state_navigate` and `state_act`
accept `compact: true` and `cap`, so a multi-turn session does not pay for the
full 35–42 KB snapshot on every turn.
A capture returns one pinned `ObservedState`; `full_view` and `compact_view`
render the same handle, so a compact act never materializes the full snapshot
and the MCP layer chooses a rendering form rather than a different method. A
newer capture invalidates the old handle; rendering it is an error, not a mix
of the old ids with the new page.

Compact `controls` previews (at most 20) can cross-reference `action_id`
and `operation` for a unique projected click, fill or select on the entity
root. `entity` is a read address, never an action reference. The reference
does not imply enabledness or replace material validation. `cap`, `shown`,
the action ledger and cursor describe the page-order `surface` lines, not
these separate control previews. An observed nonempty select domain can
include `option_count` and `choices` (label/value, plus `marked_disabled`
on positive evidence). Include whole observed lists only, sharing 32
options and 1024 UTF-8 bytes of labels and values per view; a count
without choices signals omitted detail. Missing evidence is not an empty
domain. A projected count can itself be capped at 128.

Full and compact pages also offer `select_arguments.items` independently
of the action-line cap. Each carries its own select operation, action ID,
entity read address, name, optional heading and choices in the enclosing
state. Give priority to lists whose ordered labels, values or disabled
markers changed on the same node since the preceding comparable complete
DOM observation. A selection change alone or a recreated node does not
qualify. This is a ranking hint, not causal evidence. Within each tier
compact root controls consume the shared budget first, without duplication;
supplemental names and headings count against the byte limit.
`state_find` uses a fresh budget restricted to delivered actions matching
the requested name, role and kind themselves. `omitted` counts skipped
domains (including multiple selects, missing options and over-budget lists).
Never attach choices from the owning entity to a child action.

Require fresh complete DOM evidence with no pending capture, checkpoint
gap, navigation error or dirty scope. Only whole projected domains fit:
the projection's 128-option ceiling exceeds the 32-choice delivery budget.
`repeated_value` marks collisions within one list; `current` requires
live option identity and matching captured value, not initial markup.
Absent markers do not certify enabledness or selection. No list proves
application completeness, stability after another write, or dispatch.

Both renderings can include `control_groups` for entities with multiple
projected actions. Each `owner_entity` is a read address. Its `targets`
carry individual action IDs, operations, roles, names and optional headings
from the pinned projection, never the owner's value or status. Eligible
targets are fills, selects and clicks on radios, checkboxes and switches.
In projection order, skip unnamed or over-budget targets and count them in
`omitted_targets`. The group preview has its own global budget of 20 targets
and 1024 UTF-8 bytes of name, role and heading, independent of action lines.
Absence is not evidence that no other fields exist. Sharing an owner does
not imply independence, enablement, or a recommended sequence. Relative
delivery uses the same acknowledged, exact-section reuse rule as `controls`.
The full `state_snapshot` remains the compatibility and addressing contract.
`state_read` reads the
stored projection and never touches the browser; facts hidden by the selected
fact set come back with their omission reasons, and clipped values carry a
truncation reason. `state_act` rejects an action
from another state, prepares it through `state_engine::action::prepare_action`,
validates the material context, executes through the shared executor, and
returns the dispatch and effect axes separately. One internal encoder turns a
projected action id into `ActionRef`, `ActionRevision`, `BindingRevision`, and
`EntityRef`; `prepare_action` is the caller-facing preparation, and the harness
and the eval runner share it. A prepared action is pinned to its projection's
`state_id`, so it cannot execute against a later capture. A capture failure
after dispatch is
reported next to the outcome, because the action may already have happened. A
navigation that does not reach a complete document still returns the reached
URL, the captured state, and `navigation_error`, so a caller can inspect the
page instead of losing it. The bridge exposes no selector and no raw CDP
command. `docs/live/opencode-mcp.json` shows the local MCP entry.

Keyboard operations use that same preparation and executor, not a bypass:
`state_act.operation` defaults to the projected kind, `press` focuses an
existing action's target and sends a supported command key, and `type` inserts
`value` at the current selection on a Fill target. `ActionOperation` is resolved
inside engine preparation; `ActionKind::Type` maps to adapter `Input::Text`,
whereas Fill maps to `Input::Fill`. No extra tool, selector, global focused-node
shortcut, or agent loop is introduced. Mixed value/key/code arguments and
incompatible operations fail before dispatch instead of silently ignoring input.
The key-only Fill fallback remains compatible. Request ids distinguish
operation as well as state, action, and supplied arguments. Both operations
retain material validation, the executor journal, and separate dispatch/effect
statuses; observed fixture effects do not turn into a built-in success oracle.

CDP activates the page before focusing a keyboard target, then checks that the
attached node is the active element in its own document/shadow root and that
the document has focus. Without page activation a focus handler can be deferred
until input, redirecting text after a misleading activeElement-only check.
Detected redirection sends no keyboard input and returns a conservative unknown
outcome because focus preparation itself can have effects. This is not atomic
with page JavaScript. Command-key dispatch supplies native virtual key codes
and Enter/Space text where needed, rather than only satisfying JS key listeners.
Modifier chords and printable key presses are deliberately unsupported by the
MCP operation; Type inserts Unicode text but does not synthesize per-character
key events. Contenteditable discovery, unexposed focus targets, and arbitrary
caret positioning remain separate work.

`StateBuilder` rejects a capture from another `connection_epoch`, an inverted
or overlapping capture interval, an older generation, and a regressed document
epoch before publishing a state. `state_id` includes the connection epoch and a
per-builder sequence. Switching targets resets page history and resync tracking
but preserves the builder's sequence, including ids consumed by capture retries.
