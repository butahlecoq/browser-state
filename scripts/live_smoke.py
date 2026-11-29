#!/usr/bin/env python3
"""Run a small live MCP smoke series and write JSON evidence.

This is an operator tool, not a model-visible harness. Each attempt gets a
fresh OpenCode workspace, a fresh MCP server, and a fresh headless browser. The
oracle checks reported hotel names against a separately captured page text, so
it does not depend on a pre-annotated property.
"""

from __future__ import annotations

import argparse
import html
import json
import os
import re
import shutil
import subprocess
import sys
import time
from pathlib import Path
from typing import Any

REPO = Path(__file__).resolve().parent.parent
HARNESS = REPO / "target" / "debug" / "state-harness"
CHROMIUM = Path("/usr/bin/chromium")
MODEL = "opencode-go/deepseek-v4.1-flash"
AGENT = "browser-state-mcp"
MAX_ATTEMPT_SECONDS = 300
USER_AGENT = (
    "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 "
    "(KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36"
)

AGENT_BODY = """You are a browser agent completing a shallow travel-search task.
Use only the browser_state_state_navigate, browser_state_state_snapshot, and browser_state_state_read tools.
Do not use any other tool, the execute tool, or write code.
Do not open a hotel detail page, log in, book, pay, or enter personal data.
Do not invent names. Only report names that appear in the tool output.
When you have the answer, reply with exactly one JSON object and no markdown.
"""


def normalize(text: str) -> str:
    text = html.unescape(text)
    text = re.sub(r"<[^>]+>", " ", text)
    text = re.sub(r"\s+", " ", text)
    return text.strip().lower()


def title_of(dom: str) -> str:
    match = re.search(r"<title[^>]*>(.*?)</title>", dom, re.I | re.S)
    return html.unescape(match.group(1)).strip() if match else ""


def capture_page(url: str) -> dict[str, Any]:
    command = [
        str(CHROMIUM),
        "--headless=new",
        "--no-sandbox",
        "--disable-gpu",
        "--disable-dev-shm-usage",
        f"--user-agent={USER_AGENT}",
        "--virtual-time-budget=10000",
        "--dump-dom",
        url,
    ]
    started = time.time()
    last_error = ""
    for _ in range(3):
        try:
            completed = subprocess.run(
                command,
                capture_output=True,
                text=True,
                timeout=120,
                check=False,
            )
        except subprocess.TimeoutExpired:
            last_error = "chromium timed out"
            continue
        dom = completed.stdout
        if completed.returncode == 0 and len(dom) > 500:
            return {
                "ok": True,
                "title": title_of(dom),
                "text": normalize(dom),
                "chars": len(dom),
                "elapsed_ms": int((time.time() - started) * 1000),
                "stderr_tail": completed.stderr[-400:],
            }
        last_error = completed.stderr[-400:]
        time.sleep(2)
    return {
        "ok": False,
        "title": "",
        "text": "",
        "chars": 0,
        "elapsed_ms": int((time.time() - started) * 1000),
        "stderr_tail": last_error,
    }


def write_workspace(workspace: Path) -> None:
    agent_dir = workspace / ".opencode" / "agents"
    agent_dir.mkdir(parents=True, exist_ok=True)
    config = {
        "$schema": "https://opencode.ai/config.json",
        "mcp": {
            "servers": {
                "browser_state": {
                    "type": "local",
                    "command": [str(HARNESS)],
                    "cwd": str(REPO),
                    "codemode": False,
                    "timeout": {
                        "startup": 60000,
                        "catalog": 60000,
                        "execution": 180000,
                    },
                }
            }
        },
    }
    (workspace / "opencode.json").write_text(json.dumps(config, indent=2))
    (agent_dir / f"{AGENT}.md").write_text(
        "---\n"
        "description: browser-state MCP live smoke agent\n"
        "mode: primary\n"
        f"model: {MODEL}\n"
        "steps: 20\n"
        "permissions:\n"
        + "".join(
            f"  - action: \"{tool}\"\n    resource: \"*\"\n    effect: deny\n"
            for tool in (
                "execute",
                "shell",
                "bash",
                "edit",
                "write",
                "read",
                "glob",
                "grep",
                "list",
                "webfetch",
                "websearch",
                "task",
                "todowrite",
                "todoread",
                "skill",
                "question",
                "patch",
                "multiedit",
                "codesearch",
                "lsp",
                "opencode_list_mcp_resources",
                "opencode_read_mcp_resource",
                "opencode_models",
                "opencode_agents",
                "opencode_sessions",
                "opencode_worktree_list",
                "opencode_worktree_create",
                "opencode_worktree_remove",
                "automation_list",
                "automation_create",
                "automation_delete",
                "automation_pause",
                "automation_resume",
                "subagent",
                "opencode_session_move",
                "opencode_session_rename",
                "opencode_session_list",
                "opencode_session_read",
                "opencode_session_delete",
                "opencode_list_mcp_events",
            )
        )
        + "---\n\n"
        + AGENT_BODY
    )


def parse_events(stdout: str) -> dict[str, Any]:
    texts: list[str] = []
    tools: list[dict[str, Any]] = []
    outputs: list[str] = []
    tokens = {"input": 0, "output": 0, "reasoning": 0, "cache_read": 0}
    steps = 0
    session_id = None
    for line in stdout.splitlines():
        line = line.strip()
        if not line:
            continue
        try:
            event = json.loads(line)
        except json.JSONDecodeError:
            continue
        if event.get("sessionID"):
            session_id = event["sessionID"]
        part = event.get("part", {})
        kind = event.get("type")
        if kind == "text":
            texts.append(part.get("text", ""))
        elif kind in ("tool", "tool_use") and part.get("type") == "tool":
            entry = {
                "id": part.get("id"),
                "tool": part.get("tool"),
                "input": part.get("state", {}).get("input"),
                "status": part.get("state", {}).get("status"),
            }
            if not any(existing.get("id") == entry["id"] for existing in tools):
                tools.append(entry)
            output = part.get("state", {}).get("output")
            if isinstance(output, str):
                outputs.append(output[:200_000])
        elif kind == "step_finish":
            steps += 1
            usage = part.get("tokens", {})
            tokens["input"] += usage.get("input", 0)
            tokens["output"] += usage.get("output", 0)
            tokens["reasoning"] += usage.get("reasoning", 0)
            tokens["cache_read"] += usage.get("cache", {}).get("read", 0)
    answer = None
    for text in reversed(texts):
        stripped = text.strip()
        if stripped.startswith("{") and stripped.endswith("}"):
            try:
                answer = json.loads(stripped)
                break
            except json.JSONDecodeError:
                continue
    return {
        "texts": texts,
        "answer": answer,
        "tools": tools,
        "outputs": outputs,
        "tokens": tokens,
        "steps": steps,
        "session_id": session_id,
    }


def run_attempt(task: dict[str, Any], repetition: int) -> dict[str, Any]:
    before = capture_page(task["url"])
    workspace = Path("/tmp") / f"bs-live-{task['id']}-{repetition}"
    shutil.rmtree(workspace, ignore_errors=True)
    workspace.mkdir(parents=True)
    write_workspace(workspace)
    time.sleep(1)
    env = os.environ.copy()
    env["PWD"] = str(workspace)
    prompt = (
        f"Task: {task['goal']}\n"
        f"URL: {task['url']}\n"
        'Reply with exactly one JSON object of the form {"hotels":["...","...","..."]}.'
    )
    for _ in range(30):
        status = subprocess.run(
            ["opencode", "mcp", "list"],
            cwd=workspace,
            env=env,
            capture_output=True,
            text=True,
            timeout=30,
            check=False,
        )
        if "browser_state" in status.stdout and "connected" in status.stdout:
            break
        time.sleep(1)
    started = time.time()
    completed = None
    parsed: dict[str, Any] = {}
    token_total = {"input": 0, "output": 0, "reasoning": 0, "cache_read": 0}
    tools_total: list[dict[str, Any]] = []
    outputs_total: list[str] = []
    steps_total = 0
    retries = 0
    for attempt in range(3):
        if attempt > 0:
            retries += 1
            time.sleep(1 + attempt)
        completed = subprocess.run(
            [
                "opencode",
                "run",
                "--standalone",
                "--format",
                "json",
                "--model",
                MODEL,
                "--agent",
                AGENT,
                prompt,
            ],
            cwd=workspace,
            env=env,
            capture_output=True,
            text=True,
            timeout=MAX_ATTEMPT_SECONDS,
            check=False,
        )
        parsed = parse_events(completed.stdout)
        for key in token_total:
            token_total[key] += parsed["tokens"].get(key, 0)
        tools_total.extend(parsed["tools"])
        outputs_total.extend(parsed["outputs"])
        steps_total += parsed["steps"]
        used_mcp = any(
            str(tool.get("tool", "")).startswith("browser_state_")
            for tool in parsed["tools"]
        )
        if used_mcp:
            break
        # No browser-state tool ran. The MCP server may have failed to start or
        # the model may have answered without evidence. Retry with the same
        # fresh workspace; the cost of the failed run stays in the total.
    elapsed_ms = int((time.time() - started) * 1000)
    assert completed is not None
    parsed["tokens"] = token_total
    parsed["tools"] = tools_total
    parsed["outputs"] = outputs_total
    parsed["steps"] = steps_total
    after = capture_page(task["url"])
    answer = parsed["answer"] or {}
    hotels = answer.get("hotels") if isinstance(answer.get("hotels"), list) else []
    hotels = [str(name) for name in hotels if str(name).strip()]
    delivered = normalize("\n".join(parsed["outputs"]))
    grounded = [name for name in hotels if normalize(name) in delivered]
    matched = [name for name in hotels if normalize(name) in before["text"]]
    destination_ok = task["destination"].lower() in before["title"].lower()
    answer_ok = (
        destination_ok and len(hotels) >= 3 and len(grounded) >= 3 and len(matched) >= 3
    )
    after_ok = task["destination"].lower() in after["title"].lower()
    total_tokens = parsed["tokens"]["input"] + parsed["tokens"]["output"] + parsed["tokens"]["reasoning"]
    return {
        "task_id": task["id"],
        "site": task["site"],
        "family": task["family"],
        "repetition": repetition,
        "url": task["url"],
        "success": answer_ok,
        "failure": None
        if answer_ok
        else (
            "reset_failed"
            if not destination_ok
            else "answer_missing"
            if len(hotels) < 3
            else "ungrounded_name"
            if len(grounded) < 3
            else "unsupported_name"
        ),
        "destination_ok": destination_ok,
        "reset_after": after_ok,
        "external_change": before["title"] != after["title"] or not after["ok"],
        "answer": answer,
        "hotels": hotels,
        "grounded": len(grounded),
        "matched": len(matched),
        "tokens": total_tokens,
        "token_detail": parsed["tokens"],
        "steps": parsed["steps"],
        "retries": retries,
        "tools": parsed["tools"],
        "elapsed_ms": elapsed_ms,
        "exit": completed.returncode,
        "stderr_tail": completed.stderr[-500:],
        "stdout_tail": completed.stdout[-800:],
        "reference_chars": before["chars"],
        "reference_title": before["title"],
        "after_title": after["title"],
    }


def summarize(attempts: list[dict[str, Any]]) -> dict[str, Any]:
    by_site: dict[str, Any] = {}
    for site in sorted({attempt["site"] for attempt in attempts}):
        rows = [attempt for attempt in attempts if attempt["site"] == site]
        tokens = sorted(row["tokens"] for row in rows)
        by_site[site] = {
            "attempts": len(rows),
            "success": sum(1 for row in rows if row["success"]),
            "median_tokens": tokens[len(tokens) // 2],
            "max_tokens": tokens[-1],
            "failures": sorted({row["failure"] for row in rows if row["failure"]}),
        }
    return {"attempts": len(attempts), "by_site": by_site}


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--tasks", type=Path, default=REPO / "docs/live/smoke-tasks.json")
    parser.add_argument("--repetitions", type=int, default=3)
    parser.add_argument("--out", type=Path, default=REPO / "docs/reports/live-smoke.json")
    args = parser.parse_args()
    if not HARNESS.exists():
        print(f"missing {HARNESS}; run cargo build -p state-harness", file=sys.stderr)
        return 2
    tasks = json.loads(args.tasks.read_text())
    attempts: list[dict[str, Any]] = []
    for repetition in range(args.repetitions):
        for task in tasks:
            print(f"attempt {task['id']} rep {repetition}", file=sys.stderr)
            try:
                attempt = run_attempt(task, repetition)
            except subprocess.TimeoutExpired:
                attempt = {
                    "task_id": task["id"],
                    "site": task["site"],
                    "family": task["family"],
                    "repetition": repetition,
                    "success": False,
                    "failure": "timeout",
                    "tokens": 0,
                    "steps": 0,
                    "tools": [],
                    "elapsed_ms": MAX_ATTEMPT_SECONDS * 1000,
                }
            attempts.append(attempt)
            print(json.dumps({k: attempt.get(k) for k in ("task_id", "repetition", "success", "failure", "tokens", "steps", "elapsed_ms")}), file=sys.stderr)
    report = {"model": MODEL, "tasks": args.tasks.name, "attempts": attempts, "summary": summarize(attempts)}
    args.out.parent.mkdir(parents=True, exist_ok=True)
    args.out.write_text(json.dumps(report, indent=2))
    print(json.dumps(report["summary"], indent=2))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
