#!/usr/bin/env python3
"""Recheck the frozen QA matrix and export only public, bounded measurements."""
import argparse
import hashlib
import json
import re
from pathlib import Path
from urllib.parse import urlsplit

import live_feedback as feedback

SUITE = feedback.SUITE.with_name("qa-combined-v2.json")
ARMS = ("state", "browse")
READS = {"state_find", "state_expand", "state_entities", "state_read", "state_observe",
         "state_snapshot", "state_eval", "browse_snapshot", "browse_eval", "browse_screenshot"}
ACTIONS = {"state_act", "state_act_batch", "browse_click", "browse_fill", "browse_type",
           "browse_select", "browse_press"}


def count(value):
    if type(value) is not int or value < 0:
        raise ValueError("invalid or absent measurement")
    return value


def costs(result):
    calls = result["tools"]
    names = [call["tool"].removeprefix("browser_state_") for call in calls]
    return {
        "wall_ms": count(result["wall_ms"]),
        "recorded_tokens": sum(count(result["tokens"][key]) for key in ("input", "output", "reasoning")),
        "calls": len(calls),
        "tool_errors": sum(call["status"] == "error" for call in calls),
        "eval": sum(name in ("state_eval", "browse_eval") for name in names),
        "follow_up_reads": sum(a in ACTIONS and b in READS for a, b in zip(names, names[1:])),
    }


def check_cell(task, arm, row):
    if row is None:
        return {"task": task["id"], "arm": arm, "status": "unstarted"}
    status = row["judgment"]["status"]
    if status not in ("pass", "fail", "invalid"):
        raise ValueError("unrecognized verdict")
    cell = {"task": task["id"], "arm": arm, "status": status}
    result = row.get("result")
    if result:
        cell["cost"] = costs(result)
        cell["usage_complete"] = result.get("usage_complete") is True
    if status == "invalid":
        return cell
    if not result:
        raise ValueError("product verdict without an attempt")
    answer = feedback.parse_answer(result["texts"], task["expected"])
    pages = None if row.get("evidence_errors") else row.get("final_evidence")
    replay = feedback.judge(task, answer, pages, row["source_after"],
                            result["exit"] == 0 and result["stop_reason"] is None)
    if status == "pass":
        # A different retained tab on the same origin cannot support the citation.
        prefix = "browser_state_state_" if arm == "state" else "browse_"
        used_arm = any(call["tool"].startswith(prefix) and call["status"] == "completed"
                       for call in result["tools"])
        grounded = used_arm and replay["status"] == "pass" and any(
            feedback.same_page(page["location"], answer["url"])
            and page.get("values") == task["expected"] for page in pages)
        if not grounded:
            cell["status"] = "false_success"
    elif replay["status"] != status:
        raise ValueError("inconsistent product verdict")
    return cell


def report(suite, manifest, rows):
    tasks = suite["tasks"]
    ids = [task["id"] for task in tasks]
    origins = {urlsplit(task["root"]).hostname for task in tasks}
    if (len(set(ids)) != len(ids) or len(ids) < 24 or len(origins) < 6
            or manifest["task_ids"] != ids or manifest["suite"] != suite["id"]
            or manifest.get("capture_gate")):
        raise ValueError("not a full paired QA release inventory")
    indexed = {(r["task"], r["arm"]): r for r in rows}
    if len(indexed) != len(rows) or any(t not in ids or a not in ARMS for t, a in indexed):
        raise ValueError("duplicate or unexpected cells")
    cells = [check_cell(t, a, indexed.get((t["id"], a))) for t in tasks for a in ARMS]
    totals = {}
    for arm in ARMS:
        subset = [c for c in cells if c["arm"] == arm]
        totals[arm] = {s: sum(c["status"] == s for c in subset)
                       for s in ("pass", "fail", "invalid", "unstarted", "false_success")}
        measured = [c["cost"] for c in subset if "cost" in c]
        if measured:
            totals[arm]["measured_cost"] = {k: sum(c[k] for c in measured) for k in measured[0]}
        totals[arm]["incomplete_usage"] = sum(c.get("usage_complete") is False for c in subset)
    complete = all(c["status"] in ("pass", "fail") for c in cells)
    return {"complete_valid_pairing": complete, "origins": len(origins),
            "tasks": len(tasks), "totals": totals, "cells": cells}


def read_run(source):
    manifest = json.loads((source / "manifest.json").read_text())
    digest = hashlib.sha256(SUITE.read_bytes()).hexdigest()
    if manifest["suite_sha256"] != digest:
        raise ValueError("suite changed")
    binary = hashlib.sha256((source / "state-harness-frozen").read_bytes()).hexdigest()
    commit = manifest["product_commit"]
    if (binary != manifest["binary_sha256"] or not re.fullmatch("[a-f0-9]{40}", commit)
            or manifest["dirty"] is not False):
        raise ValueError("unverified product identity")
    rows = json.loads((source / "summary.json").read_text())
    data = report(json.loads(SUITE.read_text()), manifest, rows)
    overhead = source / "recovery-overhead.json"
    if overhead.exists():
        # Recovery receipts include local paths. Never publish those paths.
        data["previous_invalid"] = [
            {"task": r["task"], "arm": r["arm"], "wall_ms": count(r["wall_ms"]),
             "tool_calls": count(r["tool_calls"])}
            for r in json.loads(overhead.read_text())
            if r["task"] in manifest["task_ids"] and r["arm"] in ARMS
        ]
    data.update(suite_sha256=digest, binary_sha256=binary, commit=commit)
    return data


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--source", type=Path, required=True)
    parser.add_argument("--out", type=Path, required=True)
    args = parser.parse_args()
    data = read_run(args.source)
    args.out.write_text(json.dumps(data, indent=2) + "\n")
    print(json.dumps(data["totals"], indent=2))
    return 0 if data["complete_valid_pairing"] else 2


if __name__ == "__main__":
    raise SystemExit(main())
