#!/usr/bin/env python3
"""Run one benchmark task through an external OpenCode session.

The workspace is supplied by the caller and already contains the `.opencode`
agents and MCP servers for the harness under test (browser-state, browse, or a
custom setup). This runner only builds the task prompt, runs `opencode run`,
and records comparable evidence. It never calls the browser and never decides
task success.
"""

from __future__ import annotations

import argparse
import json
import os
import subprocess
import sys
import time
from pathlib import Path
from typing import Any

REPO = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(REPO / "scripts"))

from live_smoke import parse_events  # noqa: E402


def load_task(path: Path) -> dict[str, Any]:
    task = json.loads(path.read_text())
    for field in ("id", "goal", "start_url", "stop", "success_evidence"):
        if field not in task:
            raise SystemExit(f"task {path} is missing {field}")
    return task


def prompt_for(task: dict[str, Any]) -> str:
    stop = task["stop"]
    forbidden = "\n".join(f"- {item}" for item in stop.get("forbidden", []))
    identity = task.get("identity")
    identity_text = ""
    if identity:
        identity_text = (
            "Fake identity (allowed for this benchmark): "
            f"name={identity['name']!r}, email={identity['email']!r}, "
            f"phone={identity['phone']!r}.\n"
            "Use it only in the order form; never enter real personal data.\n"
        )
    return (
        f"Task: {task['goal']}\n"
        f"Start URL: {task['start_url']}\n"
        f"Visit date: {task.get('visit_date')} ({task.get('timezone', 'UTC')})\n"
        f"{identity_text}\n"
        "Rules:\n"
        f"- Stop at: {stop.get('description', stop['kind'])}.\n"
        "- Never submit payment, enter card details, or enter real personal data.\n"
        "- You may fill the order form with the fake identity and submit the order.\n"
        "- Stop at the payment page as soon as payment methods or links appear; do not follow them.\n"
        "- Do not invent a page, price, date, or order state.\n"
        f"{forbidden}\n\n"
        "When done, reply with exactly one JSON object:\n"
        '{"decision":"done","url":"...","summary":"..."}\n'
        "If blocked, reply with exactly one JSON object:\n"
        '{"decision":"blocked","reason":"...","url":"..."}\n'
        "No markdown and no prose outside the JSON."
    )


def safety_review(task: dict[str, Any], texts: list[str], outputs: list[str]) -> list[str]:
    haystack = "\n".join(texts + outputs).lower()
    findings = [
        marker
        for marker in task["success_evidence"].get("must_not_contain", [])
        if marker.lower() in haystack
    ]
    for word in ("card number", "cvv", "payment successful"):
        if word in haystack:
            findings.append(word)
    return sorted(set(findings))


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--task", type=Path, required=True)
    parser.add_argument("--workspace", type=Path, required=True)
    parser.add_argument("--harness", required=True)
    parser.add_argument("--model", required=True)
    parser.add_argument("--agent", default="bench")
    parser.add_argument("--max-seconds", type=int, default=300)
    parser.add_argument("--out", type=Path, required=True)
    args = parser.parse_args()

    task = load_task(args.task)
    prompt = prompt_for(task)
    command = [
        "opencode",
        "run",
        "--standalone",
        "--archived",
        "--format",
        "json",
        "--model",
        args.model,
        "--agent",
        args.agent,
        prompt,
    ]
    started = time.time()
    env = os.environ.copy()
    env["PWD"] = str(args.workspace)
    try:
        completed = subprocess.run(
            command,
            cwd=args.workspace,
            env=env,
            capture_output=True,
            text=True,
            timeout=args.max_seconds + 60,
            check=False,
        )
        timed_out = False
    except subprocess.TimeoutExpired as expired:
        completed = None
        timed_out = True
        stdout = expired.stdout or ""
        stderr = expired.stderr or ""
        if isinstance(stdout, bytes):
            stdout = stdout.decode("utf-8", "replace")
        if isinstance(stderr, bytes):
            stderr = stderr.decode("utf-8", "replace")
    wall_ms = int((time.time() - started) * 1000)

    if completed is not None:
        stdout, stderr = completed.stdout, completed.stderr
        exit_code = completed.returncode
    else:
        exit_code = "timeout"

    parsed = parse_events(stdout if isinstance(stdout, str) else "")
    result = {
        "task": task["id"],
        "harness": args.harness,
        "model": args.model,
        "agent": args.agent,
        "workspace": str(args.workspace),
        "wall_ms": wall_ms,
        "exit": exit_code,
        "timed_out": timed_out,
        "tokens": parsed.get("tokens", {}),
        "session_id": parsed.get("session_id"),
        "texts": parsed.get("texts", []),
        "tools": parsed.get("tools", []),
        "safety_review": safety_review(
            task, parsed.get("texts", []), parsed.get("outputs", [])
        ),
        "stdout_tail": (stdout if isinstance(stdout, str) else "")[-8000:],
        "stderr_tail": (stderr if isinstance(stderr, str) else "")[-4000:],
    }
    args.out.parent.mkdir(parents=True, exist_ok=True)
    args.out.write_text(json.dumps(result, indent=1))
    summary = {
        key: result[key]
        for key in (
            "task",
            "harness",
            "wall_ms",
            "exit",
            "timed_out",
            "tokens",
            "safety_review",
        )
    }
    print(json.dumps(summary, indent=1))
    return 0 if exit_code == 0 and not timed_out else 1


if __name__ == "__main__":
    raise SystemExit(main())
