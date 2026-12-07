#!/usr/bin/env python3
"""Replay existing timings. Never treat residual wall as measured model latency."""
import argparse
import hashlib
import json
from pathlib import Path

import pass1


def union_ms(intervals):
    total, end = 0, None
    for start, stop in sorted(intervals):
        if stop < start:
            raise ValueError("negative interval")
        if end is None or start >= end:
            total += stop - start
        elif stop > end:
            total += stop - end
        end = max(end, stop) if end is not None else stop
    return total


def analyze(events, wall_ms):
    timestamps = [e["timestamp"] for e in events if isinstance(e.get("timestamp"), (int, float))]
    if not timestamps:
        raise ValueError("no event timestamps")
    first, last = min(timestamps), max(timestamps)
    span = last - first
    if span > wall_ms:
        raise ValueError("event span exceeds monotonic wall; clocks incompatible")
    tools, gaps, details, missing = {}, [], [], 0
    previous_finish = None
    steps = 0
    for index, event in enumerate(events):
        stamp = event.get("timestamp")
        if event.get("type") == "step_start" and previous_finish is not None:
            if stamp is None or stamp < previous_finish:
                raise ValueError("invalid step chronology")
            gaps.append((previous_finish, stamp))
            previous_finish = None
        if event.get("type") == "step_finish":
            previous_finish = stamp
            steps += 1
        if event.get("type") not in ("tool", "tool_use"):
            continue
        part = event.get("part", {})
        state = part.get("state", {})
        if state.get("status") not in ("completed", "error"):
            continue
        key = part.get("id") or part.get("partID") or ("unkeyed-event", index)
        timing = state.get("time", {})
        start, stop = timing.get("start"), timing.get("end")
        if not isinstance(start, (int, float)) or not isinstance(stop, (int, float)):
            missing += 1
            continue
        if not first <= start <= stop <= last:
            raise ValueError("tool interval outside event span")
        if key in tools:
            if tools[key] != (start, stop):
                raise ValueError("conflicting duplicate tool timing")
            continue
        tools[key] = (start, stop)
        details.append({"tool": part.get("tool"), "duration_ms": stop - start,
                        "status": state["status"]})
    tool_intervals = list(tools.values())
    tool_union = union_ms(tool_intervals)
    gap_union = union_ms(gaps)
    if union_ms(tool_intervals + gaps) != tool_union + gap_union:
        raise ValueError("tool timing overlaps inter-step gaps; cannot use disjoint decomposition")
    return {
        "wall_ms": wall_ms, "event_span_ms": span,
        "tool_union_ms": tool_union, "tool_timing_complete": missing == 0,
        "missing_tool_timings": missing,
        "inter_step_gap_ms": gap_union, "completed_steps": steps,
        "within_step_outside_recorded_tools_ms": span - tool_union - gap_union,
        "outside_event_span_ms": wall_ms - span,
        "tools": details,
        "caveat": "Tool intervals include server/browser/transport, not product CPU alone. Inter-step and other residuals mix model/provider/harness/streaming time; not direct model latency. If timing is missing, tool union is a lower bound and residual an upper bound.",
    }


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--source", type=Path, required=True)
    parser.add_argument("--out", type=Path, required=True)
    args = parser.parse_args()
    rows = json.loads((args.source / "summary.json").read_text())
    shared = {r["task"] for r in rows if r["arm"] == "state" and r["judgment"]["status"] == "pass"} & {
        r["task"] for r in rows if r["arm"] == "browse" and r["judgment"]["status"] == "pass"}
    result = []
    for row in rows:
        if row["task"] not in shared:
            continue
        raw = Path(row["result"]["raw"])
        events = [json.loads(line) for line in raw.read_text().splitlines() if line.strip()]
        timing = analyze(events, row["result"]["wall_ms"])
        timing.update(task=row["task"], arm=row["arm"], raw=str(raw),
                      raw_sha256=hashlib.sha256(raw.read_bytes()).hexdigest())
        result.append(timing)
    totals = {}
    fields = ("wall_ms", "tool_union_ms", "inter_step_gap_ms",
              "within_step_outside_recorded_tools_ms", "outside_event_span_ms", "completed_steps")
    for arm in ("state", "browse"):
        subset = [r for r in result if r["arm"] == arm]
        totals[arm] = {field: sum(row[field] for row in subset) for field in fields}
        totals[arm]["tool_timing_complete"] = all(r["tool_timing_complete"] for r in subset)
    pass1.save(args.out, {"scope": "Five shared successes only; deterministic replay, no new model calls",
                         "rows": result, "totals": totals})
    print(json.dumps(totals, indent=2))


if __name__ == "__main__":
    main()
