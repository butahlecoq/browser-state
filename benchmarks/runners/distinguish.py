#!/usr/bin/env python3
"""Offline evidence-cost experiment on delivered rows. Print aggregate counts only."""
import argparse
from collections import Counter
from fractions import Fraction
from itertools import combinations
import json
from pathlib import Path

from decision_exposure import calls


def size(value):
    return len(json.dumps(value, ensure_ascii=False, separators=(",", ":")).encode())


def mask(values):
    """Absence, clipping and unknown cannot witness a difference."""
    return sum(1 << i for i, (x, y) in enumerate(combinations(values, 2))
               if x is not None and y is not None and x != y)


def union(masks):
    result = 0
    for m in masks:
        result |= m
    return result


def choose(columns, costs):
    """Minimum added bytes for pair coverage vs weighted greedy."""
    missing = union(columns.values())
    greedy = set()
    while missing:
        options = [k for k in columns if columns[k] & missing]
        key = min(options, key=lambda k: (Fraction(costs[k], (columns[k] & missing).bit_count()), k))
        greedy.add(key)
        missing &= ~columns[key]
    best = greedy
    price = sum(costs[k] for k in best)
    useful = [k for k, bits in columns.items() if bits]
    if len(useful) > 18:
        raise ValueError("outside exhaustive search budget")
    required = union(columns.values())
    for n in range(1, len(useful) + 1):
        for subset in combinations(useful, n):
            cost = sum(costs[k] for k in subset)
            if cost < price and union(columns[k] for k in subset) == required:
                best, price = set(subset), cost
    return greedy, best


def pack(values):
    return {"constant": values[0]} if all(v == values[0] for v in values) else values


def unpack(view):
    rows = [dict(row, facts={}) for row in view["rows"]]
    for key, column in view["columns"].items():
        if isinstance(column, dict):
            column = [column["constant"]] * len(rows)
        for row, value in zip(rows, column, strict=True):
            if value is not None:
                row["facts"][key] = value
    return rows


def analyze(rows):
    """Always retain non-fact data. Compare costs only for this candidate array."""
    base = [{k: v for k, v in row.items() if k != "facts"} for row in rows]
    keys = sorted({k for row in rows for k in row["facts"]})
    clipped = [{t["name"] for t in row.get("truncated_facts", [])} for row in rows]
    fixed = union(mask([row.get(k) for row in rows]) for k in ("role", "label"))
    packed, optional = {}, {}
    for key in keys:
        values = [row["facts"].get(key) for row in rows]
        packed[key] = pack(values)
        # A partial column stays whole. Only its known scalar cells may
        # establish a difference, never a gap or a clipped value.
        known = [v if v and key not in cuts and v.get("kind") in ("text", "bool")
                 and v.get("value") is not None else None for v, cuts in zip(values, clipped)]
        if None in known:
            fixed |= mask(known)
        else:
            optional[key] = mask(known)
    optional = {k: bits & ~fixed for k, bits in optional.items()}
    costs = {k: size(packed[k]) - size(None) for k in optional}
    greedy, best = choose(optional, costs)
    if unpack({"rows": base, "columns": packed}) != rows:
        raise ValueError("column representation did not round-trip")

    def encoded(keep):
        # Null column = omitted. Null cell = absent fact. Unknown is typed.
        return size({"rows": base, "columns": {
            k: v if k not in optional or k in keep else None for k, v in packed.items()
        }})

    distinguishable = fixed | union(optional.values())
    # Counterexample to "all distinctions imply all answers": removing a
    # varying column can lose a value even if another field separates the pair.
    lost = [k for k in optional.keys() - best if isinstance(packed[k], list)]
    distinct = sum(any(v["value"] != r.get("label") for v, r in zip(packed[k], rows))
                   for k in lost)
    return Counter(samples=1, rows=len(rows), original=size(rows), lossless=encoded(optional),
                   greedy=encoded(greedy), minimum=encoded(best),
                   base_pairs=fixed.bit_count(), extra_pairs=distinguishable.bit_count() - fixed.bit_count(),
                   unresolved=len(rows) * (len(rows) - 1) // 2 - distinguishable.bit_count(),
                   dropped_columns=len(optional) - len(best),
                   dropped_varying=len(lost), varying_not_label=distinct,
                   exact_beats_greedy=int(encoded(best) < encoded(greedy)))


def audit(root):
    totals = Counter()
    for row in json.loads((root / "summary.json").read_text()):
        if row["arm"] != "state":
            continue
        with Path(row["result"]["raw"]).open() as stream:
            session = list(calls(json.loads(line) for line in stream if line.strip()))
        if len(session) != len(row["result"]["tools"]):
            raise ValueError("incomplete tool log")
        for call in session:
            if call.name not in ("entities", "find"):
                continue
            if call.result is None:
                totals["unavailable"] += 1
                continue
            rows = call.result["entities" if call.name == "entities" else "candidates"]
            if len(rows) > 1:
                totals.update(analyze(rows))
            else:
                totals["zero_or_one"] += 1
    return totals


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("roots", nargs="+", type=Path)
    for path in parser.parse_args().roots:
        print(path.name, json.dumps(audit(path), sort_keys=True))
