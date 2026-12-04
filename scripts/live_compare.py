#!/usr/bin/env python3
"""Compare the native browse surface with the browser_state MCP bridge.

This is an operator smoke, not the paired series. It starts every task at the
site root, lets the agent drive the page, and checks the reported names against
the page the agent actually reached. It never feeds an oracle or a hidden
annotation to the agent.

Two backends:

- ``browse``: the ``browse`` MCP server and the paired real browser.
- ``state``: the ``state-harness`` MCP server, either in its own fresh Chromium
  or in a real browser context selected by ``--state-profile`` or
  ``--state-cdp-url``.

Both use the same model and goal. The operator default is now a two-minute
target with no token/action cap; TaskSpec still owns the formal limits. The state backend is a normal session with workspace tools
plus the compact browser_state surface; it must not fetch the web directly or
use the native browser. The browse backend sees only browse_*.

A persistent state profile or attached browser is recorded in every attempt.
Reusing one is a reset limitation: cookies and clearance carry over, so those
attempts are not fresh-context results. The temporary profile remains the
default.

Success here is a grounded-name smoke check, not `oracle.js`: a B3 row still
needs the structured page fields from the evaluation harness before it can be
reported as a B3 oracle pass. The state backend gets a fresh browser per
attempt; the browse backend reuses the paired browser and closes its tabs,
which is recorded as a reset limitation.
"""

from __future__ import annotations

import argparse
import json
import os
import shutil
import subprocess
import sys
import time
from pathlib import Path
from typing import Any

sys.path.insert(0, str(Path(__file__).resolve().parent))
import live_smoke as base  # noqa: E402

BROWSE = Path("/home/butahlecoq/.local/share/mise/installs/node/26.8.2/bin/browse")
MODEL = base.MODEL
MAX_SECONDS = 120
MAX_STEPS = 300
ACTION_LIMIT = 10_000
TOKEN_BUDGET = 10_000_000
ROOT = Path("/tmp")
CAVEAT = (
    "operator smoke; grounded-name check, not oracle.js; "
    "browse action count is click/type/fill/press/select/navigate or mutating execute; "
    "browse reuses a paired profile and clears tabs; "
    "a state profile or CDP endpoint is recorded per attempt and reuse is a "
    "reset limitation, not a fresh context"
)
STATE_PROFILE: Path | None = None
STATE_CDP_URL: str | None = None
STATE_TARGET_URL: str | None = None
STATE_HEADED = False
STATE_DISABLE_EXTENSIONS = False

TASKS: list[dict[str, Any]] = [
    {
        "id": "B1",
        "site": "booking.com",
        "family": "search",
        "root": "https://www.booking.com",
        "goal": (
            "Hotel in Ginza, Tokyo, next Monday, 14 nights, 2 adults. "
            "Report three hotel names with their total prices."
        ),
        "checkin": "2026-12-07",
        "checkout": "2026-12-21",
        "destination": "ginza",
    },
    {
        "id": "B3",
        "site": "booking.com",
        "family": "filter",
        "root": "https://www.booking.com",
        "goal": (
            "Hotel in Kyoto, next Monday, 3 nights, 2 adults, sorted by "
            "lowest total price. Report three hotel names with their total prices."
        ),
        "checkin": "2026-12-07",
        "checkout": "2026-12-10",
        "destination": "kyoto",
        "sort": "price_asc",
    },
    {
        "id": "T1",
        "site": "trip.com",
        "family": "search",
        "root": "https://us.trip.com",
        "goal": (
            "Hotel in Ginza, Tokyo, next Monday, 14 nights, 2 adults. "
            "Report three hotel names with their total prices."
        ),
        "checkin": "2026-12-07",
        "checkout": "2026-12-21",
        "destination": "ginza",
    },
]

BENCHMARK_IDS = ("AB1", "AB2", "AB3", "AB4")


def load_benchmark_tasks() -> list[dict[str, Any]]:
    """Loads the AssistantBench bundles without duplicating their goals here."""
    tasks: list[dict[str, Any]] = []
    for task_id in BENCHMARK_IDS:
        directory = base.REPO / "docs" / "live" / "tasks" / task_id
        spec = json.loads((directory / "task.json").read_text())
        live = json.loads((directory / "live.json").read_text())
        tasks.append(
            {
                "id": task_id,
                "site": live["site"],
                "family": live["family"],
                "root": spec["setup"]["initial_state_ref"],
                "goal": spec["goal"],
                "kind": "benchmark",
                "oracle": str(directory / spec["success_oracle"]["checks_ref"]),
            }
        )
    return tasks


TASKS.extend(load_benchmark_tasks())


SYSTEM = """You are a browser agent completing a shallow travel-search task.
Start from the site's main page. Set the destination, dates, guests, filters, and
sorting through the page's own controls. Never navigate to a URL that already
contains the search; an address that encodes the search voids the attempt.
Do not open a hotel detail page, log in, book, pay, or enter personal data.
Report only facts visible in the page you reached. Never invent a property,
price, date, or filter state. Reply with exactly one JSON object and no markdown.
Work efficiently:
- You must use a browser_state_* tool to observe a page before answering.
  Never answer from internal knowledge or memory alone.
- Start with a small observation (cap 20-40) and use state_expand with a region
  or visible query instead of dumping the whole page. For repeated result rows,
  use state_entities region=<id> to read them together.
- Fill the main destination field, then choose the matching suggestion.
- After each action, use the returned state or a small read to check the form;
  do not repeat the same action if the field did not change.
- Open a date control once, choose the named check-in day, then the named
  check-out day. Do not click the date control again while the calendar is open.
- Click Search only after both dates are set. On the results page, query for
  priced properties, read at least three, and answer.
If the current page is a search-results, district, or landmark page and shows
three properties with prices, answer immediately; do not navigate back to the
home page or repeat the search.
When you have three properties with prices, reply with the JSON and stop; do not
call more tools or navigate again after the answer.
"""

PROMPT = """Task: {goal}
Start at: {root}
The check-in date is {checkin} and the check-out date is {checkout}; use the
page's own date control. Two adults.{sort_line}
Reply with exactly one JSON object:
{{"properties":[{{"name":"...","total_price":"..."}}]}}
"""


SYSTEM_BENCHMARK = """You are a browser agent completing a research task.
Start from the given site root. Use the page's own navigation, search, sort, and
filter controls. You may follow links to the pages needed for the answer.
Never invent a value. Report only facts visible in the pages you reach.
Never use a search-encoded URL, the address bar, or a direct HTTP fetch to skip
the task's navigation. Reply with exactly one JSON object and no markdown.
Work efficiently:
- You must use a browser_state_* tool to observe a page before answering.
  Never answer from internal knowledge or memory alone.
- Start with a small observation (cap 20-40) and use state_expand with a region
  or visible query instead of dumping the whole page.
- For tables or text-only lists, use state_entities with a region or query to
  read the rows in one call; do not read them one by one. Add
  include_fields=true when header-keyed values such as `Condition=...` or
  `Precip.=...` make the row easier to read.
- For a count or filter over text rows, use state_entities query=<term> to fetch
  candidate rows, then count only the rows that satisfy the condition;
  state_expand only returns actions.
- When a site offers several matching places, choose the plain city or region
  match over an airport, neighborhood, or secondary station unless the task
  names that qualifier. Verify the station name before reading its history.
- For a task that spans several pages, call state_plan set with one item per
  required page. The checklist is repeated in every observation. Update each
  item to done and do not answer while remaining > 0. Prefer the primary data
  table over search snippets or summaries.
- Keep the task question in mind and stop when the answer is grounded.
- If the answer is a list, include every matching item you found.
- Do not call more tools after the answer.
"""

PROMPT_BENCHMARK = """Task: {goal}
Start at: {root}
Reply with exactly one JSON object:
{{"answer":"..."}}
For a list answer use {{"answer":["...","..."]}}.
"""


def write_workspace(workspace: Path, backend: str, task: dict[str, Any], agent_id: str) -> None:
    agent_dir = workspace / ".opencode" / "agents"
    agent_dir.mkdir(parents=True, exist_ok=True)
    server_name = "browse" if backend == "browse" else "browser_state"
    if backend == "browse":
        server = {
            "type": "local",
            "command": [str(BROWSE), "mcp"],
            "codemode": False,
            "timeout": {"startup": 60000, "catalog": 60000, "execution": 180000},
        }
        permissions = [
            {"action": "*", "resource": "*", "effect": "deny"},
            {"action": "browse_*", "resource": "*", "effect": "allow"},
        ]
        tool_line = (
            "Use only the browse_* tools. The browse MCP server exposes "
            "browse_execute (JavaScript), browse_tabs, and browse_status; "
            "there are no per-action browse_click or browse_snapshot tools. "
            "In browse_execute, open with page.goto(url), then use "
            "await snapshot({interactive:true,maxItems:200}) and "
            "page.getByRole(...) or ref('e12') to act. The default snapshot is "
            "a truncated page outline and may omit the search form."
        )
    else:
        server = {
            "type": "local",
            "command": [str(base.HARNESS), "--fact-set", "decision"],
            "cwd": str(base.REPO),
            "codemode": False,
            "timeout": {"startup": 60000, "catalog": 60000, "execution": 180000},
        }
        # A normal session: workspace tools stay available, but a direct HTTP
        # shortcut, a native browser, or a subagent that could fetch may not
        # replace the browser-state arm. OpenCode uses the last matching rule,
        # so the denies must come after the broad allow.
        permissions = [
            {"action": "*", "resource": "*", "effect": "allow"},
            {"action": "webfetch", "resource": "*", "effect": "deny"},
            {"action": "websearch", "resource": "*", "effect": "deny"},
            {"action": "browse_*", "resource": "*", "effect": "deny"},
            {"action": "subagent", "resource": "*", "effect": "deny"},
            {"action": "skill", "resource": "*", "effect": "deny"},
            {"action": "question", "resource": "*", "effect": "deny"},
            {"action": "shell", "resource": "*", "effect": "deny"},
            {"action": "bash", "resource": "*", "effect": "deny"},
            {"action": "execute", "resource": "*", "effect": "deny"},
            {"action": "automation_*", "resource": "*", "effect": "deny"},
            {"action": "opencode_*", "resource": "*", "effect": "deny"},
            # A clean state arm: no local files, caches, or oracle reads.
            {"action": "read", "resource": "*", "effect": "deny"},
            {"action": "glob", "resource": "*", "effect": "deny"},
            {"action": "grep", "resource": "*", "effect": "deny"},
            {"action": "write", "resource": "*", "effect": "deny"},
            {"action": "edit", "resource": "*", "effect": "deny"},
            {"action": "patch", "resource": "*", "effect": "deny"},
            {"action": "read", "resource": f"{workspace}/**", "effect": "allow"},
            {"action": "write", "resource": f"{workspace}/**", "effect": "allow"},
            {"action": "edit", "resource": f"{workspace}/**", "effect": "allow"},
        ]
        tool_line = (
            "Use the browser_state_* tools to drive the page. Start with "
            "state_navigate with compact=true, then state_observe; use "
            "state_expand for a region or a visible name, state_entities for a "
            "region, text query, or explicit entity ids (including text-only "
            "table rows), state_read for one entity, and state_act with "
            "compact=true to act. Use only the browser_state_* tools. Do not "
            "read local files, fetch the web directly, run shell commands, "
            "create automations, or use a native browsing tool."
        )
    config = {
        "$schema": "https://opencode.ai/config.json",
        "mcp": {"servers": {server_name: server}},
        "agents": {
            agent_id: {
                "description": "live comparison agent",
                "mode": "primary",
                "model": MODEL,
                "steps": MAX_STEPS,
                "permissions": permissions,
            }
        },
    }
    (workspace / ".opencode" / "opencode.json").write_text(json.dumps(config, indent=2))
    system = SYSTEM_BENCHMARK if task.get("kind") == "benchmark" else SYSTEM
    body = system + tool_line + "\n"
    permission_lines = "".join(
        "  - action: \"{action}\"\n"
        "    resource: \"{resource}\"\n"
        "    effect: {effect}\n".format(**rule)
        for rule in permissions
    )
    (agent_dir / f"{agent_id}.md").write_text(
        "---\n"
        "description: live comparison agent\n"
        "mode: primary\n"
        f"model: {MODEL}\n"
        f"steps: {MAX_STEPS}\n"
        "permissions:\n"
        f"{permission_lines}"
        "---\n\n"
        + body
    )


def urls_in(text: str) -> list[str]:
    found = base.re.findall(r"https?://[^\s\"'<>\\]+", text)
    clean = []
    for url in found:
        url = url.rstrip(").,;")
        if url not in clean:
            clean.append(url)
    return clean


def final_url(outputs: list[str], root: str) -> str | None:
    candidates: list[str] = []
    for output in outputs:
        for url in urls_in(output):
            if url.startswith(root.rstrip("/")):
                candidates.append(url)
    return candidates[-1] if candidates else None


def last_url(outputs: list[str]) -> str | None:
    for output in reversed(outputs):
        found = urls_in(output)
        if found:
            return found[-1]
    return None


def evaluate_oracle(path: Path, answer: Any, page: dict[str, Any]) -> tuple[bool, str]:
    """Evaluates an operator-only JS oracle over the reported answer and page."""
    script = """
const fs = require('fs');
const fn = eval(fs.readFileSync(process.argv[1], 'utf8'));
const input = JSON.parse(fs.readFileSync(0, 'utf8'));
let ok = false;
try { ok = Boolean(fn(input)); } catch (error) {
  console.error(String(error && error.stack || error));
  process.exit(2);
}
process.stdout.write(JSON.stringify({ ok }));
"""
    completed = subprocess.run(
        ["node", "-e", script, str(path)],
        input=json.dumps({"answer": answer, "page": page}),
        capture_output=True,
        text=True,
        timeout=30,
        check=False,
    )
    if completed.returncode != 0:
        return False, completed.stderr.strip()[-500:] or "oracle exited nonzero"
    try:
        return bool(json.loads(completed.stdout)["ok"]), ""
    except (json.JSONDecodeError, KeyError):
        return False, completed.stdout[-500:]


def run_attempt(task: dict[str, Any], backend: str, repetition: int) -> dict[str, Any]:
    workspace = ROOT / f"bs-compare-{backend}-{task['id']}-{repetition}"
    shutil.rmtree(workspace, ignore_errors=True)
    workspace.mkdir(parents=True)
    agent_id = "compare"
    write_workspace(workspace, backend, task, agent_id)
    if backend == "browse":
        listed = subprocess.run(
            [str(BROWSE), "tabs"],
            capture_output=True,
            text=True,
            timeout=60,
            check=False,
        )
        try:
            tabs = json.loads(listed.stdout).get("tabs", [])
        except json.JSONDecodeError:
            tabs = []
        for tab in tabs:
            tab_id = tab.get("tab")
            if tab_id is not None:
                subprocess.run(
                    [str(BROWSE), "tabs", "close", "--tab", str(tab_id)],
                    capture_output=True,
                    text=True,
                    timeout=30,
                    check=False,
                )
    env = base.os.environ.copy()
    env["PWD"] = str(workspace)
    if backend == "browse":
        browser = {"kind": "paired-browse-profile", "reset": "tab-level only"}
    else:
        # Keep browser presentation constant across the arms. The paired
        # browse Chromium is launched by the operator with this same UA.
        env["BROWSER_STATE_USER_AGENT"] = base.USER_AGENT
        # Never inherit an operator's persistent profile into a fresh run.
        env.pop("BROWSER_STATE_PROFILE", None)
        if STATE_CDP_URL:
            env["BROWSER_STATE_CDP_URL"] = STATE_CDP_URL
            browser = {
                "kind": "external-cdp",
                "endpoint": STATE_CDP_URL,
                "reset": "tab-level only",
            }
        elif STATE_PROFILE:
            env["BROWSER_STATE_PROFILE"] = str(STATE_PROFILE)
            browser = {
                "kind": "persistent-profile",
                "profile": str(STATE_PROFILE),
                "reset": "profile reused; not a fresh context",
            }
        else:
            browser = {"kind": "fresh-temporary", "reset": "fresh profile"}
        if STATE_TARGET_URL:
            env["BROWSER_STATE_TARGET_URL"] = STATE_TARGET_URL
            browser["target_url"] = STATE_TARGET_URL
        if STATE_HEADED:
            env["BROWSER_STATE_HEADED"] = "1"
            browser["headed"] = True
        if STATE_DISABLE_EXTENSIONS:
            env["BROWSER_STATE_DISABLE_EXTENSIONS"] = "1"
            browser["extensions"] = "disabled"
    if task.get("kind") == "benchmark":
        prompt = PROMPT_BENCHMARK.format(goal=task["goal"], root=task["root"])
    else:
        sort_line = (
            "\nSort the results by lowest total price."
            if task.get("sort") == "price_asc"
            else ""
        )
        prompt = PROMPT.format(sort_line=sort_line, **task)
    started = time.time()
    server_name = "browse" if backend == "browse" else "browser_state"
    for _ in range(60):
        listed = subprocess.run(
            ["opencode", "mcp", "list"],
            cwd=workspace,
            env=env,
            capture_output=True,
            text=True,
            timeout=30,
            check=False,
        )
        if server_name in listed.stdout and "connected" in listed.stdout:
            break
        time.sleep(1)
    timed_out = False
    try:
        completed = subprocess.run(
            [
                "opencode",
                "run",
                "--archived",
                "--format",
                "json",
                "--model",
                MODEL,
                "--agent",
                agent_id,
                prompt,
            ],
            cwd=workspace,
            env=env,
            capture_output=True,
            text=True,
            timeout=MAX_SECONDS,
            check=False,
        )
    except subprocess.TimeoutExpired as exc:
        timed_out = True
        stdout = exc.stdout or ""
        stderr = exc.stderr or ""
        if isinstance(stdout, bytes):
            stdout = stdout.decode("utf-8", "replace")
        if isinstance(stderr, bytes):
            stderr = stderr.decode("utf-8", "replace")
        completed = subprocess.CompletedProcess(
            args=[], returncode=-1, stdout=stdout, stderr=stderr
        )
    parsed = base.parse_events(completed.stdout)
    elapsed_ms = int((time.time() - started) * 1000)
    answer = parsed["answer"] or {}
    properties = answer.get("properties") if isinstance(answer.get("properties"), list) else []
    names = [
        str(item.get("name", "")).strip()
        for item in properties
        if isinstance(item, dict) and str(item.get("name", "")).strip()
    ]
    delivered = base.normalize("\n".join(parsed["outputs"]))
    reached = final_url(parsed["outputs"], task["root"])
    if task.get("kind") == "benchmark" and not reached:
        reached = last_url(parsed["outputs"])
    page = base.capture_page(reached) if reached else {"ok": False, "text": "", "title": ""}
    grounded = [name for name in names if base.normalize(name) in delivered]
    matched = [name for name in names if base.normalize(name) in page["text"]]
    network_tokens = (
        "curl ",
        "wget ",
        "http://",
        "https://",
        "fetch(",
        "chromium ",
        "chrome ",
        "playwright",
    )
    local_bypass_tokens = (
        "/home/butahlecoq/Projects/browser-state",
        "docs/live",
        "oracle",
        "assistant_bench",
        "/tmp/sea",
        "/tmp/wu",
        "/tmp/ksea",
        "/tmp/ab1",
    )
    direct_surface = sorted(
        {
            str(tool.get("tool"))
            for tool in parsed["tools"]
            if tool.get("tool") in ("webfetch", "websearch", "subagent")
            or (
                backend != "browse"
                and str(tool.get("tool", "")).startswith("browse_")
            )
            or str(tool.get("tool", "")).startswith(("automation_", "opencode_"))
            or (
                tool.get("tool") in ("bash", "shell", "execute")
                and any(
                    token in json.dumps(tool.get("input") or {})
                    for token in network_tokens
                )
            )
            or (
                tool.get("tool") in ("read", "glob", "grep", "write", "edit")
                and any(
                    token in json.dumps(tool.get("input") or {})
                    for token in local_bypass_tokens
                )
            )
        }
    )
    shortcut = bool(direct_surface)
    if task.get("kind") != "benchmark":
        shortcut = shortcut or any(
            "?" in url
            and any(key in url.lower() for key in ("checkin", "dest", "ss=", "city"))
            for tool in parsed["tools"]
            for url in urls_in(json.dumps(tool.get("input") or {}))
        )
    total_tokens = (
        parsed["tokens"]["input"]
        + parsed["tokens"]["output"]
        + parsed["tokens"]["reasoning"]
    )
    # The browse MCP surface is code execution, so one browse_execute can
    # contain several page actions. Count execute calls that mutate the page,
    # and record the raw execute count separately; this is an estimate, not a
    # per-action protocol.
    mutating = ("click", "fill", "type(", "press(", "selectOption", "check(", "uncheck(")
    browse_executes = [
        tool
        for tool in parsed["tools"]
        if tool.get("tool") in ("browse_execute", "browse_browse_execute")
    ]
    execute_actions = sum(
        1
        for tool in browse_executes
        if any(token in str(tool.get("input") or "") for token in mutating)
    )
    browse_actions = sum(
        1
        for tool in parsed["tools"]
        if tool.get("tool")
        in (
            "browse_click",
            "browse_type",
            "browse_fill",
            "browse_press",
            "browse_select",
            "browse_navigate",
        )
    )
    state_actions = sum(
        1
        for tool in parsed["tools"]
        if tool.get("tool")
        in ("browser_state_state_act", "browser_state_state_navigate")
    )
    actions = execute_actions + browse_actions + state_actions
    tool_names = {str(tool.get("tool", "")) for tool in parsed["tools"]}
    if backend == "browse":
        used_surface = any(name.startswith("browse_") for name in tool_names)
    else:
        used_surface = any(name.startswith("browser_state_") for name in tool_names)
    oracle_ok: bool | None = None
    oracle_error = ""
    if task.get("kind") == "benchmark":
        oracle_page = {
            "location": reached,
            "title": page.get("title", ""),
            "text": page.get("text", ""),
        }
        oracle_ok, oracle_error = evaluate_oracle(
            Path(task["oracle"]), answer.get("answer"), oracle_page
        )
        success = oracle_ok
    else:
        success = len(names) >= 3 and len(grounded) >= 3 and len(matched) >= 3
    if not used_surface:
        success = False
        shortcut = True
    if success:
        failure = None
    elif timed_out:
        failure = "timeout"
    elif not used_surface:
        failure = "no_browser_surface"
    elif task.get("kind") == "benchmark":
        failure = "answer_missing" if "answer" not in answer else "oracle_failed"
    elif len(names) < 3:
        failure = "answer_missing"
    elif len(grounded) < 3:
        failure = "ungrounded_name"
    else:
        failure = "page_missing_name"
    return {
        "task_id": task["id"],
        "site": task["site"],
        "family": task["family"],
        "backend": backend,
        "browser": browser,
        "repetition": repetition,
        "success": success,
        "failure": failure,
        "shortcut": shortcut,
        "used_surface": used_surface,
        "oracle_ok": oracle_ok,
        "oracle_error": oracle_error,
        "direct_surface": direct_surface,
        "reached_url": reached,
        "page_title": page.get("title", ""),
        "answer": answer,
        "names": names,
        "grounded": len(grounded),
        "matched": len(matched),
        "tokens": total_tokens,
        "token_detail": parsed["tokens"],
        "steps": parsed["steps"],
        "timed_out": timed_out,
        "actions": actions,
        "browse_executes": len(browse_executes),
        "over_action_limit": actions > ACTION_LIMIT,
        "over_token_budget": total_tokens > TOKEN_BUDGET,
        "tools": parsed["tools"],
        "elapsed_ms": elapsed_ms,
        "exit": completed.returncode,
        "stderr_tail": completed.stderr[-400:],
    }


def pass_at_k(attempts: list[dict[str, Any]], k: int) -> dict[str, Any]:
    """Empirical pass@k over exactly k attempts per task and backend."""
    tasks: dict[str, dict[str, Any]] = {}
    for attempt in attempts:
        key = f"{attempt['backend']}:{attempt['task_id']}"
        row = tasks.setdefault(
            key,
            {
                "backend": attempt["backend"],
                "task_id": attempt["task_id"],
                "attempts": 0,
                "successes": 0,
            },
        )
        row["attempts"] += 1
        row["successes"] += int(bool(attempt["success"]))
    for row in tasks.values():
        row["complete"] = row["attempts"] >= k
        row["pass_at_k"] = row["successes"] > 0
    passed = sum(1 for row in tasks.values() if row["pass_at_k"])
    complete = sum(1 for row in tasks.values() if row["complete"])
    return {
        "k": k,
        "passed": passed,
        "complete": complete,
        "total": len(tasks),
        "tasks": tasks,
    }


def summarize(attempts: list[dict[str, Any]], k: int = 3) -> dict[str, Any]:
    rows: dict[str, dict[str, Any]] = {}
    for backend in sorted({attempt["backend"] for attempt in attempts}):
        subset = [attempt for attempt in attempts if attempt["backend"] == backend]
        rows[backend] = {
            "attempts": len(subset),
            "success": sum(1 for attempt in subset if attempt["success"]),
            "shortcuts": sum(1 for attempt in subset if attempt["shortcut"]),
            "timeouts": sum(1 for attempt in subset if attempt.get("timed_out")),
            "over_action_limit": sum(
                1 for attempt in subset if attempt.get("over_action_limit")
            ),
            "over_token_budget": sum(
                1 for attempt in subset if attempt.get("over_token_budget")
            ),
            "total_tokens": sum(attempt["tokens"] for attempt in subset),
            "median_tokens": sorted(attempt["tokens"] for attempt in subset)[len(subset) // 2],
            "median_ms": sorted(attempt["elapsed_ms"] for attempt in subset)[len(subset) // 2],
            "failures": sorted({attempt["failure"] for attempt in subset if attempt["failure"]}),
            "pass_at_k": pass_at_k(subset, k),
        }
    return {"attempts": len(attempts), "by_backend": rows}


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--backend", choices=["browse", "state", "both"], default="both")
    parser.add_argument("--tasks", nargs="*", default=[task["id"] for task in TASKS])
    parser.add_argument("--repetitions", type=int, default=1)
    parser.add_argument(
        "--start-repetition",
        type=int,
        default=0,
        help="first repetition index; use with --merge-results to add to an existing run",
    )
    parser.add_argument(
        "--merge-results",
        type=Path,
        nargs="*",
        default=[],
        help="existing result files whose attempts are included in the summary",
    )
    parser.add_argument(
        "--pass-k",
        type=int,
        default=3,
        help="k for the empirical pass@k summary",
    )
    parser.add_argument("--out", type=Path, default=base.REPO / "docs/reports/compare-smoke.json")
    parser.add_argument("--steps", type=int, default=150)
    parser.add_argument("--action-limit", type=int, default=12)
    parser.add_argument("--max-seconds", type=int, default=300)
    parser.add_argument("--token-budget", type=int, default=20_000)
    parser.add_argument(
        "--state-profile",
        type=Path,
        help="persistent Chromium user-data directory for the state arm",
    )
    parser.add_argument(
        "--state-cdp-url",
        help="existing browser WebSocket endpoint for the state arm",
    )
    parser.add_argument(
        "--state-target-url",
        help="URL substring selecting the state arm's page target",
    )
    parser.add_argument(
        "--state-headed",
        action="store_true",
        help="launch the state browser headed instead of headless",
    )
    parser.add_argument(
        "--state-disable-extensions",
        action="store_true",
        help="do not load extensions from the state profile",
    )
    args = parser.parse_args()
    if args.state_profile and args.state_cdp_url:
        parser.error("--state-profile and --state-cdp-url are mutually exclusive")
    if args.backend == "browse" and any(
        (
            args.state_profile,
            args.state_cdp_url,
            args.state_target_url,
            args.state_headed,
            args.state_disable_extensions,
        )
    ):
        parser.error("state browser options require --backend state or both")
    global MAX_STEPS, ACTION_LIMIT, MAX_SECONDS, TOKEN_BUDGET
    global STATE_PROFILE, STATE_CDP_URL, STATE_TARGET_URL
    global STATE_HEADED, STATE_DISABLE_EXTENSIONS
    MAX_STEPS = args.steps
    ACTION_LIMIT = args.action_limit
    MAX_SECONDS = args.max_seconds
    TOKEN_BUDGET = args.token_budget
    STATE_PROFILE = args.state_profile.expanduser().resolve() if args.state_profile else None
    STATE_CDP_URL = args.state_cdp_url
    STATE_TARGET_URL = args.state_target_url
    STATE_HEADED = args.state_headed
    STATE_DISABLE_EXTENSIONS = args.state_disable_extensions
    if not base.HARNESS.exists():
        print(f"missing {base.HARNESS}; run cargo build -p state-harness", file=sys.stderr)
        return 2
    selected = [task for task in TASKS if task["id"] in args.tasks]
    backends = ["browse", "state"] if args.backend == "both" else [args.backend]
    attempts = []
    for path in args.merge_results:
        merged = json.loads(path.read_text()).get("attempts", [])
        attempts.extend(merged)
        print(f"merged {len(merged)} attempts from {path}", file=sys.stderr)
    for repetition in range(args.start_repetition, args.start_repetition + args.repetitions):
        for backend in backends:
            for task in selected:
                print(f"{backend} {task['id']} rep {repetition}", file=sys.stderr)
                try:
                    attempt = run_attempt(task, backend, repetition)
                except subprocess.TimeoutExpired:
                    attempt = {
                        "task_id": task["id"],
                        "site": task["site"],
                        "family": task["family"],
                        "backend": backend,
                        "browser": {"kind": "unknown", "reset": "unknown"},
                        "repetition": repetition,
                        "success": False,
                        "failure": "timeout",
                        "shortcut": False,
                        "tokens": 0,
                        "steps": 0,
                        "tools": [],
                        "elapsed_ms": MAX_SECONDS * 1000,
                    }
                attempts.append(attempt)
                args.out.parent.mkdir(parents=True, exist_ok=True)
                args.out.write_text(
                    json.dumps(
                        {
                            "model": MODEL,
                            "caveat": CAVEAT,
                            "attempts": attempts,
                            "summary": summarize(attempts, args.pass_k),
                        },
                        indent=2,
                    )
                )
                print(
                    json.dumps(
                        {
                            key: attempt.get(key)
                            for key in (
                                "backend",
                                "task_id",
                                "success",
                                "failure",
                                "shortcut",
                                "tokens",
                                "steps",
                                "elapsed_ms",
                            )
                        }
                    ),
                    file=sys.stderr,
                )
    report = {
        "model": MODEL,
        "caveat": CAVEAT,
        "attempts": attempts,
        "summary": summarize(attempts, args.pass_k),
    }
    args.out.parent.mkdir(parents=True, exist_ok=True)
    args.out.write_text(json.dumps(report, indent=2))
    print(json.dumps(report["summary"], indent=2))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
