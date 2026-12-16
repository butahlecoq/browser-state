# Changelog

All notable changes to this project are documented here.
The format follows Keep a Changelog; versions follow SemVer.

## [Unreleased]

### Changed

- `state_find(name=…)` can return delegated click addresses alongside direct
  matches. Physical clicks avoid recognized nested controls. After a single
  acknowledged click without `expect`, CDP allows short control animations
  to finish before capturing the next observation.

- `state_find` now returns matching actions before the row limit, marks
  repeated targets with `same_target_as`, and recognizes exact stored
  readonly text input values. Combined role and action filters apply to
  one control. `actions_omitted` includes filtered siblings.

- `state_wait(settle=true)` now captures the page after a network timeout
  and counts redirected requests once. A timeout still reports `timeout`.

- `state_find` and `state_act` can address a plain direct list item by
  unique trimmed text under a delegated list click listener. Hidden
  duplicates and changes to either pinned node prevent dispatch.

- Explicit tab switches activate the selected page before capture. CDP
  refuses hidden click points while background reads remain passive.

- Predicate results identify decisive leaf witnesses or relevant missing
  evidence, distinguishing baseline gaps from unresolved observations.

- Stale MCP state pins return bounded stored recovery context or an
  explicit refresh instruction while remaining tool errors.

- Predicate waits stop inconclusively when missing baseline evidence
  precludes satisfaction. Repeated unknowns back off; malformed property
  checks receive more specific guidance.

- Clients retaining a materialized page can pass `applied_observation_id`
  to `state_observe` or `state_act` for exact section reuse.

- Explicit deltas include bounded projected entity changes, with separate
  counts for unresolved owners and omitted witnesses.

- `state_wait` accepts `state_id` + `expect`; `state_act` can wait for
  an explicit expectation with `wait_ms` without repeating the action.

- `state_read` and `state_act` accept bounded `expect` conditions with
  three-valued results, entity facts, count thresholds and logical composition.

- `state_act` and `state_act_batch` accept `click`, `fill` and `select`
  as optional assertions of the projected default. Conflicting assertions
  reject the request before dispatch. Omission is still preferred.

- Native single selects with an observed explicit value now support
  `value_equals` verification. `evidence.selection` identifies the chosen
  option and `selection_changes` reports changes on other selects.

- `state_act` and `state_act_batch` can include `content_changes`: up to
  four rendered text excerpts from the final observation, with clipping
  and omission indicators.

- Repeated actions can show a nearby heading or fieldset legend. Search
  for the heading in `state_find`, `state_expand` or `state_entities`.

- `control_changes.focused_action` identifies an observed focused control
  even when the next action inventory is clipped.

- `state_act` and `state_act_batch` can report `control_changes` for
  related controls from existing observations, including radio peers.

- MCP actions show `requires` for default fill, select and press inputs.
  Invalid operation or input types reject the entire batch before dispatch.

- The CDP transport now moves validated results out of response envelopes,
  avoiding a deep copy of each DOM snapshot and accessibility tree.

- `state_act` and dispatched `state_act_batch` items return bounded evidence
  and `observed_value` (128 characters, with truncation marked). A changed
  URL or control alone no longer implies `satisfied`. A directly observed
  mismatch on a fill returns `unsatisfied` at capture time.

### Fixed

- Network idle waits process request completions arriving between CDP
  commands instead of timing out with a stale pending count.

- Verify fields nested inside composite entities against the live property
  of the actual control rather than facts on the enclosing entity.

- Require a checkpoint after a capture event gap, even if a full refresh
  matches the previous observation. Reject partial or stale delta bases.

- Verify batch fills against captured input and textarea properties rather
  than initial HTML attributes. `DomNodeCapture` and `DomNode` now carry
  `current_value`; use `None` when unknown. A matching substring alone no
  longer verifies a `type` insertion.

- Expire read cursors across tab rebinds without reissuing their tokens.
  Rust `ReadRegistry::mint` now returns `Result` to report sequence exhaustion.

### Removed

- Rust callers of `state_core::delivery` should use `DeliveredEntity` and
  `deliver_entity` instead of `FactDelivery` and `deliver_entity_facts`.

### Verified

- State-first full `qa-combined-v1` run: unified MCP 12/12, 273.8 s, 143.1k
  input tokens, 70 calls, all `state_*`; browse 12/12, 510.0 s, 204.3k, 120.
  The earlier compat run (77 browse calls) is historical.

### Added

- One tool declaration for the MCP catalog and runtime argument validation; one
  browse snapshot renderer over `SnapshotView`.
- `DeliveredEntity`: previews and read views render kept facts and omissions from
  one record, so a fact hidden by the fact policy cannot leak into a preview.
- `TabLease` and `ObservationLedger` inside the session; tab switching is one
  reset seam, not nine hand-cleared fields.
- One search model for `state_find`, `state_entities`, and `state_expand`; one
  field set, bound, and ranking.
- One material-name cascade shared by projection, stored validation, and the
  live adapter; the adapter gathers candidates, Rust decides.
- ADR 0005 and the browse-fork plan: one state engine, browse as an opt-in
  compatibility edge and a fork shell, not a second runtime.
- State-first default catalog; `browse_*` is opt-in via `--browse-compat`.
- `state_tabs` list/open/switch/close, an owned tab when attaching to a shared
  browser, and stale-ref rejection after a switch.
- Browse-compatible tools in the same MCP: `browse_status`, `browse_navigate`,
  `browse_snapshot`, `browse_click`, `browse_fill`, `browse_select`,
  `browse_eval`, `browse_tabs`, with snapshot-scoped `ref=eN` handles.

### Removed

- The structured plan arm (`qa_plan`, `PlanStep`, plan arrays) and its reports.
  QA measurement returns to natural-language tasks and the agent arm; the
  `state_plan` checklist tool remains.

## [0.1.0] - 2026-12-11

First public baseline of the state-first browser MCP.

### Added

- Canonical state with coverage, freshness, unknown, omission reasons, and
  epoch-scoped refs.
- Deterministic semantic projection over flat and BP topologies.
- MCP primitives: navigate, observe/snapshot, expand, find, entities, read, act,
  act_batch, wait, eval, plan checklist.
- Material action validation, dispatch/effect separation, lost-response
  `unknown`, and no blind retry.
- Live AX control state (`checked`, `selected`, `expanded`, `pressed`, `value`)
  and informational post-action effect details.
- Batch entity read and compact post-action diff.
- QA benchmark section (`qa-combined-v1`, 12 scenarios) and a harness
  plan-driven QA runner (`qa_plan`) with semantic targets and ambiguity stops.
- TLA+ models for refs, dispatch, omissions, batch, delta, domain, settle,
  eval, and a mutant harness.

### Evidence

- Combined v3: state 11/11, 250.4 s / 130.0k tokens / 53 calls versus browse
  11/11, 220.7 s / 177.4k / 53.
- QA compact: state 12/12, 378.1 s / 178.0k / 89 versus browse 12/12,
  431.3 s / 197.7k / 107.
