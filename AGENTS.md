# AGENTS.md

Guidance for contributors and coding agents working in this repository.

## Sources of truth

0. `CREED.md` — the primary rule. One general solution for any site; better
   through state work, not site-specific tools or task branches.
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
cargo test -p state-harness --test scenarios   # real-browser e2e, ~5 s
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --all --check
node --test packages/state-layer/test/*.test.mjs
scripts/check-tla.sh                           # TLA+ protocol models, needs JDK 21
```

`scenarios` is the per-commit gate for state logic: it drives the real MCP
surface against a local browser fixture (late content after a click, fill,
select, checkbox, form submit with navigation). It needs a browser; set
`BROWSER_STATE_CHROMIUM` or install Chromium. CI runs it in its own job with a
downloaded Chrome.

CI runs the same checks. Do not weaken lints to avoid fixing a real
problem; allow a specific lint locally with a short reason only when the pattern
is intentional.

## Layout

- `crates/state-core/` — transport-agnostic. No WebSocket, CDP, MCP, or CLI
  types.
- `crates/adapter-api/` — adapter trait, capability report, mock adapter.
- `crates/adapter-cdp/` — direct CDP adapter and blocking transport.
- `crates/engine/` — capture session, actions, `TaskSpec`, trace recorder.
- `crates/eval/` — run harness, replay, live protocol, oracle, reports.
- `crates/harness/` — minimal MCP tool bridge over canonical state and CDP.
- `packages/state-layer/` — browse-runtime state layer: material resolver,
  provenance, effect verification, trace v1, exact/semantic replay, and a mock
  transport. Consumed by the Pi harness; no browser dependency of its own.
- `specs/tla/` — TLA+ protocol models for ref epochs and dispatch/effect; TLC
  runs in CI and mutant configs must be rejected.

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

## GitHub tracking

**Every unit of work goes through the board.** This is not only for code:
investigations, spikes, comparison runs, harness changes, and agent-initiated
exploration start as an issue, move to `In Progress` before work begins, and
close with evidence. Chat is never the work item. If an existing issue covers
the work, update that issue; otherwise create one and add it to
`docs/plan.md` in the same change.

Work is tracked as GitHub issues on the public board, not in chat, TODOs, or
commit messages alone.

- Board: <https://github.com/users/butahlecoq/projects/2/views/2>
- Repository: <https://github.com/butahlecoq/browser-state>
- Milestones mirror the stages: `1`–`5` for the landed stages, `6` for
  **Pre-live hardening**. Every issue belongs to exactly one stage milestone.
- Labels: one `area/*` and one `type/*` per issue. Use `hypothesis/H*` when the
  work produces evidence for a named hypothesis.
- Status flow: `Todo` → `In Progress` → `Done`. Nothing is worked on while it
  is still `Todo`; nothing is `Done` before CI is green and the close comment
  cites evidence.

Project metadata currently in use:

| Item | Id |
|---|---|
| Project | `PVT_kwHOAzhUSM4BtutH` |
| Status field | `PVTSSF_lAHOAzhUSM4BtutHzhr2uec` |
| `Todo` | `f75ad846` |
| `In Progress` | `47fc9ee4` |
| `Done` | `98236657` |

If an id stops resolving, rediscover it rather than guessing:

```bash
gh project field-list 2 --owner butahlecoq --format json
gh project item-list 2 --owner butahlecoq --format json --limit 100
```

### Starting an issue

1. Pick the next issue from the current milestone. Read its dependencies; do
   not start a dependent issue against an unmerged contract.
2. Confirm the issue has a scope, acceptance criteria, and at least one
   negative/incomplete case to verify.
3. Assign yourself and move the item to `In Progress`:

```bash
gh issue edit <number> --add-assignee @me
gh project item-edit --id <item-id> --project-id PVT_kwHOAzhUSM4BtutH \
  --field-id PVTSSF_lAHOAzhUSM4BtutHzhr2uec \
  --single-select-option-id 47fc9ee4
```

### Creating an issue

Only create an issue when the work is not already covered. State the contract
and dependencies in the body; never encode a spec change only in code.

```bash
gh issue create --title "S5.x Short imperative title" --body-file /tmp/issue.md \
  --label area/core --label type/feature --milestone "Pre-live hardening"
gh project item-add 2 --owner butahlecoq --url <issue-url>
```

New issues start in `Todo`. Add them to `docs/plan.md` under the matching stage
in the same change that creates them.

### Finishing an issue

1. Run the three repository checks and keep the output.
2. Update `docs/architecture.md` when a boundary, invariant, or contract
   changes. Update `docs/plan.md` when stage scope or the issue map changes.
3. Create a short-lived branch (`feat/…`, `fix/…`, `refactor/…`, `docs/…`,
   `spike/…`). Do not commit directly to `main`; it is protected.
4. Commit with an imperative subject and a body that names the contract
   affected. Put `Closes #<number>` in the pull request body, not the commit.
5. Push the branch and open a PR with the template. Wait for the required checks
   explicitly: `test`, `scenarios`, `tla`.

```bash
gh pr create --fill
gh pr checks --watch
```

6. Squash-merge and delete the branch. The merge to `main` closes the issue.
7. Add a close comment with the merge commit and what was verified. If the issue
   auto-closed, comment anyway; the comment is the record, not the state.
8. Move the board item to `Done`:

```bash
gh project item-edit --id <item-id> --project-id PVT_kwHOAzhUSM4BtutH \
  --field-id PVTSSF_lAHOAzhUSM4BtutHzhr2uec \
  --single-select-option-id 98236657
```

Do not reopen a completed milestone to add leftover work. File a new issue in
the appropriate milestone and link the original.

Releases are semver tags on `main` after a milestone or a measured QA baseline.
Update `CHANGELOG.md`, tag `vX.Y.Z`, and push the tag; the release workflow
builds the harness binary and creates the GitHub release. See `CONTRIBUTING.md`.

### Evidence rules

- Never claim a check passed without the command output or the CI run id.
- A close comment names the commit and the contract it changed; "done" alone is
  not evidence.
- Live H4–H7 results require user-supplied tasks, oracles, reset procedures, and
  a model/agent harness. Do not invent tasks, oracle values, or model outcomes.
  Mark a series `insufficient data` when those inputs are absent.

## Workflow

- Keep changes scoped. Separate pure refactors from behavior changes.
- Add tests for the contract being changed, not only for the happy path. Include
  at least one negative/incomplete case (dirty scope, unknown count, expired
  cursor, stale target).
- Commits: imperative subject, body explains the contract affected.
- PRs: link the issue, list what was verified, and call out any deliberately
  unsupported case.
- Keep the code, `docs/architecture.md`, `docs/plan.md`, the issue, and the
  board consistent in the same change. A merged contract with a stale board item
  is incomplete work.

## Testing style

- Unit tests live next to the module; cross-crate/e2e tests live in `tests/`.
- Topology tests compare Flat and BP against the same fixtures and generated
  forests, plus a simple reference model where useful. Do not assert against a
  second copy of the implementation.
- Evaluation code records outcomes; it does not tune the agent mid-run.
- Never put oracle values or hidden annotations into the agent context or a
  public trace fixture.
