# Contributing

## Tracking outcomes

Use the [board](https://github.com/users/butahlecoq/projects/2/views/2)
for work we intend to ship or publish. Local exploration and
disposable spikes need no issue. Track a decision or deliverable once,
not every hypothesis, run or follow-up within it.

Reuse an open issue when it fits. Otherwise describe the outcome, dependencies
and a failure case, choose the relevant active milestone, one `area/*` and
one `type/*` label, and link it from `docs/plan.md`. Assign the issue and
move it to `In Progress` before preparing the change for review. Resolve
contract ambiguities in the issue before shipping an interpretation.

## Branches and PRs

`main` is protected. Do not push directly to it.

1. Start from `main` and create a short-lived branch:
   `feat/…`, `fix/…`, `refactor/…`, `docs/…`, or `spike/…`.
2. Commit with an imperative subject and a body that names the contract.
3. Use the PR template. Use `Closes #<issue>` for a completed outcome or
   `Refs #<issue>` for a contribution to ongoing work.
4. Wait for required CI including `test`, `scenarios`, `tla` and `paired-costs`.
5. Squash-merge; delete the branch.

Once the outcome is complete and merged, cite the commit and check results
in the issue and move it to `Done`. Keep broader ongoing work `In Progress`.

## Releases

- Semver tags: `vMAJOR.MINOR.PATCH`.
- Every user-visible change goes under `## [Unreleased]` in `CHANGELOG.md`.
- On a release, move the section to the version and date, tag `main`, and push
  the tag. `.github/workflows/release.yml` builds the harness binary and creates
  the GitHub release with checksums.
- A release is warranted after a milestone or a measured QA baseline, not on
  every merge.

## Checks

Run checks relevant to the change locally. For docs, check references and
the diff. For state logic, include real Chromium scenarios. See
`.github/workflows/ci.yml` for the full CI matrix.

```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo test -p state-harness --test scenarios
python3 -m unittest discover -s benchmarks/runners -p 'test_*.py'
node --test packages/state-layer/test/*.test.mjs
scripts/check-tla.sh
```

`scenarios` needs Chromium (`BROWSER_STATE_CHROMIUM` or an installed browser).
For topology changes compare Flat and BP on the same fixtures and generated
forests. Every captured node needs a path or an explicit exclusion reason.

## Scope

- One general solution for any site; no site selectors, routes, or task branches
  in `crates/`.
- Evaluation and QA plans are harness/eval data, not MCP tools.
- The browser MCP exposes primitives: state, find, act, wait, eval. Whole
  scenarios belong in the harness.
- If code and `docs/spec-v0.1.ru.md` disagree, the spec wins; open an issue
  before changing a contract.

## Benchmarks

For published results, record the product commit, suite hash, model, limits
and a private run identifier. Keep raw runs private. Report where the
decision lives; use `docs/reports/` for reusable studies. Freeze scoring
before the run and retain valid failures. Live H4–H7 claims need supplied
tasks, oracles, reset procedures and a model/agent harness; otherwise mark
the series `insufficient data`.
