#!/usr/bin/env python3
"""Plan-arm benchmark for the QA suite.

This is a deterministic arm: no model, no tokens. It runs the `qa_plan` binary
against the same browser endpoint and judges the final page with the same oracle.
"""

import argparse
import datetime as dt
import hashlib
import json
import os
import subprocess
import sys
import time
import urllib.request
from pathlib import Path
from urllib.parse import urlsplit

sys.path.insert(0, str(Path(__file__).resolve().parent))
import live_feedback as feedback
import pass1


def websocket_url(endpoint):
    return json.load(urllib.request.urlopen(endpoint + "/json/version"))["webSocketDebuggerUrl"]


def digest(path):
    return hashlib.sha256(Path(path).read_bytes()).hexdigest()


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--suite", type=Path, default=Path("benchmarks/tasks/qa-combined-v1.json"))
    parser.add_argument("--endpoint", default="http://127.0.0.1:9223")
    parser.add_argument("--binary", type=Path, default=Path("target/debug/qa_plan"))
    parser.add_argument("--tasks", nargs="+")
    args = parser.parse_args()
    args.out.mkdir(parents=True, exist_ok=False)
    suite = json.loads(args.suite.read_text())
    tasks = [task for task in suite["tasks"] if task.get("plan")]
    if args.tasks:
        tasks = [task for task in tasks if task["id"] in args.tasks]
    repo = Path(__file__).resolve().parents[2]
    binary = args.binary if args.binary.is_absolute() else repo / args.binary
    if not binary.exists():
        raise SystemExit(f"qa_plan binary not found: {binary}; run cargo build -p state-harness --bins")
    manifest = {
        "created_at": dt.datetime.now(dt.timezone.utc).isoformat(),
        "suite": suite["id"],
        "suite_sha256": digest(args.suite),
        "product_commit": subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=repo, text=True).strip(),
        "dirty": bool(subprocess.check_output(["git", "status", "--porcelain"], cwd=repo, text=True).strip()),
        "arm": "plan",
        "binary": str(binary),
        "binary_sha256": digest(binary),
        "endpoint": args.endpoint,
        "task_ids": [task["id"] for task in tasks],
    }
    pass1.save(args.out / "manifest.json", manifest)
    rows = []
    for task in tasks:
        origins = {f"{urlsplit(task['root']).scheme}://{urlsplit(task['root']).netloc}"}
        marker = f"feedback-{task['id']}-plan"
        target = pass1.prepare_cell(args.endpoint, origins, marker)
        work = (args.out / "workspaces" / task["id"]).resolve()
        work.mkdir(parents=True)
        plan_path = work / "plan.json"
        pass1.save(plan_path, {"plan": task["plan"]})
        env = os.environ.copy()
        env["BROWSER_STATE_CDP_URL"] = websocket_url(args.endpoint)
        env["BROWSER_STATE_TARGET_URL"] = marker
        started = time.monotonic()
        stdout = ""
        stderr = ""
        exit_code = 1
        report = {}
        try:
            process = subprocess.run(
                [str(binary), str(plan_path)], cwd=repo, env=env,
                capture_output=True, text=True, timeout=420, check=False,
            )
            exit_code = process.returncode
            stdout = process.stdout
            stderr = process.stderr
            report = json.loads(stdout) if stdout.strip() else {}
        except Exception as error:  # noqa: BLE001 - infrastructure boundary
            stderr = str(error)
        wall_ms = round((time.monotonic() - started) * 1000)
        pages = []
        errors = []
        for page in pass1.pages(args.endpoint):
            if page["targetId"] != target:
                continue
            try:
                pages.append(feedback.extract(args.endpoint, page["targetId"], task))
            except Exception as error:  # noqa: BLE001 - evidence boundary
                errors.append(str(error))
        answer = None
        for evidence in pages:
            if feedback.same_origin(evidence.get("location", ""), task["source"]):
                answer = {**evidence.get("values", {}), "url": evidence.get("location")}
        source_after = feedback.probe(args.endpoint, task)
        verdict = feedback.judge(
            task, answer, None if errors else pages, source_after, exit_code == 0
        )
        row = {
            "task": task["id"],
            "arm": "plan",
            "wall_ms": wall_ms,
            "exit": exit_code,
            "plan": report,
            "stdout": stdout[-4000:],
            "stderr": stderr[-2000:],
            "final_evidence": pages,
            "evidence_errors": errors,
            "judgment": verdict,
        }
        rows.append(row)
        pass1.save(args.out / f"{task['id']}-plan.json", row)
        pass1.save(args.out / "summary.json", rows)
        print(task["id"], verdict, "wall", wall_ms, flush=True)
        feedback.close_target(args.endpoint, target)
    metrics = {
        "requested_cells": len(tasks),
        "recorded_cells": len(rows),
        "pass": sum(row["judgment"]["status"] == "pass" for row in rows),
        "fail": sum(row["judgment"]["status"] == "fail" for row in rows),
        "invalid": sum(row["judgment"]["status"] == "invalid" for row in rows),
        "wall_ms": sum(row["wall_ms"] for row in rows),
        "steps_completed": sum(row.get("plan", {}).get("completed", 0) for row in rows),
        "steps_total": sum(row.get("plan", {}).get("total", 0) for row in rows),
        "stopped": [row["task"] for row in rows if row.get("plan", {}).get("stopped_reason")],
    }
    pass1.save(args.out / "metrics.json", metrics)
    print(json.dumps(metrics, indent=1))


if __name__ == "__main__":
    main()
