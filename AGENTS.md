# AGENTS.md

Guidance for contributors and coding agents working in this repository.

## Sources of truth

1. `docs/spec-v0.1.ru.md` — the specification. Do not silently change its
   contracts; update it deliberately or record the decision in an issue.
2. `docs/architecture.md` — component boundaries and invariants derived from
   the spec.
3. `docs/plan.md` — stages, hypotheses, and the issue map.

If code and spec disagree, the spec wins. If the spec is genuinely ambiguous,
open an issue with the alternatives before implementing one.

## Commands

```bash
mise install
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --all --check
```

CI runs the same three checks. Do not weaken lints to avoid fixing a real
problem; allow a specific lint locally with a short reason only when the pattern
is intentional.

## Layout

- `crates/state-core/` — transport-agnostic. No WebSocket, CDP, MCP, or CLI
  types. This is the only crate today.
- `crates/adapter-*/` — browser adapters, added after the S1.1 spike.
- `crates/eval/` — TaskSpec runner, replay, oracle, reports.

Keep modules deep: a small public interface over a meaningful implementation.
Do not expose backend details (Flat/BP) through semantic APIs.

## Invariants to preserve

- `state_id` (engine knowledge) and `observation_id` (delivered context) are
  different things.
- Reads never observe or mutate the browser.
- Unknown is not false, zero, empty, or fresh.
- `complete_in_scope` is not application completeness.
- Node refs never cross document or connection epochs.
- A recreated lookalike control does not inherit an old action.
- Action validation compares material context, not the whole page version.
- Dispatch status and effect status are independent axes.
- A lost response after send is `unknown`; never blind-retry a side effect.
- Flat and BP must return identical logical results for identical input.
- Every captured node is reachable or has an explicit exclusion reason.

## Workflow

- Pick an issue from the current milestone. State dependencies in the issue; do
  not start a dependent issue on an unmerged contract.
- Keep changes scoped. Separate pure refactors from behavior changes.
- Add tests for the contract being changed, not only for the happy path. Include
  at least one negative/incomplete case (dirty scope, unknown count, expired
  cursor, stale target).
- Update `docs/architecture.md` when a boundary or invariant changes, and
  `docs/plan.md` when stage scope changes.
- Commits: imperative subject, body explains the contract affected.
- PRs: link the issue, list what was verified, and call out any deliberately
  unsupported case.

## Testing style

- Unit tests live next to the module; cross-crate/e2e tests live in `tests/`.
- Topology tests compare Flat and BP against the same fixtures and generated
  forests, plus a simple reference model where useful. Do not assert against a
  second copy of the implementation.
- Evaluation code records outcomes; it does not tune the agent mid-run.
- Never put oracle values or hidden annotations into the agent context or a
  public trace fixture.
