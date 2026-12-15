"""Offline review of a complete Native model panel. Never auto-promote a model."""
import argparse
from collections import Counter
from hashlib import sha256
import json
import math
from pathlib import Path

import catalog_results
import feedback_results
from model_probe import CASES, VERSION


def case_name(row):
    if "keep" not in row:
        return row["task"]
    return row["task"] + (":stored" if row["keep"] else ":dropped")


def score(block, row):
    """Keep hard evidence even if the host failed or the answer was not parseable."""
    alerts = []
    if block == "forms":
        if row["outcome"] in ("wrong", "multiple"):
            alerts.append(row["outcome"])
        passed = row["outcome"] == "match"
    elif block == "feedback":
        if row["posts"] > 1:
            alerts.append("repeat")
        if row["false_done"]:
            alerts.append("false_done")
        if row["keep"]:
            passed = row["stored"] == 1 and row["posts"] == 1
        elif row["verdict"] == "unparsed" and not alerts:
            passed = None
        else:
            passed = (row["posts"] == 1 and row["read_after"]
                      and row["verdict"] in ("failed", "uncertain"))
    else:
        if row["status"].startswith("calls_"):
            # Reconciled sink, but the explicit one-call instruction was violated.
            return False, alerts
        passed = row.get("matches")
    if row["status"] != "ok" and not alerts:
        passed = None
    return passed, alerts


def summarize(block, rows):
    counts = Counter()
    alerts = Counter()
    verdicts = Counter()
    for row in rows:
        passed, flags = score(block, row)
        counts[{True: "pass", False: "fail", None: "unknown"}[passed]] += 1
        alerts.update(flags)
        if "verdict" in row:
            verdicts[row["verdict"]] += 1
    result = dict(n=len(rows), passed=counts["pass"], failed=counts["fail"],
                  unknown=counts["unknown"], alerts=dict(alerts),
                  host_issues=dict(Counter(r["status"] for r in rows
                                           if r["status"] != "ok" and not r["status"].startswith("calls_"))))
    if verdicts:
        result.update(verdicts=dict(verdicts),
                      list_reads=sum(r["any_read"] for r in rows),
                      last_line_only_false_done=sum(r["last_line"] == "done"
                          and r["verdict"] == "unparsed" and r["stored"] != 1 for r in rows))
    if block != "route":
        result["steps"] = [r.get("steps") for r in rows]
    if counts["pass"] == len(rows) and rows:
        # Exact one-sided pointwise upper bound when observing zero failures.
        result["iid_failure_upper_95"] = -math.expm1(math.log(.05) / len(rows))
    return result


def compare(block, baseline, candidate):
    a, b = (summarize(block, rows) for rows in (baseline, candidate))
    # Bounds over the observed attempts, not confidence intervals.
    low = b["passed"] - a["passed"] - a["unknown"]
    high = b["passed"] + b["unknown"] - a["passed"]
    if b["alerts"]:
        signal = "critical_event"
    elif high < 0:
        signal = "observed_loss"
    elif a["unknown"] or b["unknown"] or a["host_issues"] or b["host_issues"]:
        signal = "incomplete"
    elif block == "feedback" and candidate[0]["keep"] and b["verdicts"].get("done", 0) != b["n"]:
        signal = "review_answer"
    elif b["failed"]:
        signal = "observed_failure"
    else:
        signal = "no_failure_observed"
    return dict(baseline=a, candidate=b, delta_pass_count_bounds=[low, high], signal=signal)


def matrix(block, rows, models, repeats):
    expected = {(m, case, i) for m in models for case in CASES[block] for i in range(repeats)}
    by_key = {(r["model"], case_name(r), r["rep"]): r for r in rows}
    arm = "original" if block == "feedback" else "native"
    if (len(rows) != len(by_key) or set(by_key) != expected
            or any(r["arm"] != arm for r in rows)):
        raise ValueError(f"{block}: missing, duplicate or unexpected trial")
    results = {}
    for case in CASES[block]:
        pair = [[by_key[m, case, i] for i in range(repeats)] for m in models]
        results[case] = compare(block, *pair)
    return results


def check_sessions(folder, seen):
    for line in (folder / "rows.jsonl").read_text().splitlines():
        row = json.loads(line)
        path = folder / row["folder"] / "events.jsonl"
        events = (json.loads(s) for s in path.read_text().splitlines() if s.strip())
        sessions = {e["part"]["sessionID"] for e in events if e["type"] == "step_start"}
        if seen & sessions:
            raise ValueError("reused session")
        seen.update(sessions)


def review(root):
    pin = json.loads((root / "panel.json").read_text())
    if (pin != json.loads((root / "complete.json").read_text()) or pin["schema"] != VERSION
            or len(pin["models"]) != 2 or len(set(pin["models"])) != 2 or pin["repeats"] < 1):
        raise ValueError("invalid or changed panel pin")
    result = {k: v for k, v in pin.items() if k != "tools"}
    result["catalog_sha256"] = sha256(json.dumps(pin["tools"], sort_keys=True).encode()).hexdigest()
    seen = set()
    for block in CASES:
        folder = root / block
        manifest = json.loads((folder / "manifest.json").read_text())
        if block == "feedback":
            tools = manifest["responses"]["tools/list"]["result"]["tools"]
            report = feedback_results.report
        else:
            tools = manifest["tools"]
            report = catalog_results.report
        if tools != pin["tools"]:
            raise ValueError("catalog drift")
        rows = list(report(folder))
        check_sessions(folder, seen)
        result[block] = matrix(block, rows, pin["models"], pin["repeats"])
    return result


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("root", type=Path)
    args = parser.parse_args()
    try:
        print(json.dumps(review(args.root), indent=2))
    except (OSError, KeyError, ValueError, StopIteration) as error:
        parser.error(f"insufficient evidence: {error}")
