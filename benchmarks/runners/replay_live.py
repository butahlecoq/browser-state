#!/usr/bin/env python3
"""Operator-only native recording and zero-model replay, with independent page evidence."""
import argparse
import hashlib
import hmac
from collections import Counter
import json
import os
from pathlib import Path
import secrets
import shutil
import socket
import subprocess
import sys
import tempfile
import threading
import time

import live_feedback as live
import pass1


CLI = pass1.REPO / "packages/state-layer/native.mjs"
SUITE = pass1.REPO / "benchmarks/tasks/qa-zh-v1.json"
FROZEN = "cdb3db8d46320e56a4c8fafdb1615922ef97f0cfd37bcdd14d90930c2f8e207f"


def sha(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def observe_child(binary, digest):
    """Keep the original harness alive at stdin EOF until the operator reads the page."""
    if sha(binary) != digest:
        raise RuntimeError("changed harness")
    evidence = Path(os.environ["RETAINED_PAGE"])
    fields = json.loads(os.environ["EXTRACT_FIELDS"])
    child = subprocess.Popen([binary, *sys.argv[4:]], stdin=subprocess.PIPE)
    try:
        for line in sys.stdin.buffer:
            child.stdin.write(line)
            child.stdin.flush()
        # Linux managed Chromium process, never an arbitrary desktop target.
        children = Path(f"/proc/{child.pid}/task/{child.pid}/children").read_text().split()
        profiles = [Path(arg.split("=", 1)[1]) for pid in children
                    for arg in Path(f"/proc/{pid}/cmdline").read_text().replace("\0", " ").split()
                    if arg.startswith("--user-data-dir=")]
        profile, = profiles
        port = (profile / "DevToolsActivePort").read_text().splitlines()[0]
        endpoint = f"http://127.0.0.1:{port}"
        pages = [live.extract(endpoint, p["targetId"], {"fields": fields})
                 for p in pass1.pages(endpoint)]
        pass1.save(evidence, pages)
    except Exception as error:
        pass1.save(evidence.with_suffix(".error"), str(error))
    finally:
        child.stdin.close()
    return child.wait(timeout=30)


def bridge(path):
    """The host may terminate its MCP process. Keep the recorder outside that group."""
    with socket.socket(socket.AF_UNIX) as sock:
        sock.connect(path)

        def forward():
            for line in sys.stdin.buffer:
                sock.sendall(line)
            sock.shutdown(socket.SHUT_WR)

        threading.Thread(target=forward, daemon=True).start()
        for line in sock.makefile("rb"):
            reply = json.loads(line)
            if "tools" in reply.get("result", {}):
                pass1.save(Path(path).with_suffix(".catalog"), [
                    tool["name"] for tool in reply["result"]["tools"]])
            sys.stdout.buffer.write(line)
            sys.stdout.buffer.flush()


def values(obj):
    if isinstance(obj, str):
        yield obj
    elif isinstance(obj, (dict, list)):
        for item in obj.values() if isinstance(obj, dict) else obj:
            yield from values(item)


def verify_calls(agent_calls, calls, key, session):
    """Host completion events can arrive out of wire order. Never reorder the trace."""
    def redact(value):
        if isinstance(value, str):
            data = json.dumps(["input", session, value], ensure_ascii=False, separators=(",", ":"))
            return "«secret:" + hmac.digest(bytes.fromhex(key), data.encode(), "sha256").hex() + "»"
        if isinstance(value, dict):
            return {k: redact(v) for k, v in value.items()}
        if isinstance(value, list):
            return [redact(v) for v in value]
        return value

    def pair(name, args):
        return name, json.dumps(args, sort_keys=True)

    if Counter(p["tool"] for p in agent_calls) != Counter("browser_state_" + c["tool"] for c in calls):
        raise RuntimeError("agent tools differ from recorded calls")
    supplied = Counter(pair(p["tool"], redact(p["state"]["input"])) for p in agent_calls)
    recorded = Counter(pair("browser_state_" + c["tool"], c["args"]) for c in calls if not c["error"])
    if recorded - supplied:
        raise RuntimeError("recorded arguments differ from agent inputs")
    return [p["tool"] for p in agent_calls] == ["browser_state_" + c["tool"] for c in calls]


def admitted(endpoint, task):
    admission = live.admit_task(task)
    page = live.probe(endpoint, admission)
    return live.probe_ready(admission, page) and bool(
        live.root_probe(endpoint, task).get("values", {}).get("body"))


def record(directory, env, model, task, args, catalog_mode):
    work = directory / "work"
    agent_env = pass1.workspace(work, "state", model, 60, "", directory.parent / "binary")
    del agent_env["BROWSER_STATE_CDP_URL"]
    pass1.save(directory / "catalog.json", pass1.catalog_check(work, agent_env, "state"))
    with tempfile.TemporaryDirectory() as tmp, socket.socket(socket.AF_UNIX) as listener:
        path = str(Path(tmp) / "mcp")
        listener.bind(path)
        listener.listen(1)
        listener.settimeout(60)
        config = json.loads((work / "opencode.json").read_text())
        config["mcp"]["servers"]["browser_state"]["command"] = [
            sys.executable, str(Path(__file__).resolve()), "bridge", path]
        pass1.save(work / "opencode.json", config)
        outcome = {}

        def serve():
            conn, _ = listener.accept()
            with conn:
                outcome["exit"] = subprocess.run(
                    ["node", str(CLI), catalog_mode, *args], env=env, stdin=conn,
                    stdout=conn, timeout=480, check=False).returncode

        server = threading.Thread(target=serve, daemon=True)
        server.start()
        result = pass1.execute(work, agent_env, model, live.agent_task(task), directory / "agent.json")
        pass1.save(directory / "agent.json", result)
        server.join(65)
        catalog = Path(path).with_suffix(".catalog")
        if catalog.exists():
            shutil.copyfile(catalog, directory / "actual-catalog.json")
        if outcome.get("exit") != 0:
            raise RuntimeError(f"recorder failure: {outcome}")
        if not catalog.exists():
            raise RuntimeError("no catalog delivered over agent connection")
        return result


def run_cell(directory, model, endpoint, task, mode, catalog_mode):
    directory.mkdir()
    if not admitted(endpoint, task):
        return {"admission": "invalid"}
    key = secrets.token_hex(32)
    (directory / "key").write_text(key)
    trace = directory / "trace.jsonl"
    args = [str(trace), str(directory.parent / "observer")]
    env = {k: v for k, v in os.environ.items()
           if not k.startswith(("BROWSER_STATE_", "STATE_TRACE_"))}
    env.update(STATE_TRACE_KEY=key, EXTRACT_FIELDS=json.dumps(task["fields"]),
               RETAINED_PAGE=str(directory / "original.json"))
    result = record(directory, env, model, task, args, catalog_mode)
    original = json.loads((directory / "original.json").read_text())
    answer = live.parse_answer(result["texts"], task["expected"])
    after = live.probe(endpoint, live.admit_task(task))
    verdict = live.judge(task, answer, original, after,
                         result["exit"] == 0 and result["stop_reason"] is None)
    events = [json.loads(line) for line in trace.read_text().splitlines()]
    calls = [e for e in events if e["type"] == "call"]
    agent_calls = [e["part"] for e in map(json.loads, (directory / "agent.events.jsonl").read_text().splitlines())
                   if e["type"] in ("tool", "tool_use")]
    row = {"agent": verdict, "record_ms": result["wall_ms"], "calls": len(calls),
           "trace": events[-1]["status"], "original_page": any(
               live.same_origin(p["location"], task["source"]) and p["values"] == task["expected"]
               for p in original),
           "mode": mode, "exploratory": [c["seq"] for c in calls if c.get("exploratory")],
           "unsupported": [[c["seq"], c["tool"], c.get("blocked") or c["error"]]
                           for c in calls if not c.get("intent")]}
    row["same_event_order"] = verify_calls(agent_calls, calls, key, events[0]["session"])
    if not live.probe_ready(live.admit_task(task), after) or not admitted(endpoint, task):
        return {**row, "replay_admission": "invalid"}
    # Bind only the agent's own arguments, never the oracle or page output.
    strings = {s for p in agent_calls for s in values(p["state"]["input"])}
    env.update(STATE_TRACE_INPUTS=json.dumps(sorted(strings)),
               RETAINED_PAGE=str(directory / "replayed.json"))
    start = time.monotonic()
    replay = subprocess.run(["node", str(CLI), mode, *args], env=env,
                            capture_output=True, text=True, timeout=420, check=False)
    row.update(replay_ms=round((time.monotonic() - start) * 1000), replay_exit=replay.returncode,
               replay=json.loads(replay.stdout) if replay.stdout else {"blocked": replay.stderr.strip()})
    if (directory / "replayed.json").exists():
        pages = json.loads((directory / "replayed.json").read_text())
        row["replay_page"] = any(live.same_origin(p["location"], task["source"]) and
                                 p["values"] == task["expected"] for p in pages)
    row["source_after"] = admitted(endpoint, task)
    return row


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--mode", choices=["semantic", "workflow"], default="semantic")
    parser.add_argument("--catalog", choices=["record", "record-workflow"], default="record")
    parser.add_argument("--model", default="opencode-go/deepseek-v4.1-flash")
    parser.add_argument("--endpoint", default="http://127.0.0.1:9223")
    args = parser.parse_args()
    os.umask(0o077)
    root = args.out.resolve()
    root.mkdir()
    if sha(SUITE) != FROZEN:
        raise RuntimeError("suite changed")
    binary = root / "binary"
    shutil.copy2(pass1.REPO / "target/debug/state-harness", binary)
    observer = root / "observer"
    observer.write_text(f"#!{sys.executable}\nimport os,sys\n"
                        f"os.execv(sys.executable,[sys.executable,{str(Path(__file__).resolve())!r},"
                        f"'observe',{str(binary)!r},{sha(binary)!r},*sys.argv[1:]])\n")
    observer.chmod(0o700)
    pass1.save(root / "manifest.json", {"suite": FROZEN, "model": args.model, "binary": sha(binary),
                                        "catalog": args.catalog, "mode": args.mode,
                                        "observer": sha(observer), "runner": sha(Path(__file__)),
                                        "cli": sha(CLI), "revision": subprocess.check_output(
                                            ["git", "rev-parse", "HEAD"], text=True).strip()})
    rows = {}
    for task in json.loads(SUITE.read_text())["tasks"]:
        name = task["id"]
        print("START", name, flush=True)
        rows[name] = run_cell(root / name, args.model, args.endpoint, task, args.mode, args.catalog)
        pass1.save(root / "summary.json", rows)
        print(name, rows[name], flush=True)


if __name__ == "__main__":
    if sys.argv[1:2] == ["observe"]:
        sys.exit(observe_child(Path(sys.argv[2]), sys.argv[3]))
    if sys.argv[1:2] == ["bridge"]:
        sys.exit(bridge(sys.argv[2]))
    main()
