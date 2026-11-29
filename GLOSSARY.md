# Browser-state

The shared language for the browser-state experiment. Terms here describe the
live evaluation protocol; implementation details belong in the spec and
architecture.

## Language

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
