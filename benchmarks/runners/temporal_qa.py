#!/usr/bin/env python3
"""Recount QA receipts. No page content, tool arguments or oracles in output."""
from collections import Counter
import argparse
import json
from pathlib import Path

from decision_exposure import ACTIONS, LOOKUPS, calls, number


def audit(session):
    counts = Counter(sessions=1)
    receipts = []
    for call in session:
        if "expect" in call.args and call.name in ACTIONS | {"wait", "read"}:
            result = call.result or {}
            check = result.get("expectation", result)
            truth = check.get("result")
            counts["expect"] += 1
            counts["expect_" + (truth if truth in ("True", "False", "Unknown") else "missing")] += 1
            counts["explicit_wait"] += int(call.name == "wait" or "wait_ms" in call.args)
            if result.get("effect") == "satisfied" and truth in ("False", "Unknown"):
                counts["local_yes_expect_" + truth] += 1
        if call.name not in ACTIONS:
            continue
        requested = call.args.get("items", [call.args])
        counts["requested"] += len(requested)
        if call.failed or not call.result:
            counts["missing"] += len(requested)
            continue
        items = call.result.get("items", [call.result])
        if len(items) > len(requested):
            raise ValueError("unexpected extra action receipt")
        counts["missing"] += len(requested) - len(items)
        for request, item in zip(requested, items):
            action_id = number(request.get("action_id"))
            if action_id is None or action_id != number(item.get("action_id")):
                raise ValueError("action receipt is not bound to the request")
            if item.get("dispatch") != "acknowledged":
                counts["not_acknowledged"] += 1
                continue
            counts["ack"] += 1
            evidence = item.get("evidence") or {}
            local = evidence.get("predicate") == "value_equals"
            counts["value_check"] += int(local)
            counts["local_yes"] += int(local and item.get("effect") == "satisfied")
            counts["inconclusive"] += int(item.get("effect") == "inconclusive")
            counts["transition"] += int("checked_transition" in evidence)
            counts["no_postcondition"] += int(evidence.get("gap") == "no_postcondition")
            receipts.append(call)
    # One boundary per assistant message, not per item or parallel peer.
    # A follow-up can be discovery; these are not avoidable-decision counts.
    starts = {}
    for call in session:
        starts.setdefault(call.step, []).append(call)
    steps = list(starts.values())
    acknowledged = {call.step for call in receipts}
    for step, following in zip(steps, steps[1:]):
        if step[0].step not in acknowledged or max(c.end for c in step) >= following[0].start:
            continue
        counts["next_step"] += 1
        if all(c.name in LOOKUPS | {"observe", "wait", "snapshot", "screenshot"} for c in following):
            counts["next_inspection"] += 1
        if any(c.name == "eval" for c in following):
            counts["next_eval"] += 1
    counts["with_local_yes"] = int(counts["local_yes"] > 0)
    return counts


def inventory(path):
    totals = Counter()
    seen = set()
    for cell in json.loads((path / "summary.json").read_text()):
        if cell["arm"] != "state" or not cell.get("result"):
            continue
        if cell["task"] in seen:
            raise ValueError("duplicate state cell")
        seen.add(cell["task"])
        with Path(cell["result"]["raw"]).open() as raw:
            counts = audit(list(calls(map(json.loads, raw))))
        if cell["judgment"]["status"] == "fail":
            totals["failed_with_local_yes"] += counts["with_local_yes"]
        totals.update(counts)
    return totals


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("paths", nargs="+", type=Path)
    for path in parser.parse_args().paths:
        print(path.name, json.dumps(inventory(path), sort_keys=True))
