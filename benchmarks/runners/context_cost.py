#!/usr/bin/env python3
"""Reconcile frozen paired usage with host events. Emit numeric aggregates only."""
import argparse
from collections import Counter, defaultdict
import csv
import hashlib
import json
from pathlib import Path


FROZEN = Path(__file__).resolve().parents[2] / "docs/reports/full-comparison-2026-12-14.csv"
REUSABLE = ("select_arguments", "actions", "entities", "regions", "controls",
            "control_groups", "data", "surface")
VIEWS = {"act", "act_batch", "interact", "eval", "navigate", "observe", "snapshot", "scroll", "wait"}


def encoded(value):
    return len(json.dumps(value, ensure_ascii=False, separators=(",", ":")).encode())


def overlap(previous, pin, view):
    """Content overlap only: the log establishes neither acknowledgement nor patch safety."""
    if not previous or pin is None or pin != previous.get("state_id"):
        return Counter()
    fields = [k for k in REUSABLE if k in previous and k in view and
              json.dumps(previous[k], sort_keys=True) == json.dumps(view[k], sort_keys=True)]
    short = {k: v for k, v in view.items() if k not in fields}
    short["reuse"] = {"observation_id": previous["observation_id"], "fields": fields}
    return Counter(comparable=1, overlap=max(0, encoded(view) - encoded(short)))


def measure(events, arm):
    """One session. Count the host's output string once, never its metadata copy."""
    prefix = {"state": "browser_state_state_", "browse": "browse_"}[arm]
    totals, tools = Counter(), defaultdict(Counter)
    steps, calls, seen = set(), set(), set()
    session = active = None
    previous = None
    for event in events:
        kind = event["type"]
        if kind not in ("step_start", "step_finish", "tool", "tool_use"):
            continue
        part = event["part"]
        session = session or part["sessionID"]
        message = part["messageID"]
        if not session or session != part["sessionID"] or not message:
            raise ValueError("foreign or unidentified event")
        if kind == "step_start":
            if active or message in steps:
                raise ValueError("overlapping or duplicate step")
            active = message
            steps.add(message)
            continue
        if active != message:
            raise ValueError("unpaired step or tool")
        if kind == "step_finish":
            usage = part["tokens"]
            values = {k: usage[k] for k in ("input", "output", "reasoning")}
            values.update(cache_read=usage["cache"]["read"], cache_write=usage["cache"]["write"])
            if any(type(x) is not int or x < 0 for x in values.values()):
                raise ValueError("invalid usage")
            if len(steps) == 1:
                totals["first_input"] = values["input"]
                totals["first_cached"] = values["cache_read"]
            totals.update(values)
            active = None
            continue
        if part["id"] in calls or not part["tool"].startswith(prefix):
            raise ValueError("duplicate or foreign tool")
        calls.add(part["id"])
        name = part["tool"].removeprefix(prefix)
        tool = tools[name]
        state = part["state"]
        tool["calls"] += 1
        if state["status"] == "error":
            tool["errors"] += 1
            continue
        if state["status"] != "completed":
            raise ValueError("unfinished tool")
        metadata = state["metadata"]
        truncated = metadata["metadata"]["truncated"]
        if type(truncated) is not bool:
            raise ValueError("unknown truncation")
        data = state["output"].encode("utf-8")
        digest = hashlib.sha256(data).digest()
        tool["truncated"] += int(truncated)
        tool["files"] += sum(item["type"] == "file" for item in metadata["content"])
        tool["bytes"] += len(data)
        if arm == "state" and name in VIEWS and not truncated:
            body = json.loads(data)
            view = body.get("next", body)
            if name == "act":
                tool["act_parsed"] += 1
                tool["compact"] += int(state["input"].get("compact") is True)
                tool["applied"] += int("applied_observation_id" in state["input"])
                tool["act_bytes"] += encoded(body)
                if view and "next" in body:
                    tool["next_bytes"] += encoded(view)
                    tool.update(overlap(previous, state["input"].get("state_id"), view))
            if isinstance(view, dict) and "observation_id" in view and "state_id" in view and (
                    "surface" in view or "actions" in view and "regions" in view):
                previous = view
        tool["repeated_bytes"] += len(data) if digest in seen else 0
        seen.add(digest)
        # If retained in full, this result can enter later steps, not this one.
        tool["weighted"] += len(data) * len(steps)
    if active or not steps:
        raise ValueError("incomplete session")
    totals["steps"] = len(steps)
    totals["sessions"] = 1
    totals["flat_input"] = len(steps) * (totals["first_input"] + totals["first_cached"])
    for tool in tools.values():
        tool["exposure"] = len(steps) * tool["bytes"] - tool.pop("weighted", 0)
        totals.update(tool)
    return totals, tools


def audit(root):
    with FROZEN.open() as stream:
        rows = [r for r in csv.DictReader(stream) if r["suite"] == root.name]
    if not rows:
        raise ValueError("unknown inventory")
    groups = defaultdict(Counter)
    for row in rows:
        if row["verdict"] == "unavailable":
            continue
        task, arm = row["task"], row["arm"]
        group = task[:2] if root.name == "live-feedback-combined-v3" else root.name
        with (root / f"{task}-{arm}.events.jsonl").open(encoding="utf-8") as stream:
            result, tools = measure((json.loads(line) for line in stream if line.strip()), arm)
        tokens = sum(result[k] for k in ("input", "output", "reasoning"))
        if tokens != int(row["tokens"]) or any(result[k] != int(row[k])
                for k in ("cache_read", "steps", "calls", "errors")):
            raise ValueError("events disagree with frozen measurements")
        groups[group, arm, "all"].update(result)
        for name, counters in tools.items():
            groups[group, arm, name].update(counters)
    return groups


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("roots", nargs="+", type=Path)
    parser.add_argument("--tools", action="store_true")
    args = parser.parse_args()
    for directory in args.roots:
        for key, counts in sorted(audit(directory).items()):
            if args.tools or key[-1] == "all":
                print(*key, json.dumps(counts, sort_keys=True))
