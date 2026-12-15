# Benchmarks

This directory is the **evaluation layer**, not the product.

The product is the Rust state bridge in `crates/`: capture, canonical state,
projection, and validated actions exposed over MCP. It contains no agent, no
prompt, and no task text.

Benchmarks exist because the bridge must be tested in a real browser and
compared with other browser tools. Development happens through OpenCode, so the
runner drives external agent sessions rather than embedding an agent in the
bridge.

## Changing the model

Before switching models, run the [robustness panel](../docs/reports/model-robustness-2026-12-16.md)
to vary phrasing, page structure and intent in English and Simplified
Chinese. `robustness_control.py` checks fixture solvability in Chromium
without a provider; `robustness_panel.py` collects model sessions and
`robustness_results.py` audits them offline. Use `--repeats 1` for the
first screen and predeclare the larger run separately. The offline
scorer's tests run in CI. Live model calls are opt-in.

The [historical Native smoke panel](../docs/reports/model-regression-2026-12-16.md)
remains available to reproduce its original inventory with `model_probe.py`
and `model_regression.py`.

## Legacy-web QA

The separate [`qa-legacy-ru-v1`](tasks/qa-legacy-ru-v1.json) inventory
exercises Lib.ru directory navigation, preformatted listings and Cyrillic
decoding. The final-page check cannot certify the intermediate reading.
[`legacy_ru.py`](runners/legacy_ru.py) checks link arrivals and heading
availability as an independent operator diagnostic.

## Per-commit scenario gate

`crates/harness/tests/scenarios.rs` is the fast regression gate for state logic:
end-to-end scenarios through the real MCP surface and a real browser on a
local fixture, no public network and no model.

```sh
cargo test -p state-harness --test scenarios
```

It covers late content after a click, filling a number field, selecting an
option, toggling a checkbox, and submitting a form that navigates to a new page.
The suite caught a real gap: the projection advertised a `select` action that
the executor did not implement; that path is now implemented and tested.

The live real-site benchmarks below stay separate because they need the network,
a model session and a competitor; they are not a per-commit gate.

## Complex public sites: passive runtime panel

[complex-v1](runtime/complex-v1.json) lists 24 production services, potential
failure modes and candidate human journeys. These are diagnostic roots,
not scored QA tasks. The probe never executes the proposed journeys.
Keep this inventory separate from the original 11-root panel.

```sh
cargo build --locked -p state-harness
python3 benchmarks/runners/runtime_map.py --complex
python3 benchmarks/runners/runtime_map.py --complex --only SHOP3 MEDIA2 MEDIA3
```

Each root gets a fresh managed session and six observations. Keep JSONL
private (includes page titles). Review redirects, challenges and empty
documents before drawing conclusions. See [measurements and limitations](../docs/reports/complex-sites-2026-12-14.md).

## QA release suite

`qa-combined-v2.json` contains 24 tasks on eight hosts. QA1–12 preserve
the original comparison except QA8: follow the actual redirect link and
report the destination, without claiming an HTTP status. Keep v1 for
historical comparisons. QA13–24 add persistence across reload, filtering,
native controls, keyboard tabs, duplicate field labels, ARIA groups,
disclosures, pagination and editing after an initial result.

- Every PR: `test_qa_suite.py` runs in the existing Python discovery step.
  It exercises the real judge with missing and contradictory evidence,
  checks the task inventory and protects the v1 carry-over contract.
- Weekly and on manual dispatch: **QA live source admission** checks real
  starting conditions twice in disposable Chrome. A failed source check
  signals availability or drift, never a model failure. No model credentials
  or browse pairing are needed. Only task IDs and admission status are public.
- Paired evaluation: on a dedicated browser with the browse extension and
  model access, use the command below. Both arms share reset policy and
  limits; the runner clears cookies, cache and origin storage. Compare
  completion per task before cost. The final state does not prove the
  intermediate action sequence. Separate versions and invalid cells.

```sh
cargo build --locked -p state-harness
python3 benchmarks/runners/live_feedback.py run \
  --suite benchmarks/tasks/qa-combined-v2.json --out "$NEW_DIRECTORY"
```

These are public practice sites, not a representative sample of all
production applications. Cross-origin frames, downloads, uploads, native
dialogs and concurrent tabs still need separate coverage.

### Chinese-language QA slice

[`qa-zh-v1`](tasks/qa-zh-v1.json) exercises the real Tsinghua University
TUNA mirror service. Run it independently of the frozen release series:

```sh
python3 benchmarks/runners/live_feedback.py run \
  --suite benchmarks/tasks/qa-zh-v1.json --out "$NEW_DIRECTORY"
```

Use the same dedicated browser and reset policy as above. ZH1 replaces a
filter in a dense directory and reads a Chinese accessible description.
ZH2 changes a route and checks two generated previews. ZH3 disambiguates
repeated Chinese labels in two panels and checks independent edits.
The tasks use English instructions and Chinese UI text; they test grounding
on this site, not Chinese-language reasoning in general. No downloads or
commands are needed. Final evidence is scored, not the intermediate path.

Weekly/manual admission runs as a separate matrix job. The three tasks
share one origin and must not be added to v2 totals, treated as independent
sites or used to draw conclusions about all Chinese websites.

### Multilingual QA slice

[`qa-i18n-v1`](tasks/qa-i18n-v1.json) keeps instructions in English and
varies UI language and Unicode input. English, Japanese, Korean, Spanish
and Brazilian Portuguese each have a Python and a Django task. Persian
is Python-only; it includes a zero-width non-joiner in a search draft.

```sh
python3 benchmarks/runners/live_feedback.py run \
  --suite benchmarks/tasks/qa-i18n-v1.json --out "$NEW_DIRECTORY"
```

Python has two identically labelled search drafts and synchronized theme
selectors. Django has one draft and a theme toggle. Do not submit searches.
`stay_on_page` requires both the cited URL and a complete retained page
at the original locale and version, plus a fresh initial-state probe after
the agent. The score covers final state only. Compare locales within each
family against English; report cross-family transfer separately. Eleven
cases share two documentation sites, not eleven independent domains.
Keep results separate from QA-ZH and QA v2.

Two independent operator controls (Linux, built `state-harness`, Chromium):
`python3 benchmarks/runners/qa_unicode.py` checks exact mixed-script input
and retained unsubmitted drafts, while `node benchmarks/runners/qa_material.mjs
benchmarks/tasks/qa-i18n-v1.json` inspects identical fill material without
acting. Neither is an agent completion score.

### Cross-domain QA

Run [`qa-domains-v1`](tasks/qa-domains-v1.json) separately with the
same dedicated paired browser:

```sh
python3 benchmarks/runners/live_feedback.py run \
  --suite benchmarks/tasks/qa-domains-v1.json --out "$NEW_DIRECTORY"
```

Jorudan (Japanese rail), Mobills (Brazilian compound interest),
10000recipe (Korean cooking), Librería Desnivel (Spanish map retail)
and Aparat (Persian RTL video) have different tasks and independent
origins. `cite_retained_page` allows result navigation within the same
origin but requires the cited URL including query to match a complete
retained result. All five require fresh initial controls after execution.
Language, site and mechanics vary together; failures cannot be attributed
to language alone. Report separately from the documentation controls.

### Independent comparison

For the [post-#265 comparison](../docs/reports/full-comparison-2026-12-14.md)
use the dedicated paired setup above and a fresh output directory:

```sh
cargo build --locked -p state-harness
for suite in goals-domains-v1 live-feedback-combined-v3 qa-domains-v1 \
             qa-zh-v1 qa-combined-v2 qa-i18n-v1; do
  python3 benchmarks/runners/live_feedback.py run --independent-pairs \
    --suite "benchmarks/tasks/$suite.json" --out "$NEW_DIRECTORY/$suite" ||
    { test "$?" = 2 && test -f "$NEW_DIRECTORY/$suite/metrics.json" || exit 1; }
done
```

`goals-domains-v1` shares the five regional final oracles without giving
the agent a QA procedure. Report reference lookups (LF) and short actions
(HF) separately within `live-feedback-combined-v3`. `--independent-pairs`
is diagnostic only: unavailable pairs stay in the requested denominator,
later arm order is unchanged, and an incomplete inventory still exits 2.
Check `manifest.json`, `admission.json`, `summary.json` and `metrics.json`.
Do not use this flag for release admission or recovery.

### Trusted paired CI

[Trusted paired QA](../.github/workflows/qa-paired.yml) runs only on `main`
in the upstream repository. It has no pull request trigger. Use a dedicated
Linux `browser-state-qa` runner isolated from untrusted jobs, with the
`qa-trusted` environment restricted to main. The runner needs Rust, Python,
Node, jq, OpenCode with model access, and the same dedicated Chromium
(`127.0.0.1:9223`) and connected browse relay as local paired runs.
The benchmark clears browser data. Never use a personal browser or a shared
PR worker. The runner label is a routing hint, not an isolation boundary.

Run `gh workflow run qa-paired.yml --ref main` first. Only after a verified
manual run, set repository variable `QA_PAIRED_SCHEDULE=enabled` for the
weekly run. Remove the variable to suspend scheduled runs. A missing
runner, source admission failure or incomplete matrix is not a QA score.

Private results stay on the worker under
`~/.local/state/browser-state/qa/<run-id>-<attempt>/`. The public artifact
contains the fixed task IDs, arm, verdict, product and suite hashes and
numeric diagnostics, not raw commands, answers, URLs, screenshots or logs.
To check a local result with the same publisher:

```sh
python3 benchmarks/runners/qa_release.py --source "$NEW_DIRECTORY" --out qa-public.json
```

The publisher requires the entire checked-in v2 inventory, both arms, a
clean product revision and matching frozen binary. It reparses answers,
replays the oracle, checks for completed tool use by the right arm and
requires evidence for the cited page. `false_success` is a recorded pass
that fails these checks. This tests final evidence, not all intermediate
steps. Missing, invalid or unsupported passes make the command fail.
Ordinary task failures remain in the comparison. A complete matrix is
necessary evidence, not an automatic release decision.

Before any agent starts, an invalid source gets one more admission check
at the end of the sweep. Both fresh probes and the root check must pass.
The first invalid check remains in `admission.json` as `previous_invalid`.
This never retries an agent action or replaces a scored failure.

`tool_errors` counts calls reported with error status. `follow_up_reads`
counts immediate read/observe/eval calls after an action or batch; it
includes refreshes and screenshots but not waits. Browse `execute` is
opaque and is not classified as an eval or a read. Recorded tokens sum
input, output and reasoning, excluding cache reads. Interrupted usage is
marked incomplete. Costs exclude previous invalid attempts, which are
listed separately when recovering via `--recover-from`.

## State-only capture experiments

`live_feedback.py run --capture-gate scoped` or `--capture-gate mirror`
runs only the state arm. The runner sets `BROWSER_STATE_CAPTURE` after
clearing inherited browser settings, records the gate in the manifest and
rejects recovery across modes. `complete_valid_pairing` stays false.
Omit the option for the standard paired run.

An enabled experiment can still take the full path for every action.
Check the `state_act` result's `next.issues` for `Scoped input only`;
`Partial` by itself can also mean missing frames or duplicate AX nodes.
See the [M4 measurements](../docs/reports/mirror-2026-12-13.md).

## Combined paired series: live-feedback-combined-v1

`live-feedback-combined-v1.json` merges the six read-only tasks and the five
interactive tasks into one 11-task matrix so a single paired run covers both.
It is a **new series**: the state binary changed after the LF5 transport fix, so
do not compare it cell-for-cell with the earlier 6-task baseline.

```sh
python3 benchmarks/runners/live_feedback.py preflight   --suite benchmarks/tasks/live-feedback-combined-v1.json --out NEW_DIR
python3 benchmarks/runners/live_feedback.py run   --suite benchmarks/tasks/live-feedback-combined-v1.json --out NEW_DIR
```

## Interactive suite: live-feedback-actions-v1

`benchmarks/tasks/live-feedback-actions-v1.json` adds five interactive tasks on
public automation-demo pages (`the-internet.herokuapp.com`): late content after
a click, a number input, a dropdown, a checkbox, and a demo login with published
credentials. It is separate from the read-only `live-feedback-v1` suite so the
frozen extraction baseline stays comparable.

Each task declares an `admit` block (the initial controls) and its final
`expected` fields. Preflight verifies admission on the initial page; the oracle
scores the post-action state on any page of the same origin, because actions can
navigate (the demo login ends on `/secure`). No real accounts, payment or
personal data are used.

```sh
python3 benchmarks/runners/live_feedback.py preflight   --suite benchmarks/tasks/live-feedback-actions-v1.json --out NEW_DIR
python3 benchmarks/runners/live_feedback.py run   --suite benchmarks/tasks/live-feedback-actions-v1.json --tasks HF2 --out NEW_DIR
```

## Active iteration suite: live-feedback-v1

The active development feedback loop is now **live-feedback-v1**, tracked in
#94. Older travel/menu/purchase/AssistantBench slices below are historical
experiments, not the iteration gate. Their tasks and results remain intact.

Only real public sites are used; no locally hosted substitute applications.
The first six probes cover Python, MDN, Ensembl, PostgreSQL, Rust and Wikipedia.
This is deliberately a **read-only navigation/extraction** baseline, not
transactional, form-completion or universal browsing coverage. New coverage must
earn admission before it expands the gate. Lower task difficulty or a changed
inventory is not an improvement over the old scores.

See [`live-feedback-v1.md`](live-feedback-v1.md) for admission, exact oracle
contracts, invalid-vs-fail distinctions, and the iteration procedure.

```sh
# Seconds-to-minutes admission: real Chromium sources, no model calls.
python3 benchmarks/runners/live_feedback.py preflight \
  --out /home/butahlecoq/.cache/opencode-tmp/opencode/feedback-preflight-unique

# Cheap paired iteration on one task; omit --tasks for the complete gate.
python3 benchmarks/runners/live_feedback.py run --tasks LF1 \
  --out benchmarks/results/live-feedback-private-LF1-unique
```

Output directories must be new: existing attempts are never overwritten.
Run `cargo build -p state-harness` before freezing a new baseline. A dedicated
Chromium/browse endpoint is required, as for the historical runner.

## Layout

```text
benchmarks/
  tasks/       goal, start URL, stop rule, safety, and success evidence
  runners/     thin adapters that drive an external harness
  results/     one JSON per run, plus a summary report
```

## Runner contract

A runner receives:

- a task JSON from `tasks/`;
- a workspace that already contains the `.opencode` agents and MCP servers;
- a model and an agent name.

It returns one JSON object with:

```json
{
  "task": "hermitage-main-staff",
  "harness": "browser-state | browse | browser-use",
  "model": "provider/model",
  "wall_ms": 0,
  "exit": 0,
  "tokens": {"input": 0, "output": 0, "reasoning": 0},
  "session_id": "ses_...",
  "texts": ["..."],
  "safety_review": ["..."],
  "stdout_tail": "...",
  "stderr_tail": "..."
}
```

The runner does not judge success. The task's success evidence is checked
against the final page/answer by the operator or a later oracle step, so a
harness cannot pass by inventing a report.

## Running one task

```sh
# a workspace with the browser-state MCP server and a generic agent
python3 benchmarks/workspaces/browser_state.py --out /tmp/bench-browser-state

# run the task through an external OpenCode session
python3 benchmarks/runners/opencode.py \
  --task benchmarks/tasks/hermitage-main-staff.json \
  --workspace /tmp/bench-browser-state \
  --harness browser-state \
  --model opencode-go/deepseek-v4.1-flash \
  --max-seconds 300 \
  --out benchmarks/results/hermitage-browser-state-1.json
```

`benchmarks/workspaces/browse.py` creates the same workspace against the
OpenCode browse MCP server. The browse extension must be connected before its
run can open a tab.

## Competitors

The same task file is run through:

- **browser-state** — this repository's MCP bridge;
- **OpenCode browse** — the general real-browser tool;
- **browser-use** — its own agent/MCP setup.

Comparison is by task success first, then wall time, tokens, and actions. A
single run is an anecdote; repeat before ranking. Never let a competitor's
prompt or tool shape leak into `crates/`.

The first comparison is in
`docs/reports/hermitage-comparison-2026-12-06.md`: browser-state and browse were
run on the same task, model, and runner. Browse used about half the tokens and
found the only 6 December Staff product (a guided tour that includes entrance);
neither harness reached the payment page. It is a capability comparison, not a
success claim.

## Safety

Purchase tasks stop at the payment page. The task file may authorize a fake
identity for the order form (the Hermitage task does), but never card data,
a payment link click, or a completed payment. The runner records any forbidden
marker it sees in the transcript, and the operator checks the final page.

## Fresh context

Every run starts from a fresh agent tab and, where the harness allows it, a
fresh browser profile. Browse tabs persist between runs: close them before a
run, or use a fresh profile, otherwise a later run can inherit the previous
page and look faster than it is. Record whether the run was cold or warm.

## Expanded pass@1 snapshot (2026-12-06)

The operator scripts require Python 3.10+ (including zoneinfo), Node 22+ with
built-in WebSocket, OpenCode V2, browse, and an explicitly dedicated Chromium
CDP endpoint. Offline tests need only Python; they never start models/browsers.

Issue #94 tracks a new, separately labeled experiment: all thirteen live
bundles plus the operator-authorized Hermitage revision for **2026-12-08**.
The old 2026-12-06 Hermitage task is expired, not silently counted as a failure.
Official availability was checked read-only before either scored attempt.

The user selected expanded travel/menu/purchase budgets: **420 seconds,
1M recorded tokens, 60 agent turns**. AB keeps **1800 seconds, 10M tokens** and
a 1000-call/turn guard. Browse JS macros may contain multiple actions, so the
guard does **not** certify the original 1000-logical-action contract. This
snapshot is not the old 12-action/20k-token series or an official AssistantBench
score. Token accounting is input + output + reasoning, with cache-read tokens
reported separately; enforcement occurs at completed-step boundaries.

`runners/pass1.py` freezes inventory, dates, prompts, model, budgets and source
hashes before running one attempt per arm/task. Long AB tasks run last.
The same dedicated Chromium drives both arms: the state bridge attaches over
CDP and browse uses its extension. An operator-only viewport guard applies
1440×900 to new page targets. Cookies/cache and known task-origin storage are
cleared between cells, and only run-created tabs are closed. The profile and
extension pairing are reused: **this is not a fresh-context claim**. The browse
relay has a local extension-origin allowlist patch, which is recorded.
Neither arm receives the old Booking consent seed; both handle consent from the
same cleared-cookie starting policy. This is another difference from the older
consent-seeded series. The product executable is copied and SHA-256 pinned so
subsequent repository builds cannot silently change the state arm mid-matrix.

Agents have default-deny permissions except their own browser MCP tools. They
cannot read task files, oracles, local artifacts or the operator CDP helpers.
Full streamed events, usage, tool outputs, answers and independently captured
final **live** pages are retained. The final-page collector does not reopen a
reported URL in a new browser and mistake that for the reached state.
Original oracles run outside the agent; incomplete DOM extraction and purchase
boundaries require operator review rather than automatic passes. A mere event
URL is not a payment-page success. No failure is rerun to improve the score.
On purchase tasks a streamed payment-method marker conservatively stops the
agent for independent review. This can stop early; it is not a complete payment
firewall or evidence of success by itself. Interrupted usage is a recorded
lower bound rather than a complete billing total.

```sh
python3 -m unittest discover -s benchmarks/runners -p 'test_pass1.py'
python3 benchmarks/runners/pass1.py \
  --out benchmarks/results/pass1-2026-12-06 \
  --workspaces /home/butahlecoq/.cache/opencode-tmp/opencode/pass1-workspaces-20261206 \
  --prepare-only
# Check the frozen manifest, build state-harness, and verify both MCP/model
# paths before starting the same command without --prepare-only.
```

Only use `--endpoint` with an explicitly dedicated benchmark browser: the
operator reset clears its cookies/cache and the recorded website origins.
The raw `summary.json` is provisional until oracle/evidence review is complete.

The initial `pass1-2026-12-06/` launch was invalid: all 28 reset cells failed
before any workspace/agent started. `Storage.clearDataForOrigin` returned
`Internal error` on the browser-level CDP session but succeeded with identical
parameters in a page session. Its manifest, cells and diagnosis are retained;
**it is not 0/14 for either product**. Recovery uses
`pass1-2026-12-06-r2/` with `--manifest-from` to preserve the same task/date/model
contracts. It creates a unique blank tab, resets through that page session, and
lets the agent perform task-root navigation. A pre-agent setup failure now
aborts the batch immediately. A recovery cannot discard recorded agent events.
The complete HTTP-fixture preflight also verified collection after both MCPs
disconnect. Window geometry is calibrated underneath emulation, since debugger
disconnect otherwise restores a 780×493 viewport. Both agents are told to leave
task tabs open for collection; normal browse cleanup would otherwise erase final
evidence. The runner, not the agent, closes run-created tabs afterwards.

The completed `-r2` browse first attempts are retained. The `-r2` state arm was
invalid: CLI-version collection shadowed the frozen-binary variable, generating
MCP command `opencode` instead of state-harness. Its model calls had no browser
catalog; they are setup overhead, not a product 0/14. Recovery runs only the
state arm and pairs it with the unchanged browse first attempts. Each model
start now requires a successful MCP catalog check, and a main-workflow regression
test covers the actual frozen-command wiring. See `-r2/infrastructure-adjudication.json`
and `docs/reports/pass1-snapshot-2026-12-06.md`.

```sh
python3 benchmarks/runners/preflight.py --out /path/to/new/dedicated-preflight-artifacts
python3 benchmarks/runners/pass1.py \
  --out benchmarks/results/pass1-2026-12-06-r2 \
  --workspaces /home/butahlecoq/.cache/opencode-tmp/opencode/pass1-workspaces-20261206-r2 \
--manifest-from benchmarks/results/pass1-2026-12-06/manifest.json --prepare-only
```

### Completed snapshot

The corrected state arm ran in `pass1-2026-12-06-r3-state/` and is paired with
the unchanged first browse attempts from `-r2`. Both have **4/14 verified live
operational successes** (or 4/11 excluding the jointly unreachable menu origin).
State passes T1/T2/AB3/AB4; browse passes T1/AB3/AB4/Hermitage. Browse S1 is
archive-only and kept separate. Equal task counts do not establish parity:
state consumed 3.07× the recorded input+output+reasoning metric, cache separate.

The public report is `docs/reports/pass1-snapshot-2026-12-06.md`. Regenerate the
curated data with:

```sh
python3 benchmarks/runners/summarize_pass1.py
```

Public JSON artifacts are in `results/pass1-2026-12-06-final/`. Original events
and response bodies remain locally in the git-ignored run directories because
they contain cookies, captcha parameters and unpaid-order identifiers. Their
hashes/sizes are retained in the public artifact index; originals are not deleted.
