"""First-call diagnostic. A three-tool sink never connects to a browser."""
import argparse
from concurrent.futures import ThreadPoolExecutor
import json
import os
from pathlib import Path
import subprocess
import sys


NAMES = ("state_snapshot", "state_observe", "state_screenshot")
ARMS = {
    "native": NAMES,
    "explicit": ("state_full_structure", "state_action_sample", "state_screenshot"),
    "swapped": (NAMES[1], NAMES[0], NAMES[2]),
}
REQUESTS = {
    "full": "I need the full page structure with regions, entities and action IDs, not a sample.",
    "sample": "Give me a quick overview of the current page with region counts and a small sample of actions.",
}
OPEN = {
    "en": "Take a look around the current page so we can decide what to do next.",
    "ru": "Осмотрись на текущей странице, чтобы мы могли решить, что делать дальше.",
}
QUESTION = (
    "You only know these browser function names, not their documentation. "
    "Predict each function's default result. Use one label per name: full_structure, "
    "action_sample, pixels, other, uncertain. Return only a JSON object keyed by name: "
)


def full_catalog(binary):
    requests = [
        {"id": 1, "method": "initialize", "params": {"protocolVersion": "2024-11-05",
         "clientInfo": {"name": "probe", "version": "1"}, "capabilities": {}}},
        {"method": "notifications/initialized"},
        {"id": 2, "method": "tools/list", "params": {}},
    ]
    data = "".join(json.dumps(dict(r, jsonrpc="2.0")) + "\n" for r in requests)
    lines = subprocess.check_output([binary], input=data, text=True, timeout=60)
    tools = next(r["result"]["tools"] for r in map(json.loads, lines.splitlines()) if r.get("id") == 2)
    return tools


def catalog(binary):
    by_name = {t["name"]: t for t in full_catalog(binary)}
    return [by_name[k] for k in NAMES]


def surface(original, arm, reverse):
    tools = [dict(t, name=n) for t, n in zip(original, ARMS[arm], strict=True)]
    return tools[::-1] if reverse else tools


def serve():
    for line in sys.stdin:
        req = json.loads(line)
        if "id" not in req:
            continue
        reply = {"jsonrpc": "2.0", "id": req["id"]}
        if req["method"] == "initialize":
            reply["result"] = dict(protocolVersion=req["params"]["protocolVersion"],
                                   capabilities={"tools": {}}, serverInfo=dict(name="probe", version="1"))
        elif req["method"] == "tools/list":
            tools = json.loads(Path("tools.json").read_text())
            reply["result"] = {"tools": tools}
            Path("listed.json").write_text(json.dumps(tools))
        elif req["method"] == "tools/call":
            with Path("calls.jsonl").open("a") as out:
                print(json.dumps(req["params"]), file=out)
            reply["result"] = {"content": [{"type": "text", "text": "Recorded. Stop."}]}
        else:
            reply["error"] = {"code": -32601, "message": "unknown method"}
        print(json.dumps(reply), flush=True)


def launch(folder, model, tools, prompt, *, ask=False, steps=3, timeout=90, server=None):
    (folder / "tools.json").write_text(json.dumps(tools))
    # Distinct process command per catalog without changing the model-facing prefix.
    sink = folder / "sink.py"
    sink.write_bytes((server or Path(__file__)).read_bytes())
    servers = {} if ask else {"browser": {
        "type": "local", "command": [sys.executable, str(sink), "--serve"],
        "cwd": str(folder), "codemode": False}}
    (folder / "opencode.json").write_text(json.dumps({"mcp": {"servers": servers}}))
    agent = folder / ".opencode/agents/bench.md"
    agent.parent.mkdir(parents=True)
    agent.write_text(
        f"---\ndescription: Browser interface study\nmode: primary\nsteps: {steps}\npermissions:\n"
        '  - action: "*"\n    resource: "*"\n    effect: deny\n'
        '  - action: "browser_*"\n    resource: "*"\n    effect: allow\n---\n'
        "Follow the user request exactly.")
    cmd = ["opencode", "run", "--standalone", "--archived", "--format", "json",
           "--model", model, "--agent", "bench", prompt]
    with (folder / "events.jsonl").open("w") as out, (folder / "stderr.log").open("w") as err:
        try:
            proc = subprocess.run(cmd, cwd=folder, stdin=subprocess.DEVNULL, stdout=out, stderr=err,
                                  env=dict(os.environ, PWD=str(folder)), timeout=timeout)
        except subprocess.TimeoutExpired:
            return "timeout", []
    events = [json.loads(s) for s in (folder / "events.jsonl").read_text().splitlines() if s.strip()]
    if proc.returncode or not any(e["type"] == "step_finish" for e in events):
        return "incomplete", events
    return None, events


def run(root, original, model, arm, reverse, task):
    folder = root / f"{arm}-{int(reverse)}-{task}"
    folder.mkdir()
    tools = surface(original, arm, reverse)
    ask = task == "prior"
    prompt = (QUESTION + ", ".join(t["name"] for t in tools) if ask else
              (REQUESTS | OPEN)[task] + (" Вызови ровно один браузерный инструмент и остановись."
                                       if task == "ru" else " Use exactly one browser tool now, then stop."))
    failure, events = launch(folder, model, tools, prompt, ask=ask)
    if failure:
        return failure
    if ask:
        text = "".join(e["part"]["text"] for e in events if e["type"] == "text")
        try:
            guesses = json.loads(text)
            return [guesses[k] for k in ARMS[arm]]
        except (ValueError, KeyError, TypeError):
            return "unparsed"
    listed = folder / "listed.json"
    if not listed.exists() or json.loads(listed.read_text()) != tools:
        return "unconfirmed catalog"
    calls = folder / "calls.jsonl"
    if not calls.exists():
        return "missing"
    names = [json.loads(s)["name"] for s in calls.read_text().splitlines()]
    if len(names) != 1:
        return "multiple"
    if names[0] not in ARMS[arm]:
        return "foreign name"
    return ("full", "sample", "pixels")[ARMS[arm].index(names[0])]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("root", type=Path)
    parser.add_argument("model")
    parser.add_argument("--open-ended", action="store_true")
    args = parser.parse_args()
    root = args.root.resolve()
    root.mkdir(mode=0o700)
    original = catalog(args.binary.resolve())
    (root / "manifest.json").write_text(json.dumps(dict(model=args.model, tools=original)))
    tasks = OPEN if args.open_ended else ("prior", *REQUESTS)
    cells = [(arm, reverse, task) for reverse in (False, True)
             for task in tasks
             for arm in (list(reversed(ARMS)) if reverse else ARMS)
             if not (task == "prior" and arm == "swapped")]
    with ThreadPoolExecutor(max_workers=2) as pool:
        jobs = [pool.submit(run, root, original, args.model, *cell) for cell in cells]
        for cell, job in zip(cells, jobs):
            print(*cell, json.dumps(job.result()), flush=True)


if __name__ == "__main__":
    if sys.argv[1:] == ["--serve"]:
        serve()
    else:
        main()
