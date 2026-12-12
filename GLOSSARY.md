# Browser-state

The shared language for the browser-state experiment: the state/observation/
context model, the action and data surfaces, and the live evaluation protocol.
Implementation details belong in the spec and architecture.

## Language

### State and observation

**Browser world**:
The live browser and its pages as they actually are, including everything not
captured. A **browser state** is a model of it, never the world itself.
_Avoid_: Environment, page, universe

**Browser state**:
An epoch-bound, purpose-relative model of the **browser world**: captured facts,
affordances, coverage, and freshness for a declared scope. It is not the live
page and not the **decision context**.
_Avoid_: Snapshot, world, truth

**Projection**:
A deterministic reduction of a **browser state** into regions, entities, facts,
and actions. A projection is a view of the state, not the state itself.
_Avoid_: State, observation

**Observation**:
The browser-derived evidence selected from a **browser state** for one decision.
It may be compact or expanded, but it is evidence, not the whole **decision
context**.
_Avoid_: State, context, prompt

**Decision context**:
Everything the model sees at one turn: task, instructions, **observation**,
action history, notes, **plan**, and tool results. The model chooses from this
construct, not directly from **browser state**.
_Avoid_: Observation, prompt

**Session context**:
The accumulated **decision context** across a session. **Context management**
decides what survives into the next decision context.
_Avoid_: History, transcript

### Surfaces

**Action surface**:
The actions a **browser state** exposes as admissible for its entities. An
exposed action is a candidate; the executor and **execution capability** decide
whether it can run.
_Avoid_: Actions, buttons

**Execution capability**:
What the adapter and executor can technically do, such as click, type, run
JavaScript, or use CDP. It is broader than the **action surface**.
_Avoid_: Action surface, tools

**Material identity**:
The facts that must match for a live control to be the same target: role,
accessible name, field, and value class. The name comes from one cascade, not a
per-layer policy.
_Avoid_: Selector, locator

**Data surface**:
The non-interactive facts a **browser state** exposes, such as text, labels,
values, and table cells. It is as much part of the state as the **action
surface**.
_Avoid_: Content, read-only actions

### Epistemic status

**Evidence**:
Facts derived from a **browser state** and delivered in an **observation**.
Evidence is the part that can be grounded in the page.
_Avoid_: Context, truth

**Inference**:
A conclusion or prediction derived from evidence. It may enter the **decision
context**, but it must not be presented as **evidence** or as **browser state**.
_Avoid_: Observation, fact

**Plan**:
A harness-managed checklist of intended subgoals or steps, re-injected into the
**decision context**. A plan is memory and intent, not evidence and not a
guarantee of coverage.
_Avoid_: Todo, observation

### Correctness and evaluation

**State correctness**:
The degree to which a **browser state** covers the declared scope, stays fresh,
preserves identity, and exposes valid actions and facts. It is separate from
**context management**.
_Avoid_: Accuracy, truth

**Context management**:
The policy that selects, compacts, orders, and re-injects **decision context**
across turns. A correct **browser state** can still produce a bad decision if
context management hides or buries a needed fact.
_Avoid_: State, projection

**Coverage**:
The scopes and facts a **browser state** actually observed, with unknown and
partial values explicit. `complete_in_scope` is not application completeness.
_Avoid_: Completeness, full page

**Freshness**:
Whether observed facts still reflect the **browser world** at decision time.
Stale or unknown facts do not become fresh.
_Avoid_: Recency, version

**Delta basis**:
The base observation, state, document/connection epoch, coverage, and freshness
facts that decide whether a patch can be delivered or a checkpoint is required.
_Avoid_: Base snapshot, diff base

**Search model**:
The one field set, size bound, and ranking used by **find**, **entities**, and
**expand**. Scopes choose target fields or text fields; they do not change the
ranking.
_Avoid_: Query engine, matcher

**Tab lease**:
The page target one session owns: selection, binding, and the rule that a switch
invalidates the page-scoped view.
_Avoid_: Tab handle, target id

**Delivered entity**:
The identity, kept facts, omissions, and truncations one entity contributes to
an observation under the current fact policy. Previews and read views render
this record, not raw projection facts.
_Avoid_: Entity payload, view

**Tool declaration**:
The name and accepted arguments of one MCP tool. The catalog and runtime
argument validation read the same declaration.
_Avoid_: Tool spec, schema

**Browse ref**:
A snapshot-scoped `eN` handle minted by the one browse snapshot renderer from a
`SnapshotView`. It names an entity and its actions, not a selector.
_Avoid_: CSS ref, locator

**Observation ledger**:
The state, projection, delivery context, binding, dirty scopes, and read registry
a session holds for its leased tab.
_Avoid_: Session cache, view

**Arm shortcut**:
An attempt that used a tool or data outside its declared arm, such as shell
HTTP, a native browser, a cached page, or an oracle file. It is excluded from
results.
_Avoid_: Cheat, invalid run

### Live evaluation

**Live task**:
A user-level goal executed against a public website in a real browser, with an
operator-only oracle and reset check.
_Avoid_: Benchmark, scenario, scripted task

**Time-local truth**:
The rule that a **live task** is judged against the results visible during that
attempt, not against a property list captured earlier.
_Avoid_: Snapshot truth, golden answer

**Research-only pair**:
A paired A/B attempt that cannot support a causal claim because a reset,
manifest, or external-site condition failed.
_Avoid_: Invalid run, discarded pair

**Projection arm**:
A representation of the same captured facts under test: full base, semantic
reduction, or entity/action form.
_Avoid_: Mode, view

**Delivery arm**:
How a **projection arm** is sent to the agent: full, incremental, or lazy.
_Avoid_: Transport, format

**Structural holdout**:
A generated page family with markup and labels deliberately unlike the live
sites, used only to test whether the algorithms depend on site-specific
structure.
_Avoid_: Synthetic benchmark, fixture

**Session harness**:
The pinned agent runtime for a live attempt. It owns model choice, prompt
boundary, session history, and token accounting.
_Avoid_: Agent, driver, runner

**Quality gate**:
The rule that a representation may replace the default only if it loses no
completed **live task** and lowers total cost without a new failure category.
_Avoid_: Score threshold, speedup target

**Code freeze**:
The rule that engine and adapter behavior cannot change during a measured live
series; a generic fix starts a new series.
_Avoid_: Lock, branch freeze
