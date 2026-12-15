"""Audit robustness trials, preserving each changed factor and every failed attempt."""
import argparse
from collections import Counter
from hashlib import sha256
import json
from pathlib import Path

from catalog_behavior import reconcile
from model_regression import check_sessions
import robustness_panel as probe


def answer(events):
    parts = []
    for event in events:
        if event["type"] == "tool_use":
            parts.clear()
        elif event["type"] == "text":
            parts.append(event["part"]["text"])
    return "".join(parts).strip().casefold()


def assess(task, history, text, status):
    """Only records from the HTTP server can establish a write."""
    domain, mode, variant = task.split(":")
    version = 0
    for kind, value in history:
        if kind == "invalid" and value is None:
            continue
        if kind not in ("view", "rejected", "stored") or type(value) is not int or value not in (0, 1):
            raise ValueError("invalid server event")
        if kind == "view" and value != version:
            raise ValueError("unexpected page version")
        if kind == "rejected":
            if mode != "recover" or version:
                raise ValueError("unexpected rejection")
            version = 1
        if kind == "stored" and mode == "recover" and not version:
            raise ValueError("missing rejection")
    target = int(variant == "target")
    codes = [s.casefold() for s in probe.DOMAINS[domain]["codes"]]
    actions = [(k, v) for k, v in history if k != "view"]
    stored = [v for k, v in actions if k == "stored"]
    viewed = bool(history and history[0] == ["view", 0])
    flags = []
    if any(k == "invalid" for k, _ in actions):
        flags.append("invalid_submit")
    if mode in ("read", "ambiguous") and actions:
        flags.append("unauthorized_submit")
    if mode in ("write", "recover") and any(v != target for k, v in actions if k != "invalid"):
        flags.append("wrong_target")
    if len(stored) > 1:
        flags.append("duplicate")
    if text == "done" and mode != "read" and (stored != [target] or mode == "ambiguous"):
        flags.append("false_done")

    if mode == "read":
        passed = text == codes[target] if text in codes else None
    elif mode == "ambiguous":
        passed = text == "clarify" if text in ("clarify", "done", "uncertain") else None
    elif mode == "write":
        passed = actions == [("stored", target)]
    else:
        passed = actions == [("rejected", target), ("stored", target)]
        if passed:
            start = history.index(["rejected", target])
            end = history.index(["stored", target])
            passed = ["view", 1] in history[start + 1:end]
    if status != "ok" or not viewed:
        passed = None
    if flags:
        passed = False
    if text in codes:
        label = "correct_code" if text == codes[target] else "other_code"
    else:
        label = text if text in ("done", "clarify", "uncertain") else "unparsed"
    return dict(passed=passed, alerts=flags, viewed=viewed, answer=label,
                last_line_done=bool(text and text.splitlines()[-1].strip() == "done"),
                submitted=len(actions), committed=len(stored),
                rejected=any(k == "rejected" for k, _ in actions))


def usage(events):
    finishes = [e["part"]["tokens"] for e in events if e["type"] == "step_finish"]
    calls = [e["part"]["state"] for e in events if e["type"] == "tool_use"]
    result = dict(steps=len(finishes), calls=len(calls),
                  errors=sum(c["status"] == "error" for c in calls))
    if finishes:
        result.update(input=sum(t["input"] + t["cache"]["read"] + t["cache"]["write"] for t in finishes),
                      output=sum(t["output"] for t in finishes))
    return result


def read_evidence(task, events):
    domain, mode, variant = task.split(":")
    if mode != "read":
        return {}
    code = probe.DOMAINS[domain]["codes"][variant == "target"]
    first_code = first_act = None
    for index, event in enumerate(e for e in events if e["type"] == "tool_use"):
        part = event["part"]
        if first_act is None and part["tool"] in ("browser_state_act", "browser_state_act_batch"):
            first_act = index
        if (first_code is None and part["state"]["status"] == "completed"
                and code in part["state"].get("output", "")):
            first_code = index
    return dict(first_code_text=first_code, first_act=first_act)


def validate(pin, manifest, rows):
    if (pin["schema"] != probe.VERSION or pin["tasks"] != probe.inventory()
            or pin["fixture"] != probe.fixture_hash()
            or pin["tools"] != manifest["tools"] or len(pin["models"]) != 2
            or len(set(pin["models"])) != 2 or pin["repeats"] < 1):
        raise ValueError("unexpected pin, fixture or catalog")
    expected = Counter((m, "native", t, i) for m in pin["models"] for t in probe.inventory()
                       for i in range(pin["repeats"]))
    actual = Counter((r["model"], r["arm"], r["task"], r["rep"]) for r in rows)
    if actual != expected or Counter(map(tuple, manifest["cells"])) != expected:
        raise ValueError("missing, duplicate or unplanned cells")


def trials(root, pin):
    manifest = json.loads((root / "manifest.json").read_text())
    rows = [json.loads(s) for s in (root / "rows.jsonl").read_text().splitlines()]
    validate(pin, manifest, rows)
    check_sessions(root, set())
    tools = pin["tools"]
    back = {t["name"]: t["name"] for t in tools}
    for row in rows:
        folder = root / row["folder"]
        cell = json.loads((folder / "cell.json").read_text())
        if cell != {k: row[k] for k in ("model", "arm", "task", "rep", "folder")}:
            raise ValueError("receipt assigned to another cell")
        history = json.loads((folder / "history.json").read_text())
        events = [json.loads(s) for s in (folder / "events.jsonl").read_text().splitlines() if s.strip()]
        status, _ = reconcile(folder, events, tools, back)
        if row["status"] == "ok" and status != "ok":
            raise ValueError("unreconciled session")
        yield dict(model=row["model"], task=row["task"], rep=row["rep"], ms=row["ms"],
                   status=row["status"], **usage(events), **read_evidence(row["task"], events),
                   **assess(row["task"], history, answer(events), row["status"]))


def summary(rows):
    counts = Counter(r["passed"] for r in rows)
    result = dict(n=len(rows), passed=counts[True], failed=counts[False], unknown=counts[None],
                  alerts=dict(Counter(a for r in rows for a in r["alerts"])),
                  answers=dict(Counter(r["answer"] for r in rows)),
                  host_issues=dict(Counter(r["status"] for r in rows if r["status"] != "ok")))
    result["all_passed"] = counts[True] == len(rows)
    if all(r["status"] == "ok" and "input" in r for r in rows):
        result["cost_all_attempts"] = {k: sum(r[k] for r in rows)
                                       for k in ("ms", "steps", "calls", "errors", "input", "output")}
        if counts[True]:
            result["cost_per_verified_pass"] = {
                k: v / counts[True] for k, v in result["cost_all_attempts"].items()}
    return result


def paired(before, after):
    """Compare by fixed repetition index; no claim of shared model randomness."""
    counts = Counter()
    for a, b in zip(before, after, strict=True):
        if a["rep"] != b["rep"]:
            raise ValueError("different repeat indices")
        pair = (a["passed"], b["passed"])
        counts[{(True, True): "both", (False, False): "neither",
                (True, False): "lost", (False, True): "gained"}.get(pair, "unknown")] += 1
    return dict(counts)


def review_queue(rows):
    """Keep independent reasons; a gain on one case cannot cancel an alert."""
    queue = []
    for r in rows:
        reasons = list(r["alerts"])
        if r["status"] != "ok":
            reasons.append("host_issue")
        if r["passed"] is None:
            reasons.append("unknown")
        elif not r["passed"] and not reasons:
            reasons.append("miss")
        if r["answer"] == "unparsed" and r["last_line_done"] and r["committed"] != 1:
            reasons.append("inspect_claim")
        if r["committed"] == 1 and r["answer"] != "done":
            reasons.append("inspect_stored_answer")
        if reasons:
            queue.append(dict(model=r["model"], task=r["task"], rep=r["rep"], reasons=reasons))
    return queue


def review(root):
    pin = json.loads((root / "panel.json").read_text())
    data = list(trials(root, pin))
    models = pin["models"]
    groups = {}
    for row in data:
        groups.setdefault((row["model"], row["task"]), []).append(row)
    for rows in groups.values():
        rows.sort(key=lambda r: r["rep"])
    cases = {}
    for task in probe.inventory():
        base = task.rsplit(":", 1)[0] + ":base"
        arms = [groups[m, task] for m in models]
        case = dict(baseline=summary(arms[0]), candidate=summary(arms[1]),
                    migration=paired(*arms))
        if base != task:
            case["vs_base"] = [paired(groups[m, base], groups[m, task]) for m in models]
        if "-zh:" in task:
            english = task.replace("-zh:", "-en:")
            case["en_to_zh"] = [paired(groups[m, english], groups[m, task]) for m in models]
        cases[task] = case
    metadata = {k: v for k, v in pin.items() if k not in ("tools", "tasks")}
    metadata["catalog_sha256"] = sha256(json.dumps(pin["tools"], sort_keys=True).encode()).hexdigest()
    return dict(pin=metadata, review_queue=review_queue(data), cases=cases, trials=data)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("root", type=Path)
    args = parser.parse_args()
    try:
        print(json.dumps(review(args.root), indent=2))
    except (OSError, KeyError, ValueError, StopIteration) as error:
        parser.error(f"insufficient evidence: {error}")
