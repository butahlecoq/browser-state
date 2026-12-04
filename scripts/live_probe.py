#!/usr/bin/env python3
"""Inspect one live page through the `state-harness` MCP server.

This is an operator tool. It speaks the bridge's JSON-line protocol directly,
without an LLM, so a projection change can be checked against a live page and
the reported shape recorded as evidence.

Usage:
    python3 scripts/live_probe.py URL [--wait SECONDS] [--read LABEL]

`--read` finds the first entity whose label matches and prints its facts and
actions, which is how card facts are checked (`state_snapshot` is summary-only).
"""

from __future__ import annotations

import argparse
import json
import subprocess
import sys
import time
from pathlib import Path
from typing import Any

REPO = Path(__file__).resolve().parent.parent
HARNESS = REPO / "target" / "debug" / "state-harness"


class Client:
    def __init__(self, fact_set: str | None = None) -> None:
        command = [str(HARNESS)]
        if fact_set is not None:
            command += ["--fact-set", fact_set]
        self.process = subprocess.Popen(
            command,
            cwd=REPO,
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            stderr=subprocess.DEVNULL,
            text=True,
            bufsize=1,
        )
        self.next_id = 0
        self.call(
            "initialize",
            {
                "protocolVersion": "2024-11-05",
                "capabilities": {},
                "clientInfo": {"name": "live-probe", "version": "0"},
            },
        )
        self.notify("notifications/initialized", {})

    def send(self, message: dict[str, Any]) -> None:
        assert self.process.stdin is not None
        self.process.stdin.write(json.dumps(message) + "\n")
        self.process.stdin.flush()

    def notify(self, method: str, params: dict[str, Any]) -> None:
        self.send({"jsonrpc": "2.0", "method": method, "params": params})

    def call(self, method: str, params: dict[str, Any]) -> dict[str, Any]:
        assert self.process.stdout is not None
        self.next_id += 1
        self.send({"jsonrpc": "2.0", "id": self.next_id, "method": method, "params": params})
        return json.loads(self.process.stdout.readline())

    def tool(self, name: str, arguments: dict[str, Any]) -> dict[str, Any]:
        response = self.call("tools/call", {"name": name, "arguments": arguments})
        result = response.get("result", {})
        if result.get("isError"):
            raise SystemExit(f"{name} failed: {result}")
        return json.loads(result["content"][0]["text"])

    def close(self) -> None:
        """Stop the bridge without orphaning its browser.

        EOF is the bridge's clean shutdown path: it returns from the stdio loop
        and drops the browser process. SIGTERM skips destructors, so a browser
        whose parent was terminated would be left running forever.
        """
        if self.process.stdin is not None and not self.process.stdin.closed:
            self.process.stdin.close()
        try:
            self.process.wait(timeout=15)
        except subprocess.TimeoutExpired:
            self.process.kill()
            self.process.wait()


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("url")
    parser.add_argument("--wait", type=float, default=6.0)
    parser.add_argument("--read", help="entity label to read after the snapshot")
    parser.add_argument("--out", type=Path, help="write the snapshot JSON here")
    parser.add_argument(
        "--fact-set",
        choices=["full", "decision"],
        default="full",
        help="projection fact set for the bridge",
    )
    args = parser.parse_args()

    if not HARNESS.exists():
        print(f"missing {HARNESS}; run cargo build -p state-harness", file=sys.stderr)
        return 2

    client = Client(args.fact_set)
    started = time.time()
    client.tool("state_navigate", {"url": args.url})
    navigated = time.time()
    time.sleep(args.wait)
    snapshot_started = time.time()
    snapshot = client.tool("state_snapshot", {})
    snapshot_done = time.time()

    print(
        json.dumps(
            {
                "url": snapshot.get("url"),
                "title": snapshot.get("title"),
                "navigate_ms": int((navigated - started) * 1000),
                "snapshot_ms": int((snapshot_done - snapshot_started) * 1000),
                "entities": len(snapshot.get("entities", [])),
                "actions": len(snapshot.get("actions", [])),
                "regions": len(snapshot.get("regions", [])),
                "snapshot_chars": len(json.dumps(snapshot)),
                "dirty_scopes": snapshot.get("dirty_scopes", []),
                "issues": snapshot.get("issues", []),
            },
            indent=2,
        )
    )
    if args.out:
        args.out.write_text(json.dumps(snapshot, indent=1))

    for action in snapshot.get("actions", []):
        name = str(action.get("name", "")).lower()
        if any(key in name for key in ("sort", "lowest", "recommended", "free canc")):
            print(f"sort/filter action {action['id']}: {action['kind']} {action['role']} {action['name']!r}")

    if args.read:
        for entity in snapshot.get("entities", []):
            if entity.get("label") == args.read:
                detail = client.tool("state_read", {"entity_id": entity["id"]})
                print(json.dumps({"entity": entity["id"], **detail}, indent=2))
                break
        else:
            print(f"no entity labelled {args.read!r}", file=sys.stderr)
            return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
