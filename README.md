# browser-state

[![CI](https://github.com/butahlecoq/browser-state/actions/workflows/ci.yml/badge.svg)](https://github.com/butahlecoq/browser-state/actions/workflows/ci.yml)

A state engine for DOM agents. It turns Chromium observations into a canonical,
versioned page state, exposes it in small semantic reads, keeps it coherent
across UI changes, and grounds actions against the exact context the agent saw.

> **Status:** v0.1 research prototype, Stage 1. The workspace currently
> contains the identity, coverage, three-valued logic, and topology contracts.
> The adapter, semantic projection, and API surface are tracked as issues.

The project asks one question: **does a better state representation improve task
success and lower total cost for an agent?** Succinct trees, deltas, and lazy
observation are independently testable changes, not assumed wins. A negative
result is a completed experiment.

The rule that governs the repository is in [`CREED.md`](CREED.md): one general
solution for any site, better than other browser agents through deliberate state
work, never through site-specific branches or task-shaped rules.

## What this is not

- Not a Playwright wrapper. It targets Chromium over CDP, with one adapter at a
  time and no Playwright runtime dependency.
- Not a claim that browser state is atomic. Captures are best-effort or
  drift-checked per scope; races become `dirty`, never silent success.
- Not a benchmark suite. Evaluation uses user-supplied tasks, replayed traces,
  and paired live runs.
- Not an LLM summarizer. The projection is deterministic for one `state_id` and
  algorithm version.

## Record once, replay without a model

Build `state-harness` with `cargo build --locked -p state-harness`. Set
`STATE_TRACE_KEY` to a private 32-byte hex key and `STATE_TRACE_VAULT` to
a new private file path in the MCP launch environment. From the repo root,
use this as the client's stdio server command:

```sh
node packages/state-layer/native.mjs record-workflow run.jsonl
```

Start the task with `state_navigate` and close stdin normally when finished.
With the same key, vault and build, replay in a fresh managed Chromium:

```sh
node packages/state-layer/native.mjs workflow run.jsonl
```

Replay performs real writes. Restore the initial site state first. The signed
log retains exploratory reads; the report lists those omitted from execution.
Use `expect` for required checks and `value_from` for live control values.
`intents_matched` alone does not establish task completion. See the
[workflow contract](docs/native-replay.ru.md) and [live results](docs/reports/semantic-replay-2026-12-14.md).

## Design at a glance

```mermaid
flowchart LR
    CDP[Chromium / CDP] --> A[Browser adapter]
    A --> B[StateBuilder]
    B --> C[CanonicalState]
    C --> Q[QueryEngine]
    C --> P[SemanticProjector]
    Q --> S[ObservationStore]
    P --> S
    S --> API[state.overview / expand / query / read_batch / diff]
    API --> Agent
    Agent --> E[Executor]
    E --> A
    A --> T[TraceRecorder]
```

Two identities are kept separate:

- `state_id` — an immutable version of what the engine knows.
- `observation_id` — what was actually delivered into the agent's context.

The core never assumes those are the same. Reads are pinned to a `state_id`;
deltas are based on an `observation_id`. See
[`docs/architecture.md`](docs/architecture.md) for invariants and module
boundaries.

## Workspace

```text
crates/
  state-core/        transport-agnostic contracts and backends
    src/ids.rs       opaque IDs, epochs, node refs
    src/coverage.rs  coverage, freshness, counts, fact states
    src/logic.rs     Kleene three-valued predicates
    src/tree/        Topology trait, Flat and BP backends
docs/
  spec-v0.1.ru.md    source specification (Russian, verbatim)
  architecture.md    component boundaries and invariants
  plan.md            stages, hypotheses, and issue map
```

## Quick start

Requires Rust stable (1.85+), or `mise`:

```bash
mise install
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --all --check
```

## How work is tracked

GitHub milestones map 1:1 to the five stages in the specification. Issues carry
a stage label, an area label, and — where relevant — the hypothesis they test.
The stage plan and current issue map live in [`docs/plan.md`](docs/plan.md).

- [Kanban board](https://github.com/users/butahlecoq/projects/2/views/2) — Status is
  `Todo` / `In Progress` / `Done`; milestones and labels carry the stage and
  area.

The first concrete deliverable is small on purpose: **one agent completes one
of our own tasks twice, once with a full projection and once with lazy
observation, with explainable traces and recovery after stale context.**

## Documentation

- [Integration handoff (RU)](docs/handoff-browser-state.ru.md) — configure the state MCP, Windows notes, and the CDP attach conflict.
- [Browse parity audit (RU)](docs/reports/browse-parity-2026-12-13.ru.md) — runtime ownership, tool contracts, observed gaps and the limits of `--browse-compat`.
- [Record and replay native MCP calls (RU)](docs/native-replay.ru.md) — strict local traces and fresh-browser playback without a model.
- [Specification v0.1](docs/spec-v0.1.ru.md) — the source of truth.
- [Architecture](docs/architecture.md) — contracts and invariants.
- [Plan](docs/plan.md) — stages, hypotheses, and exit criteria.

## License

MIT. See [LICENSE](LICENSE).
