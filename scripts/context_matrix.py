#!/usr/bin/env python3
"""Run the context-policy matrix for one structured-probe task.

This is an operator experiment, not a benchmark. Each cell is one
`structured_probe.py` run with a different observation policy. It records
success, wall, actions, tokens, turns, and error so we can compare task speed,
not bytes.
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

REPO = Path(__file__).resolve().parent.parent
PROBE = REPO / "scripts" / "structured_probe.py"
ROOT = Path("/tmp/context-matrix")


def variants() -> list[dict[str, Any]]:
    return [
        {"name": "full", "observe": 120, "expand": 220, "verify": False, "plan": False},
        {"name": "full_verify", "observe": 120, "expand": 220, "verify": True, "plan": False},
        {"name": "full_plan_verify", "observe": 120, "expand": 220, "verify": True, "plan": True},
        {"name": "compact", "observe": 32, "expand": 40, "verify": False, "plan": False},
        {"name": "compact_verify", "observe": 32, "expand": 40, "verify": True, "plan": False},
        {"name": "compact_plan_verify", "observe": 32, "expand": 40, "verify": True, "plan": True},
        {"name": "ondemand", "observe": 32, "expand": 0, "verify": False, "plan": False},
        {"name": "ondemand_verify", "observe": 32, "expand": 0, "verify": True, "plan": False},
        {"name": "ondemand_plan_verify", "observe": 32, "expand": 0, "verify": True, "plan": True},
    ]


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--task", default="B1")
    parser.add_argument("--max-seconds", type=int, default=240)
    parser.add_argument("--repetitions", type=int, default=1)
    parser.add_argument(
        "--variants",
        nargs="*",
        default=[],
        help="only these variant names; default is the whole matrix",
    )
    parser.add_argument("--out", type=Path, default=ROOT / "summary.json")
    args = parser.parse_args()
    ROOT.mkdir(parents=True, exist_ok=True)
    env = os.environ.copy()
    for key in (
        "BROWSER_STATE_PROFILE",
        "BROWSER_STATE_DISABLE_EXTENSIONS",
        "BROWSER_STATE_USER_AGENT",
    ):
        env.pop(key, None)
    rows: list[dict[str, Any]] = []
    selected = [
        variant
        for variant in variants()
        if not args.variants or variant["name"] in args.variants
    ]
    for repetition in range(args.repetitions):
        for variant in selected:
            name = variant["name"]
            cell = ROOT / f"{args.task}-{name}-{repetition}.json"
            command = [
                sys.executable,
                str(PROBE),
                "--task",
                args.task,
                "--max-actions",
                "1000",
                "--max-seconds",
                str(args.max_seconds),
                "--token-budget",
                "10000000",
                "--observe-cap",
                str(variant["observe"]),
                "--expand-cap",
                str(variant["expand"]),
                "--out",
                str(cell),
            ]
            if variant["verify"]:
                command.append("--verify-answer")
            if variant["plan"]:
                command.append("--delegate-plan")
            print(f"== {args.task} {name} rep {repetition}", file=sys.stderr, flush=True)
            started = time.time()
            try:
                completed = subprocess.run(
                    command,
                    cwd=REPO,
                    env=env,
                    capture_output=True,
                    text=True,
                    timeout=args.max_seconds + 180,
                    check=False,
                )
                error = None if completed.returncode == 0 else f"exit {completed.returncode}"
            except subprocess.TimeoutExpired:
                error = "matrix_timeout"
            elapsed_ms = int((time.time() - started) * 1000)
            data: dict[str, Any] = {}
            if cell.exists():
                try:
                    data = json.loads(cell.read_text())
                except json.JSONDecodeError:
                    error = error or "unreadable_cell"
            row = {
                "task": args.task,
                "variant": name,
                "repetition": repetition,
                "observe_cap": variant["observe"],
                "expand_cap": variant["expand"],
                "verify": variant["verify"],
                "plan": variant["plan"],
                "success": bool(data.get("answer")),
                "reported_error": data.get("error", error),
                "wall_ms": data.get("elapsed_ms", elapsed_ms),
                "actions": data.get("actions"),
                "tokens": data.get("tokens"),
                "turns": len(data.get("turns", [])),
                "answer": data.get("answer"),
                "reached_url": data.get("reached_url"),
                "plan": data.get("coverage_plan"),
            }
            rows.append(row)
            args.out.write_text(json.dumps({"rows": rows}, indent=2))
            print(
                json.dumps(
                    {
                        key: row[key]
                        for key in (
                            "variant",
                            "success",
                            "reported_error",
                            "wall_ms",
                            "actions",
                            "tokens",
                            "turns",
                        )
                    }
                ),
                file=sys.stderr,
                flush=True,
            )
    args.out.write_text(json.dumps({"rows": rows}, indent=2))
    print(json.dumps({"rows": rows}, indent=2))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
