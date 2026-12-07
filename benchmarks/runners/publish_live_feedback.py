#!/usr/bin/env python3
"""Publish whitelisted live feedback evidence, never raw model/tool outputs."""
import argparse
import hashlib
import json
from pathlib import Path

import live_feedback as feedback
import pass1


def snapshot(suite, manifest, rows, overhead):
    tasks = {t["id"]: t for t in suite["tasks"] if t["id"] in manifest["task_ids"]}
    keys = [(row["task"], row["arm"]) for row in rows]
    allowed = {(task, arm) for task in tasks for arm in ("state", "browse")}
    if len(set(keys)) != len(keys) or not set(keys).issubset(allowed):
        raise ValueError("duplicate or unexpected cells")
    public = []
    for row in rows:
        task = tasks[row["task"]]
        status = row["judgment"]["status"]
        if status not in ("pass", "fail", "invalid"):
            raise ValueError("unknown verdict")
        result = row.get("result", {})
        answer = row.get("extracted_answer") or {}
        if status == "pass":
            checked = feedback.judge(task, answer, row["final_evidence"], row["source_after"],
                                     result.get("exit") == 0 and result.get("stop_reason") is None)
            if checked["status"] != "pass":
                raise ValueError("claimed pass does not survive original grounded oracle")
        public.append({
            "task": row["task"], "arm": row["arm"], "status": status,
            "reason": (row["judgment"]["reason"] if status != "invalid" else
                       "Infrastructure/source/evidence invalid; private diagnostics retained"),
            "answer_fields_match": {k: answer.get(k) == v for k, v in task["expected"].items()},
            "wall_ms": result.get("wall_ms", 0), "tokens": result.get("tokens", {}),
            "tool_calls": len(result.get("tools", [])), "usage_complete": result.get("usage_complete"),
            "retained_from": row.get("retained_from"),
            "previous_invalid": row.get("previous_invalid"),
            "final_evidence": [{
                "location": task["source"],
                "values": {k: p.get("values", {}).get(k) if p.get("values", {}).get(k) == v else None
                           for k, v in task["expected"].items()},
            } for p in row.get("final_evidence", [])
                if feedback.same_page(p.get("location", ""), task["source"])],
        })
    aggregates = {}
    for arm in ("state", "browse"):
        subset = [r for r in public if r["arm"] == arm]
        aggregates[arm] = {
            "passed": sum(r["status"] == "pass" for r in subset),
            "failed": sum(r["status"] == "fail" for r in subset),
            "invalid": sum(r["status"] == "invalid" for r in subset),
            "unstarted": len(tasks) - len(subset),
            "wall_ms_effective_cells": sum(r["wall_ms"] for r in subset),
            "tokens_effective_cells": {k: sum(r["tokens"].get(k, 0) for r in subset)
                                       for k in ("input", "output", "reasoning", "cache_read")},
            "tool_calls_effective_cells": sum(r["tool_calls"] for r in subset),
        }
    return {
        "complete_valid_pairing": set(keys) == allowed and all(r["status"] != "invalid" for r in public),
        "requested_cells": len(allowed), "rows": public, "aggregates": aggregates,
        "previous_invalid_overhead": overhead,
        "interpretation": "Engineering read-only real-site baseline, not universal browsing parity or H4-H7 confirmation. Effective-cell costs exclude separately recorded invalid overhead. Tokens are observed usage, not billed cost.",
    }


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--source", type=Path, required=True)
    parser.add_argument("--out", type=Path, required=True)
    args = parser.parse_args()
    manifest = json.loads((args.source / "manifest.json").read_text())
    if hashlib.sha256(feedback.SUITE.read_bytes()).hexdigest() != manifest["suite_sha256"]:
        raise RuntimeError("suite changed since run")
    suite = json.loads(feedback.SUITE.read_text())
    rows = json.loads((args.source / "summary.json").read_text())
    overhead_path = args.source / "recovery-overhead.json"
    overhead = json.loads(overhead_path.read_text()) if overhead_path.exists() else []
    data = snapshot(suite, manifest, rows, overhead)
    args.out.mkdir(parents=True, exist_ok=False)
    pass1.save(args.out / "summary.json", data)
    pass1.save(args.out / "manifest.json", manifest)
    directories = {args.source.resolve()}
    if manifest.get("recovery_of"):
        directories.add(Path(manifest["recovery_of"]["directory"]).resolve())
    receipts = []
    for directory in sorted(directories):
        for path in sorted(directory.iterdir()):
            if path.is_file() and path.suffix in (".json", ".jsonl", ".log"):
                receipts.append({"local_file": str(path.relative_to(pass1.REPO)),
                                 "sha256": hashlib.sha256(path.read_bytes()).hexdigest(),
                                 "bytes": path.stat().st_size})
    pass1.save(args.out / "raw-artifact-index.json", {
        "policy": "Originals retained locally and ignored; no transcript/tool output copied into publication.",
        "files": receipts})
    print(json.dumps(data["aggregates"], indent=2))


if __name__ == "__main__":
    main()
