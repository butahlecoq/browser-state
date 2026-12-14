#!/usr/bin/env python3
"""Audit recorded state calls offline. Emit counts only, never raw page data."""
import argparse
from collections import Counter
from dataclasses import dataclass
import json
from pathlib import Path
import re


LOOKUPS = {"find", "entities", "expand", "read"}
ACTIONS = {"act", "act_batch", "interact"}
PAGES = {"navigate", "observe", "snapshot", "scroll", "wait", "eval"} | ACTIONS
LINE = re.compile(r'^#([0-9]+) e[0-9]+ r[0-9]+ (click|fill|select) ')


def number(value):
    if type(value) is int and value >= 0:
        return value
    if isinstance(value, str) and re.fullmatch("[0-9]+", value):
        return int(value)
    return None


def addresses(view):
    """Only explicit operations. Entity summaries and owner facts are not targets."""
    for action in view.get("actions", []):
        if isinstance(action, dict):
            yield action.get("id"), action.get("kind"), ()
    for line in view.get("surface", "").split("\n"):
        match = LINE.match(line)
        if match:
            yield match[1], match[2], ()
    for control in view.get("controls", []):
        yield control.get("action_id"), control.get("operation"), control.get("choices", [])
    for domain in view.get("select_arguments", {}).get("items", []):
        yield domain.get("action_id"), domain.get("operation"), domain["choices"]
    for group in view.get("control_groups", {}).get("groups", []):
        for target in group["targets"]:
            yield target["action_id"], target["operation"], ()


def evidence(name, result):
    if name not in PAGES | LOOKUPS:
        return {}
    view = result.get("next") if name in ACTIONS | {"wait", "eval"} else result
    if not isinstance(view, dict):
        return {}
    refs = {}
    for row in [view, *view.get("entities", []), *view.get("candidates", [])]:
        pin = number(row.get("state_id", view.get("state_id")))
        if pin is None:
            continue
        for action, kind, choices in addresses(row):
            key = (pin, number(action), kind)
            if key[1] is not None and kind in ("click", "fill", "select"):
                refs.setdefault(key, set()).update(
                    c["value"] for c in choices if isinstance(c.get("value"), str))
    return refs


@dataclass
class Call:
    step: str
    start: int
    end: int
    name: str
    args: dict
    failed: bool
    refs: dict
    result: dict | None


def calls(events):
    starts, seen = {}, set()
    for event in events:
        part = event.get("part", {})
        if event["type"] == "step_start":
            message = part["messageID"]
            if message in starts:
                raise ValueError("ambiguous step")
            starts[message] = event["timestamp"]
        if event["type"] not in ("tool", "tool_use"):
            continue
        state = part["state"]
        if state["status"] not in ("completed", "error"):
            continue
        if part["id"] in seen or not part["tool"].startswith("browser_state_state_"):
            raise ValueError("duplicate or foreign tool")
        seen.add(part["id"])
        message = part["messageID"]
        start = starts[message]
        end = state["time"]["end"]
        if not start <= state["time"]["start"] <= end <= event["timestamp"]:
            raise ValueError("inconsistent time")
        name = part["tool"].removeprefix("browser_state_state_")
        failed = state["status"] == "error"
        result = None
        if not failed and name in LOOKUPS | PAGES:
            try:
                result = json.loads(state["output"])
            except json.JSONDecodeError:
                pass  # Host truncation: do not read external files or salvage prefixes.
        yield Call(message, start, end, name, state["input"], failed,
                   evidence(name, result or {}), result)


def owner_option(result, key, value):
    """Weaker evidence: an option on the owner need not belong to this action."""
    for row in [result, *result.get("entities", []), *result.get("candidates", [])]:
        if number(row.get("state_id", result.get("state_id"))) != key[0]:
            continue
        if not any(number(a) == key[1] and kind == "select" for a, kind, _ in addresses(row)):
            continue
        fact = row.get("facts", {}).get("options", {})
        if fact.get("kind") == "options" and any(o.get("value") == value for o in fact["value"]):
            return True
    return False


def earlier_excerpt(call, prior):
    """Only compare positive, same-observation rendered evidence, never plan text."""
    query = call.args.get("query", "").strip().lower()
    pin = number(call.result.get("state_id"))
    if not query or pin is None:
        return False
    for p in prior:
        if p.name not in ACTIONS or not p.result:
            continue
        view = p.result.get("next") or {}
        changes = p.result.get("content_changes") or {}
        if (number(view.get("state_id")) == pin and changes.get("source") == "rendered-text"
                and number(view.get("observation_id")) is not None
                and number(view.get("observation_id")) == number(changes.get("to_observation_id"))
                and any(query in item["text"].lower() for item in changes["items"])):
            return True
    return False


def analyze(session):
    totals = Counter(calls=len(session))
    steps = {}
    for call in session:
        steps.setdefault(call.step, set()).add(call.name)
    useful_steps = set()
    for tools in steps.values():
        if tools <= LOOKUPS:
            totals["lookup_only"] += 1
        elif tools <= {"eval", "screenshot"}:
            totals["visual_or_eval_only"] += 1
        elif tools & ACTIONS:
            totals["with_action"] += 1
        else:
            totals["other"] += 1

    for call in session:
        totals[call.name] += 1
        totals["errors"] += int(call.failed)
        prior = [p for p in session if p.step != call.step and p.end < call.start]
        if call.name in LOOKUPS:
            totals["lookups"] += 1
            links = (call.result or {}).get("link_evidence")
            if links:
                # Count host receipts, never infer that the model used the paragraph.
                pin = number(links.get("state_id"))
                for item in links["items"]:
                    if (pin, number(item.get("action_id")), "click") not in call.refs:
                        raise ValueError("link evidence without a delivered same-state action")
                totals["link_responses"] += 1
                totals["link_items"] += len(links["items"])
                totals["link_bytes"] += len(json.dumps(
                    links, ensure_ascii=False, separators=(",", ":")).encode())
            if call.result and number(call.result.get("matched")) == 0:
                totals["zero_matches"] += 1
                totals["prior_excerpt"] += int(earlier_excerpt(call, prior))
            if call.failed:
                totals["failed_read"] += 1
            elif call.result is None:
                totals["opaque_read"] += 1
            elif "expect" in call.args:
                totals["predicate_read"] += 1
            elif not call.refs:
                totals["no_address"] += 1
            elif all(any(k in p.refs for p in prior) for k in call.refs):
                totals["known_addresses"] += 1
            else:
                totals["new_address"] += 1
            if (call.result and number(call.args.get("state_id")) is not None
                    and "expect" not in call.args and any(
                        p.name == call.name and p.args == call.args and p.result == call.result
                        for p in prior)):
                totals["exact_repeat"] += 1
        if call.name not in ACTIONS:
            continue
        if call.result:
            for response in call.result.get("items", [call.result]):
                if response.get("dispatch") == "acknowledged":
                    totals["ack"] += 1
                    totals["value_returned"] += int(response.get("observed_value") is not None)
                    totals["inconclusive"] += int(response.get("effect") == "inconclusive")
        for item in call.args.get("items", [call.args]):
            totals["items"] += 1
            key = number(call.args.get("state_id")), number(item.get("action_id"))
            matches = [(p, k) for p in prior for k in p.refs if k[:2] == key]
            kinds = {k[2] for _, k in matches}
            if len(kinds) > 1:
                totals["conflict"] += 1
            elif any(p.name in PAGES for p, _ in matches):
                totals["page"] += 1
            elif matches:
                totals["lookup"] += 1
                first = min((p for p, _ in matches), key=lambda p: p.end)
                if steps[first.step] <= LOOKUPS:
                    useful_steps.add(first.step)
            else:
                totals["unseen"] += 1
            if item.get("operation") == "select":
                totals["selects"] += 1
                value = item.get("value")
                if kinds != {"select"} or not isinstance(value, str):
                    continue
                if any(value in p.refs[k] for p, k in matches):
                    totals["choice"] += 1
                    if any(p.name in PAGES and value in p.refs[k] for p, k in matches):
                        totals["page_choice"] += 1
                elif any(p.name in LOOKUPS and owner_option(p.result, key, value)
                         for p, _ in matches):
                    totals["owner_option"] += 1
    totals["first_lookup_steps"] = len(useful_steps)
    return totals


def audit(root, details=False, prefix=""):
    totals = Counter()
    for row in json.loads((root / "summary.json").read_text()):
        if row["arm"] != "state" or not row["task"].startswith(prefix):
            continue
        result = row["result"]
        with Path(result["raw"]).open() as stream:
            session = list(calls(json.loads(line) for line in stream if line.strip()))
        if len(session) != len(result["tools"]):
            raise ValueError("incomplete tool log")
        counts = analyze(session)
        counts.update(sessions=1, steps=result["steps"])
        totals.update(counts)
        if details:
            print(row["task"], json.dumps(counts, sort_keys=True))
    if not totals:
        raise ValueError("no matching sessions")
    print(root.name, prefix, json.dumps(totals, sort_keys=True))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("roots", nargs="+", type=Path)
    parser.add_argument("--details", action="store_true")
    parser.add_argument("--prefix", default="", help="inventory subset, e.g. LF or HF")
    args = parser.parse_args()
    for directory in args.roots:
        audit(directory, args.details, args.prefix)
