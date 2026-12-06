#!/usr/bin/env python3
"""Create an OpenCode workspace wired to this repository's MCP bridge."""

from __future__ import annotations

import argparse
import json
from pathlib import Path

REPO = Path(__file__).resolve().parents[2]
DENY = (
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
BODY = (
    "You are a browser agent. Use only the browser_state MCP tools to complete "
    "the task. Observe the current page, choose one action at a time, and stop "
    "exactly where the task says. Never submit payment, enter card data, or "
    "enter personal data. Never invent a page, date, price, or order state. "
    "When you finish or are blocked, reply with one JSON object as instructed."
)


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--model", default="opencode-go/deepseek-v4.1-flash")
    parser.add_argument("--steps", type=int, default=30)
    args = parser.parse_args()

    agent_dir = args.out / ".opencode" / "agents"
    agent_dir.mkdir(parents=True, exist_ok=True)
    config = {
        "$schema": "https://opencode.ai/config.json",
        "mcp": {
            "servers": {
                "browser_state": {
                    "type": "local",
                    "command": [str(REPO / "target" / "debug" / "state-harness")],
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
    (args.out / "opencode.json").write_text(json.dumps(config, indent=2))
    permissions = "".join(
        f'  - action: "{tool}"\n    resource: "*"\n    effect: deny\n' for tool in DENY
    )
    (agent_dir / "bench.md").write_text(
        "---\n"
        "description: general browser-state benchmark agent\n"
        "mode: primary\n"
        f"model: {args.model}\n"
        f"steps: {args.steps}\n"
        "permissions:\n"
        f"{permissions}"
        "---\n\n"
        f"{BODY}\n"
    )
    print(args.out)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
