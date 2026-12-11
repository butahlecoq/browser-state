# Contributing

## Branches and PRs

`main` is protected. Do not push directly to it.

1. Start from `main` and create a short-lived branch:
   `feat/…`, `fix/…`, `refactor/…`, `docs/…`, or `spike/…`.
2. Commit with an imperative subject and a body that names the contract.
3. Open a PR with `Closes #<issue>` and the template.
4. Wait for the required checks: `test`, `scenarios`, `tla`.
5. Squash-merge; delete the branch.

The GitHub issue and project item stay `In Progress` until the PR is merged,
then move to `Done` with a comment that cites the commit and the checks.

## Releases

- Semver tags: `vMAJOR.MINOR.PATCH`.
- Every user-visible change goes under `## [Unreleased]` in `CHANGELOG.md`.
- On a release, move the section to the version and date, tag `main`, and push
  the tag. `.github/workflows/release.yml` builds the harness binary and creates
  the GitHub release with checksums.
- A release is warranted after a milestone or a measured QA baseline, not on
  every merge.

## Checks

Run the same checks locally before opening a PR:

```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo test -p state-harness --test scenarios
scripts/check-tla.sh
```

`scenarios` needs Chromium (`BROWSER_STATE_CHROMIUM` or an installed browser).

## Scope

- One general solution for any site; no site selectors, routes, or task branches
  in `crates/`.
- Evaluation and QA plans are harness/eval data, not MCP tools.
- The browser MCP exposes primitives: state, find, act, wait, eval. Whole
  scenarios belong in the harness.
- If code and `docs/spec-v0.1.ru.md` disagree, the spec wins; open an issue
  before changing a contract.

## Benchmarks

Benchmark runs are evidence, not CI. Record the run directory, product commit,
suite hash, model, and limits in a report under `docs/reports/`. Never replace
or retry a valid failure.
