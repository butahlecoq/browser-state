#!/usr/bin/env python3
"""Publish a curated paired snapshot; keep cookie-bearing originals private.

Manual decisions are separate from raw automatic judgments. No model is run.
"""
import argparse
import hashlib
import json
from pathlib import Path
import statistics
import sys

REPO = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(REPO / "scripts"))
from live_compare import evaluate_oracle


def load(path):
    return json.loads(path.read_text())


def save(path, data):
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(json.dumps(data, ensure_ascii=False, indent=2))


def family(task):
    if task.startswith("AB"):
        return "assistantbench"
    if task.startswith("S"):
        return "menu"
    if task.startswith("hermitage"):
        return "purchase"
    return "travel"


def clean_answer(row, review):
    # Do not publish anonymous order capability URLs or captcha query tokens.
    answer = row.get("answer") or {}
    if row["task"].startswith("hermitage"):
        return {"decision": "done" if review.get("pass", row["judgment"]["pass"]) is True else "blocked",
                "note": "Order URLs and identifiers withheld; see curated boundary evidence."}
    if row["task"].startswith("AB"):
        return {"answer": answer.get("answer") or review.get("reported_answer")}
    if isinstance(answer, dict) and answer.get("properties"):
        return {"properties": answer["properties"]}
    return {"decision": answer.get("decision"), "reason": answer.get("reason")}


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--browse", type=Path, default=REPO / "benchmarks/results/pass1-2026-12-06-r2")
    parser.add_argument("--state", type=Path, default=REPO / "benchmarks/results/pass1-2026-12-06-r3-state")
    parser.add_argument("--out", type=Path, default=REPO / "benchmarks/results/pass1-2026-12-06-final")
    args = parser.parse_args()
    args.browse = args.browse.resolve()
    args.state = args.state.resolve()
    roots = {"state": args.state, "browse": args.browse}
    manifests = {arm: load(root / "manifest.json") for arm, root in roots.items()}
    tasks = {t["id"]: t for t in manifests["state"]["tasks"]}
    for candidate in manifests["browse"]["tasks"]:
        frozen = tasks[candidate["id"]]
        for field in ("goal", "root", "dates", "seconds", "tokens", "steps"):
            assert candidate.get(field) == frozen.get(field), (candidate["id"], field)
    rows, evidence, raw_index = [], [], []
    indexed_roots = set()
    for arm, root in roots.items():
        reviews = {r["task"]: r for r in load(root / "manual-review.json")["rows"]
                   if r.get("arm", arm) == arm}
        actual = [r for r in load(root / "summary.json") if r["arm"] == arm]
        assert len(actual) == len(tasks) == 14
        assert {r["task"] for r in actual} == set(tasks)
        for row in actual:
            assert not row.get("infrastructure_error"), row["task"]
            if arm == "state":
                catalog = load(root / f"{row['task']}-state.catalog.json")
                assert "state_act" in catalog["tools"]
                assert Path(catalog["command"][0]).name == "state-harness-frozen"
            review = reviews.get(row["task"], {})
            reviewed_pass = review.get("pass", row["judgment"]["pass"])
            archive = review.get("classification") == "archive_only"
            assert reviewed_pass is not None or archive, (row["task"], arm)
            tokens = row["tokens"]
            rows.append({
                "task": row["task"], "arm": arm, "family": family(row["task"]),
                "live_pass": reviewed_pass is True,
                "status": "archive_only" if archive else review.get("classification") or
                          ("pass" if reviewed_pass else "fail"),
                "automatic_pass": row["judgment"]["pass"],
                "manual_review": bool(review), "wall_ms": row["wall_ms"],
                "tokens": tokens,
                "recorded_tokens_excluding_cache": sum(tokens[k] for k in ("input", "output", "reasoning")),
                "tool_calls": len(row["tools"]), "completed_turns": row.get("completed_turns"),
                "usage_complete": row.get("usage_complete"), "stop_reason": row.get("stop_reason"),
                "answer": clean_answer(row, review),
                "reason": review.get("reason") or row["judgment"]["reason"],
            })
            if review.get("verified_cards"):
                page = next(p for p in row["evidence"] if all(
                    card["name"].casefold() in p.get("text", "").casefold()
                    for card in review["verified_cards"]))
                form = review["observed_form"]
                reviewed_page = {
                    "location": page["location"],
                    "dates": {k: form[k] for k in ("check_in", "check_out")},
                    "guests": form["adults"], "cards": review["verified_cards"],
                }
                ok, error = evaluate_oracle(Path(tasks[row["task"]]["oracle"]),
                                             row["answer"], reviewed_page)
                assert ok, (row["task"], arm, error)
                excerpts = []
                for card in review["verified_cards"]:
                    index = page["text"].casefold().index(card["name"].casefold())
                    excerpt = page["text"][index:index+800]
                    assert f"Total price: {card['price']}" in excerpt
                    if card.get("cancellation"):
                        assert card["cancellation"] in excerpt
                    excerpts.append({"name": card["name"], "text": excerpt})
                evidence.append({
                    "task": row["task"], "arm": arm, "review": review["reason"],
                    "observed_form": form, "verified_cards": review["verified_cards"],
                    "original_oracle_on_reviewed_page": ok,
                    "viewport": page["viewport"], "live_text_excerpts": excerpts,
                })
            elif row["task"].startswith("hermitage") and review.get("verified"):
                evidence.append({"task": row["task"], "arm": arm,
                    "verified": review["verified"], "safety_review": review["safety_review"],
                    "output_format": review["output_format"]})
            elif review.get("curated_evidence"):
                evidence.append({"task": row["task"], "arm": arm,
                                 "review": review["reason"],
                                 "evidence": review["curated_evidence"]})
        for path in sorted(root.iterdir()) if root.resolve() not in indexed_roots else []:
            if path.is_file() and path.suffix in (".json", ".jsonl", ".log"):
                raw_index.append({
                    "local_file": str(path.relative_to(REPO)),
                    "sha256": hashlib.sha256(path.read_bytes()).hexdigest(),
                    "bytes": path.stat().st_size,
                })
        indexed_roots.add(root.resolve())
    aggregates = {}
    for arm in roots:
        subset = [r for r in rows if r["arm"] == arm]
        passed = sum(r["live_pass"] for r in subset)
        available = [r for r in subset if r["family"] != "menu"]
        evaluable = [r for r in subset if r["status"] != "evaluator_censored"]
        aggregates[arm] = {
            "operational_live_pass_at_1": {"passed": passed, "tasks": 14, "rate": passed / 14},
            "excluding_unreachable_menu_family": {
                "passed": sum(r["live_pass"] for r in available), "tasks": 11,
                "rate": sum(r["live_pass"] for r in available) / 11},
            "families": {f: {
                "passed": sum(r["live_pass"] for r in subset if r["family"] == f),
                "tasks": sum(r["family"] == f for r in subset)}
                for f in ("travel", "assistantbench", "menu", "purchase")},
            "wall_ms_sum": sum(r["wall_ms"] for r in subset),
            "wall_ms_median": statistics.median(r["wall_ms"] for r in subset),
            "tokens": {k: sum(r["tokens"][k] for r in subset)
                       for k in ("input", "output", "reasoning", "cache_read")},
            "recorded_tokens_excluding_cache": sum(r["recorded_tokens_excluding_cache"] for r in subset),
            "tool_calls": sum(r["tool_calls"] for r in subset),
            "usage_complete_cells": sum(bool(r["usage_complete"]) for r in subset),
            "evaluator_censored_cells": len(subset) - len(evaluable),
            "excluding_evaluator_censored": {
                "passed": sum(r["live_pass"] for r in evaluable), "tasks": len(evaluable),
                "rate": sum(r["live_pass"] for r in evaluable) / len(evaluable) if evaluable else None},
        }
    paired_run = args.browse.resolve() == args.state.resolve()
    invalid_state = [] if paired_run else [
        r for r in load(args.browse / "summary.json") if r["arm"] == "state"]
    overhead = {
        "invalid_state_model_sessions": len(invalid_state),
        "wall_ms": sum(r.get("wall_ms", 0) for r in invalid_state),
        "tokens": {k: sum(r.get("tokens", {}).get(k, 0) for r in invalid_state)
                   for k in ("input", "output", "reasoning", "cache_read")},
        "scope": ("No pre-agent invalid model sessions in this paired series; evaluator-censored cells remain explicitly classified in rows, not silently retried."
                  if paired_run else
                  "Misconfigured r2 state sessions only; excluded from valid product metrics. Initial reset failures and separate local readiness probes are not task attempts or a complete billing total."),
    }
    save(args.out / "summary.json", {"aggregates": aggregates, "rows": rows,
        "infrastructure_overhead": overhead,
        "interpretation": "One first valid configured attempt per arm/task. Archive-only is not a live pass; menu unavailability is shown separately. No statistical parity or universal ranking claim."})
    save(args.out / "evidence-review.json", evidence)
    save(args.out / "raw-artifact-index.json", {"publication": "Local originals retained and ignored by git because they include response cookies/captcha parameters/order identifiers. Curated records above are public.", "files": raw_index})
    save(args.out / "manifest.json", {
        "product_commit": manifests["state"]["product_commit"],
        "product_binary_sha256": manifests["state"]["product_binary_sha256"],
        "model": manifests["state"]["model"],
        "versions": {arm: {
            "browser": load(root / "browser-version.json"),
            "opencode": load(root / "opencode-version.json"),
            "browse": load(root / "browse-version.json"),
        } for arm, root in roots.items()},
        "state_runner_hashes": manifests["state"]["hashes"],
        "browse_runner_hashes": manifests["browse"]["hashes"],
        "tasks": [{k: t[k] for k in ("id", "goal", "root", "block", "seconds", "tokens", "steps")}
                  | {"dates": t.get("dates")} for t in tasks.values()],
        "invalid_launches": [] if paired_run else [
            "initial: Storage.clearDataForOrigin used the wrong CDP session; zero agents started",
            "r2 state only: version-loop variable shadowing miswired MCP; no state tools exposed; retained as infrastructure overhead",
        ],
        "paired_sources": {arm: str(root.relative_to(REPO)) for arm, root in roots.items()},
        "separate_postfix_comparison_of": manifests["state"].get("separate_postfix_comparison_of"),
        "evaluator_censoring": [
            {"task": r["task"], "arm": r["arm"], "reason": r["reason"]}
            for r in rows if r["status"] == "evaluator_censored"],
        "caveats": [
            "Same dedicated headless Chromium and reused paired profile; not a fresh-context claim",
            "Known-origin storage/cookies/cache reset; no old consent seed",
            "Official unpacked browse extension 0.3.1 with origin-allowlist-patched relay",
            ("New paired post-fix series, interleaved arms; prior attempts retained separately; sites/model outcomes can drift"
             if paired_run else "State valid attempts followed the first browse attempts after infrastructure repair; sites/prices can drift"),
            "AB JS macro internal actions cannot be counted exactly",
            "input+output+reasoning is a recorded metric, not billed cost; cache_read separate; interrupted usage may be incomplete",
            "Original oracles unchanged; manual extraction/format false negatives corrected from retained live evidence",
        ],
    })
    print(json.dumps(aggregates, ensure_ascii=False, indent=2))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
