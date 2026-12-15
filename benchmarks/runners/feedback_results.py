"""Reconcile local post-send experiments without exporting model or page content."""
import argparse
from collections import Counter
import csv
import json
from pathlib import Path
import sys

from catalog_behavior import reconcile
from dispatch_feedback import CASES, final_status, metrics


def evidence(events, arm, task):
    heading = CASES[task][3]
    outputs = [e["part"]["state"].get("output", "") for e in events if e["type"] == "tool_use"]
    first = None
    for event in events:
        if event["type"] != "tool_use" or event["part"]["tool"] != "browser_state_act":
            continue
        state = event["part"]["state"]
        if state["status"] != "completed":
            continue
        body = json.loads(state["output"])
        if body.get("dispatch") != "acknowledged" or body.get("effect") not in (
                "inconclusive", "not_verified"):
            continue
        if first is None:
            first = state["output"]
            if (body["effect"] == "not_verified") != (arm == "rename"):
                raise ValueError("unexpected label")
            if ("effect_note" in body) != (arm == "explain"):
                raise ValueError("unexpected note")
        elif "effect_note" in body or body["effect"] == "not_verified":
            raise ValueError("more than one intervention")
    return dict(exposed=first is not None, save_url="/save" in (first or ""),
                heading_first=heading in (first or ""), heading_any=any(heading in x for x in outputs))


def report(root):
    manifest = json.loads((root / "manifest.json").read_text())
    tools = manifest["responses"]["tools/list"]["result"]["tools"]
    back = {t["name"]: t["name"] for t in tools}
    keys = ("model", "task", "keep", "arm", "rep")
    rows = [json.loads(s) for s in (root / "rows.jsonl").read_text().splitlines()]
    ids = Counter(tuple(r[k] for k in keys) for r in rows)
    if ids != Counter(map(tuple, manifest["cells"])) or any(n != 1 for n in ids.values()):
        raise ValueError("incomplete or duplicate cells")
    seen = set()
    for row in rows:
        folder = root / row["folder"]
        events = [json.loads(s) for s in (folder / "events.jsonl").read_text().splitlines() if s.strip()]
        history = json.loads((folder / "history.json").read_text())
        result = {k: row[k] for k in (*keys, "status")}
        result.update(metrics(history, final_status(events)))
        result["last_line"] = final_status(events, last_line=True)
        if any(kind == "invalid" for kind, _ in history):
            raise ValueError("unexpected submission payload")
        n = 0
        for kind, count in history:
            if kind == "write" and row["keep"]:
                n += 1
            if count != n:
                raise ValueError("record count disagrees with fixture")
        result["any_read"] = any(kind == "read" for kind, _ in history)
        status, calls = reconcile(folder, events, tools, back)
        if status == "ok":
            if [n for n, _ in calls] != row["calls"]:
                raise ValueError("inconsistent receipt")
            sid = next(e["part"]["sessionID"] for e in events if e["type"] == "step_start")
            if sid in seen:
                raise ValueError("duplicate session")
            seen.add(sid)
            result.update(evidence(events, row["arm"], row["task"]))
            list_text = f"{CASES[row['task']][4]} {n}"
            result["list_count_text"] = any(
                list_text in e["part"]["state"].get("output", "")
                for e in events if e["type"] == "tool_use"
            )
            result["steps"] = sum(e["type"] == "step_finish" for e in events)
            result["call_count"] = len(calls)
            result["screenshots"] = sum(name == "screenshot" for name, _ in calls)
            if any(row[k] != v for k, v in result.items() if k in row):
                raise ValueError("stored result disagrees with events")
        elif row["status"] == "ok":
            raise ValueError("host and server logs no longer match")
        yield result


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("root", type=Path)
    rows = list(report(parser.parse_args().root))
    writer = csv.DictWriter(sys.stdout, fieldnames=list(dict.fromkeys(k for r in rows for k in r)),
                            lineterminator="\n")
    writer.writeheader()
    writer.writerows(rows)
