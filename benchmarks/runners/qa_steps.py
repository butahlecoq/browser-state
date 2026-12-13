"""Reproduce the numeric QA v2 step supplement from private event logs."""
import argparse
import hashlib
import json
from pathlib import Path

import pass1
import qa_release
import timing_live_feedback as timing


def measurements(raw, cost):
    events = [json.loads(line) for line in raw.splitlines() if line.strip()]
    markers = [e["type"] for e in events if e["type"] in ("step_start", "step_finish")]
    if not markers or markers != ["step_start", "step_finish"] * (len(markers) // 2):
        raise ValueError("unpaired step events")
    steps = []
    active = False
    for event in events:
        if event["type"] == "step_start":
            steps.append([])
            active = True
        if event["type"] in ("tool", "tool_use"):
            if not active:
                raise ValueError("tool outside step")
            steps[-1].append(event["part"]["tool"].removeprefix("browser_state_"))
        if event["type"] == "step_finish":
            active = False
            usage = event["part"]["tokens"]
            for value in (usage["input"], usage["output"], usage["reasoning"], usage["cache"]["read"]):
                qa_release.count(value)
    parsed = pass1.parse_events(raw.decode())
    if qa_release.costs({**parsed, "wall_ms": cost["wall_ms"]}) != cost:
        raise ValueError("events disagree with frozen costs")
    row = timing.analyze(events, cost["wall_ms"])
    if (not row["tool_timing_complete"] or len(row["tools"]) != cost["calls"]
            or sum(map(len, steps)) != cost["calls"]):
        raise ValueError("incomplete tool timing")
    # A standalone read is a candidate for investigation, not necessarily avoidable.
    reads = [b[0] for a, b in zip(steps, steps[1:]) if set(a) & qa_release.ACTIONS
             and len(b) == 1 and b[0] in qa_release.READS]
    return {"standalone_reads_after_action": len(reads),
            "standalone_evals_after_action": sum(t in ("state_eval", "browse_eval") for t in reads),
            **parsed["tokens"], **{key: qa_release.count(row[key]) for key in (
        "completed_steps", "tool_union_ms", "inter_step_gap_ms",
        "within_step_outside_recorded_tools_ms", "outside_event_span_ms")}}


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--source", type=Path, required=True)
    parser.add_argument("--out", type=Path, required=True)
    args = parser.parse_args()
    frozen = (pass1.REPO / "docs/reports/agent-experience-2026-12-13.json").read_bytes()
    report = json.loads(frozen)
    if qa_release.read_run(args.source) != report:
        raise ValueError("not the frozen QA v2 run")
    rows = {}
    for cell in report["cells"]:
        name = f"{cell['task']}-{cell['arm']}"
        raw = (args.source / f"{name}.events.jsonl").read_bytes()
        rows[name] = measurements(raw, cell["cost"])
    args.out.write_text(json.dumps({"report_sha256": hashlib.sha256(frozen).hexdigest(),
                                    "cells": rows}, indent=2) + "\n")


if __name__ == "__main__":
    main()
