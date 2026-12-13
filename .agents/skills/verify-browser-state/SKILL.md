---
name: verify-browser-state
description: Verify browser-state MCP changes in real Chromium. Use for stdio readiness, search, form actions, delayed effects and tab isolation, or to capture request/response evidence.
---

# Verify browser-state

## Launch

From the repository root on Linux, use the repo Rust toolchain, Bash, jq,
Git and Chromium. Set `BROWSER_STATE_CHROMIUM` to the executable if it is
outside `/usr/bin/chromium`. Run:

```bash
cargo build --locked -p state-harness
.agents/skills/verify-browser-state/verify doctor
```

Doctor launches `cargo run --locked -p state-harness` on private stdio and
closes stdin after the probe. Every drive starts its own headless Chromium
and seeded HTTP fixture on `127.0.0.1:0`. No accounts or migrations. Parallel
runs use distinct temporary profiles and ports. The helper clears shared
CDP, target and profile settings; use it rather than attaching to a live tab.

## Doctor

Run `verify doctor` as above first on any failure. Require exit 0 and
`true`: MCP initialization identifies `browser-state-harness`, and a read-only
`state_tabs` list returns exactly one `about:blank` page. Check the recorded
revision, working tree and Chromium version against the intended build.

## Drive

Read [the feature index](features/README.md) and run each listed journey for
the feature. For example:

```bash
.agents/skills/verify-browser-state/verify drive tabs_open_switch_and_close_keep_refs_scoped
```

`drive` runs one exact `crates/harness/tests/scenarios.rs` test. It sends
`tools/call` through the real in-process MCP handler and CDP adapter. Only
doctor exercises stdio framing. These fixtures do not measure live-site QA.

## Evidence

Each invocation prints its private `Evidence:` directory under
`${XDG_CACHE_HOME:-$HOME/.cache}/browser-state-proof.*`. Retain `run.log`,
`exit`, and `doctor.jsonl` or `scenario.log`. Require exit 0, one passed
scenario and matching `request`/`response` pairs. Read `result.content[0].text`
as JSON on success or error text on rejection. Cite the feature ID, paths,
action, resulting state and independent effect from the map. Acknowledgement
alone proves dispatch only. Use public MCP paths against the real browser;
keep mocks behind existing external boundaries. If substituting a dry run,
observe which side effects actually happened and report uncovered paths.

## Cleanup

On success or failure, EOF or test return drops the owned browser; the fixture
listener exits with the test. The helper removes its short `Scratch:` directory
on exit. Check that the logged scratch path is gone and the evidence files
remain readable. After a forced interruption, check process arguments for
that exact scratch profile and stop only the owned PID before removing that
directory. Never kill by name. Missing `exit` means incomplete proof.
