"""Matched browser catalog interventions. No changes to the product registry."""
import argparse
from concurrent.futures import ThreadPoolExecutor
import json
from pathlib import Path
import random
import re
import tempfile

from name_probe import OPEN, full_catalog, launch


KEYS = """navigate tabs snapshot observe screenshot interact scroll expand find
entities plan read act eval wait act_batch""".split()
EXPLICIT = """load_page manage_tabs full_structure action_sample viewport_png
hover_drag_upload scroll_view search_actions find_candidates search_entities
checklist read_facts apply_action run_script await_condition apply_sequence""".split()
FAMILIAR = """goto tabs snapshot overview screenshot interact scroll expand find
query plan read click evaluate wait_for batch""".split()
ARMS = ("native", "reverse", "explicit", "opaque", "familiar", "swap", "contrast", "small")
ISOLATE = {
    "neutral": ("t41", "t72"),
    "full_observe": ("observe", "t72"),
    "full_snapshot": ("snapshot", "t72"),
    "sample_observe": ("t41", "observe"),
    "sample_snapshot": ("t41", "snapshot"),
}
TASKS = {
    **OPEN,
    "read": "Return the stored facts for entity 17 in state 42 without touching the live page.",
    "edit": "Replace the contents of the text field (action 7, state 42) with Maple.",
}
CONTRAST = {
    "snapshot": "Full structure, not pixels or a short sample. ",
    "observe": "Short structural sample, not the full inventory. ",
    "find": "Search the stored index, not the live page. ",
    "act": "Single action: click, replace text, select, type or press. ",
}
EXAMPLES = {
    "entities": 'A state_id alone is invalid. Examples: {"state_id":8,"region":3} or '
                '{"state_id":8,"query":"blue"}. ',
    "read": 'Example predicate: {"state_id":8,"expect":{"op":"exists","text":"blue"}}. ',
    "act": 'Example expect: {"op":"equals","entity":12,"field":"value","value":"blue"}. '
           'Entity ID is not the action ID. To check for text use {"op":"exists","text":"blue"}. ',
    "wait": 'Example expect: {"op":"exists","text":"blue"}. ',
}


def variant(original, arm):
    names = ["state_" + k for k in KEYS]
    if [t["name"] for t in original] != names or arm not in (*ARMS, *ISOLATE, "examples"):
        raise ValueError("unexpected registry or intervention")
    labels = KEYS.copy()
    if arm == "explicit":
        labels = EXPLICIT
    elif arm == "familiar":
        labels = FAMILIAR
    elif arm == "opaque":
        labels = [f"t{i:02}" for i in random.Random(94).sample(range(16), 16)]
    elif arm == "swap":
        labels[2], labels[3] = labels[3], labels[2]
    elif arm in ISOLATE:
        labels[2:4] = ISOLATE[arm]
    aliases = dict(zip(names, ["state_" + label for label in labels], strict=True))
    if arm == "small":
        for key in ("tabs", "screenshot", "interact", "scroll", "plan", "eval", "act_batch", "snapshot"):
            del aliases["state_" + key]
    pattern = re.compile(r"\bstate_[a-z_]+\b")

    def rename(value):
        if isinstance(value, dict):
            return {k: rename(v) if k == "description" or not isinstance(v, str) else v
                    for k, v in value.items()}
        if isinstance(value, list):
            return [rename(v) if not isinstance(v, str) else v for v in value]
        if isinstance(value, str):
            return pattern.sub(lambda m: aliases.get(m[0], m[0]), value)
        return value

    tools = []
    for tool in original:
        key = tool["name"]
        if key in aliases:
            row = dict(rename(tool), name=aliases[key])
            if arm == "contrast":
                row["description"] = CONTRAST.get(key[6:], "") + row["description"]
            if arm == "examples":
                row["description"] = EXAMPLES.get(key[6:], "") + row["description"]
            tools.append(row)
    if arm == "reverse":
        tools.reverse()
    return tools, {v: k for k, v in aliases.items()}


def reconcile(folder, events, tools, back):
    listed = folder / "listed.json"
    if not listed.exists() or json.loads(listed.read_text()) != tools:
        return "unconfirmed_catalog", []
    sessions = {e["part"]["sessionID"] for e in events if e["type"] == "step_start"}
    calls = folder / "calls.jsonl"
    receipts = [json.loads(s) for s in calls.read_text().splitlines()] if calls.exists() else []
    if len(sessions) != 1 or any(
        r["name"] not in back or r.get("_meta", {}).get("ai.opencode/sessionID") not in sessions
        for r in receipts
    ):
        return "foreign_receipt", []
    host = [e["part"] for e in events if e["type"] == "tool_use"]
    if any(p.get("sessionID") not in sessions for p in host) or (
        sorted(p["tool"] for p in host) != sorted("browser_" + r["name"] for r in receipts)
    ):
        return "host_mismatch", []
    return "ok", [(back[r["name"]][6:], r.get("arguments", {})) for r in receipts]


def route(folder, model, tools, back, task):
    prompt = TASKS[task] + (" Вызови ровно один браузерный инструмент и остановись."
                            if task == "ru" else " Use exactly one browser tool now, then stop.")
    error, events = launch(folder, model, tools, prompt)
    status, calls = reconcile(folder, events, tools, back)
    if error or status != "ok" or len(calls) != 1:
        return dict(status=error or (status if status != "ok" else f"calls_{len(calls)}"))
    name, args = calls[0]
    result = dict(status="ok", choice=name)
    if task == "read":
        result["matches"] = name == "read" and args in (
            dict(state_id=42, entity_id=17), dict(state_id=42, entity_ids=[17]))
    if task == "edit":
        result["matches"] = name == "act" and args in (
            dict(state_id=42, action_id=7, value="Maple"),
            dict(state_id=42, action_id=7, value="Maple", operation="fill"))
    return result


def experiment(args, tasks, run, arms=ARMS):
    root = args.root.resolve()
    root.mkdir(mode=0o700)
    original = full_catalog(args.binary.resolve())
    cells = [(model, arm, task, rep) for model in args.models for arm in arms
             for task in tasks for rep in range(args.repeats)]
    random.Random(320).shuffle(cells)
    (root / "manifest.json").write_text(json.dumps(dict(cells=cells, tools=original)))

    def cell(key):
        model, arm, task, rep = key
        folder = Path(tempfile.mkdtemp(dir=root))
        tools, back = variant(original, arm)
        row = dict(model=model, arm=arm, task=task, rep=rep, folder=folder.name)
        (folder / "cell.json").write_text(json.dumps(row))
        return dict(row, **run(folder, model, tools, back, task))

    with ThreadPoolExecutor(max_workers=args.workers) as pool, (root / "rows.jsonl").open("x") as out:
        for row in pool.map(cell, cells):
            print(json.dumps(row), file=out, flush=True)
            print(row["model"], row["arm"], row["task"], row["status"], row.get("choice", ""), flush=True)


def common_parser(description):
    parser = argparse.ArgumentParser(description=description)
    parser.add_argument("binary", type=Path)
    parser.add_argument("root", type=Path)
    parser.add_argument("models", nargs="+")
    parser.add_argument("--workers", type=int, default=3)
    parser.add_argument("--repeats", type=int, default=1)
    return parser


def options(*, routing=False):
    parser = common_parser(__doc__)
    if routing:
        parser.add_argument("--isolate", action="store_true")
    else:
        parser.add_argument("--lazy", action="store_true")
        parser.add_argument("--examples", action="store_true")
    return parser.parse_args()


if __name__ == "__main__":
    args = options(routing=True)
    if args.isolate:
        experiment(args, OPEN, route, ISOLATE)
    else:
        experiment(args, TASKS, route)
