"""Reconcile private logs and export bounded diagnostic rows without page content."""
import argparse
from collections import Counter
import csv
import json
from pathlib import Path
import re
import sys

from catalog_behavior import KEYS, reconcile, variant
from catalog_chromium import outcome


def report(root):
    manifest = json.loads((root / "manifest.json").read_text())
    rows = [json.loads(line) for line in (root / "rows.jsonl").read_text().splitlines()]
    expected = Counter(tuple(cell) for cell in manifest["cells"])
    keys = ("model", "arm", "task", "rep")
    if Counter(tuple(row[k] for k in keys) for row in rows) != expected or not all(
            n == 1 for n in expected.values()):
        raise ValueError("duplicate or incomplete block")
    seen = set()
    for row in rows:
        folder = root / row["folder"]
        event_file = folder / "events.jsonl"
        events = [json.loads(s) for s in event_file.read_text().splitlines() if s.strip()]
        result = {k: row[k] for k in keys + ("status",)}
        live = "outcome" in row
        if live:
            visits, posts = json.loads((folder / "http.json").read_text())
            result["outcome"] = outcome(row["task"], visits, posts)
            if result["outcome"] != row["outcome"]:
                raise ValueError("inconsistent receipt")
        if row["status"] == "ok":
            tools, back = variant(manifest["tools"], row["arm"])
            status, calls = reconcile(folder, events, tools, back)
            if status != "ok":
                raise ValueError("mismatched host and server")
            sid = next(e["part"]["sessionID"] for e in events if e["type"] == "step_start")
            if sid in seen:
                raise ValueError("repeated session")
            seen.add(sid)
            if live:
                if row["calls"] != [name for name, _ in calls]:
                    raise ValueError("inconsistent trajectory")
                host = [e["part"]["state"] for e in events if e["type"] == "tool_use"]
                changed = {"state_" + k for k in KEYS if "state_" + k not in back}
                hints = sum(bool(changed.intersection(re.findall(r"\bstate_[a-z_]+\b", h.get("output", ""))))
                            for h in host)
                usage = next(e["part"]["tokens"] for e in events if e["type"] == "step_finish")
                result.update(steps=row["steps"], errors=len(row["errors"]), hints=hints,
                              first=usage["input"] + usage["cache"]["read"] + usage["cache"]["write"],
                              calls=" ".join(row["calls"]))
            else:
                if len(calls) != 1 or calls[0][0] != row["choice"]:
                    raise ValueError("inconsistent choice")
                result.update(choice=row["choice"], matches=row.get("matches", ""))
        yield result


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("root", type=Path)
    data = list(report(parser.parse_args().root))
    writer = csv.DictWriter(sys.stdout, fieldnames=list(dict.fromkeys(k for r in data for k in r)),
                            lineterminator="\n")
    writer.writeheader()
    writer.writerows(data)
