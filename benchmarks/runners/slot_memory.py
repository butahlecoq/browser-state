"""Offline only: how much history can a single retained page view save?"""
import argparse
from collections import Counter, defaultdict
import csv
import hashlib
import json
from pathlib import Path

from context_cost import FROZEN, REUSABLE, VIEWS, encoded, measure


def canonical(value):
    return json.dumps(value, sort_keys=True, ensure_ascii=False, separators=(",", ":"),
                      allow_nan=False).encode()


def digest(view):
    return hashlib.sha256(canonical(view)).hexdigest()


def table(value, decode=False):
    """Factor equal key sets only. Reserve the tag throughout the source tree."""
    if isinstance(value, dict):
        if decode and "_rows" in value:
            keys, *rows = value["_rows"]
            return [dict(zip(keys, table(row, True), strict=True)) for row in rows]
        return {k: table(v, decode) for k, v in value.items()}
    if not isinstance(value, list):
        return value
    items = [table(item, decode) for item in value]
    if decode or len(items) < 2 or not isinstance(items[0], dict) or "_rows" in items[0]:
        return items
    keys = list(items[0])
    if not all(isinstance(item, dict) and item.keys() == items[0].keys() for item in items):
        return items
    rows = [[item[k] for k in keys] for item in items]
    candidate = {"_rows": [keys, *rows]}
    return candidate if encoded(candidate) < encoded(items) else items


def table_savings(body):
    if b'"_rows":' in canonical(body):
        return 0
    packet = table(body)
    if canonical(table(json.loads(canonical(packet)), True)) != canonical(body):
        raise ValueError("table round trip failed")
    return encoded(body) - encoded(packet)


def splice(old, new):
    """Keep disjoint equal ends, replace the middle. Never match by entity ID."""
    a, b = [list(map(canonical, rows)) for rows in (old, new)]
    limit = min(len(a), len(b))
    left = right = 0
    while left < limit and a[left] == b[left]:
        left += 1
    while right < limit - left and a[-1 - right] == b[-1 - right]:
        right += 1
    return [left, right, new[left:len(new) - right]]


def pack(old, view, runs):
    """Return a smaller packet or the original checkpoint, never both."""
    if old is None:
        return view
    packet, edits = view.copy(), {}
    for key in REUSABLE:
        if key not in old or key not in view:
            continue
        a, b = old[key], view[key]
        if canonical(a) == canonical(b):
            edits[key] = None
        elif runs and isinstance(a, list) and isinstance(b, list):
            edit = splice(a, b)
            if encoded(edit) < encoded(b):
                edits[key] = edit
        if key in edits:
            del packet[key]
    if not edits:
        return view
    packet["_copy"] = [digest(old), edits]
    return packet if encoded(packet) < encoded(view) else view


def unpack(old, packet):
    """Decode trusted local packets. A cache miss requires the stored checkpoint."""
    view = packet.copy()
    base, edits = view.pop("_copy")
    if old is None or digest(old) != base:
        raise ValueError("missing or different base")
    for key, edit in edits.items():
        if key in view or key not in REUSABLE or key not in old:
            raise ValueError("invalid copied field")
        if edit is None:
            view[key] = old[key]
        else:
            left, right, middle = edit
            rows = old[key]
            if min(left, right) < 0 or left + right > len(rows):
                raise ValueError("overlapping runs")
            view[key] = rows[:left] + middle + rows[len(rows) - right:]
    return view


def session(events):
    """Measure later-step exposure, assuming the entire transcript is kept."""
    baseline, _ = measure(events, "state")
    counts = Counter(steps=baseline["steps"], exposure=baseline["exposure"],
                     text=baseline["bytes"], sessions=1)
    remaining = baseline["steps"]
    prior = None
    removable = 0
    for event in events:
        if event["type"] == "step_start":
            remaining -= 1
        if event["type"] not in ("tool_use", "tool"):
            continue
        part = event["part"]
        name = part["tool"].removeprefix("browser_state_state_")
        state = part["state"]
        if state["status"] != "completed" or state["metadata"]["metadata"]["truncated"]:
            prior = None
            continue
        try:
            body = json.loads(state["output"])
        except json.JSONDecodeError:
            if name in VIEWS:
                raise
            continue
        if encoded(body) != len(state["output"].encode()):
            raise ValueError("different serialization size")
        local = table_savings(body)
        counts["tables"] += local * remaining
        counts["combined"] += local * remaining
        if name not in VIEWS:
            continue
        view = body.get("next", body)
        if not view or not {"state_id", "observation_id"} <= view.keys():
            prior = None
            continue
        if "_copy" in view or "reuse" in view or b'"_rows":' in canonical(body):
            raise ValueError("expected an unencoded checkpoint")
        # Lossy control: when a newer view arrives, remove only the preceding
        # page payload from future prompts. Keep pins and outer action receipts.
        counts["latest_only"] += removable * remaining
        removable = encoded(view) - encoded({k: view[k] for k in ("state_id", "observation_id")})
        pin = state["input"].get("state_id")
        if name == "navigate" or prior is None or type(pin) is not int or pin != prior["state_id"]:
            prior = None
        counts["views"] += 1
        counts["view_exposure"] += encoded(view) * remaining
        for mode in ("fields", "runs"):
            packet = pack(prior, view, mode == "runs")
            if packet is view:
                continue
            rebuilt = unpack(prior, json.loads(canonical(packet)))
            if canonical(rebuilt) != canonical(view):
                raise ValueError("inexact reconstruction")
            saved = encoded(view) - encoded(packet)
            counts[mode + "_hits"] += 1
            counts[mode + "_bytes"] += saved
            counts[mode] += saved * remaining
            if mode == "runs":
                short = dict(body, next=packet) if "next" in body else packet
                extra = max(0, saved + table_savings(short) - local)
                counts["combined"] += extra * remaining
                for interval in (2, 4):
                    if (counts["views"] - 1) % interval:
                        counts[f"reset{interval}"] += saved * remaining
        prior = view
    return counts


def audit(root):
    groups = defaultdict(Counter)
    with FROZEN.open() as stream:
        for row in csv.DictReader(stream):
            if row["arm"] != "state" or row["verdict"] == "unavailable":
                continue
            suite, task = row["suite"], row["task"]
            path = root / suite / f"{task}-state.events.jsonl"
            with path.open(encoding="utf-8") as log:
                counts = session([json.loads(line) for line in log if line.strip()])
            if counts["steps"] != int(row["steps"]):
                raise ValueError("step count differs from frozen inventory")
            group = task[:2] if suite == "live-feedback-combined-v3" else suite
            groups[group].update(counts)
    return groups


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("root", type=Path)
    for group, counts in audit(parser.parse_args().root).items():
        print(group, json.dumps(counts, sort_keys=True))
