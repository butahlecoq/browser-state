# Benchmarks

This directory is the **evaluation layer**, not the product.

The product is the Rust state bridge in `crates/`: capture, canonical state,
projection, and validated actions exposed over MCP. It contains no agent, no
prompt, and no task text.

Benchmarks exist because the bridge must be tested in a real browser and
compared with other browser tools. Development happens through OpenCode, so the
runner drives external agent sessions rather than embedding an agent in the
bridge.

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
