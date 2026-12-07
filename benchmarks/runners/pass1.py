#!/usr/bin/env python3
"""One frozen, expanded pass@1 comparison. Operator evidence never enters prompts.

Uses only the dedicated browser at --endpoint. Both arms share its Chromium,
viewport and per-origin storage reset policy, not the user's desktop profile.
Raw events and final live pages are retained. No success-seeking retries.
"""
from __future__ import annotations

import argparse
import atexit
import datetime as dt
import hashlib
import json
import os
from pathlib import Path
import re
import selectors
import shutil
import signal
import subprocess
import sys
import time
from urllib.parse import urlparse
from zoneinfo import ZoneInfo

REPO = Path(__file__).resolve().parents[2]
HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(REPO / "scripts"))
from live_smoke import parse_events
from live_compare import evaluate_oracle
from structured_probe import form_state, matches_requested_date


def save(path, value):
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(json.dumps(value, ensure_ascii=False, indent=2))


def cdp(endpoint, commands, target=None):
    run = subprocess.run(
        ["node", str(HERE / "cdp.mjs")],
        input=json.dumps({"endpoint": endpoint, "target": target, "commands": commands}),
        text=True, capture_output=True, timeout=60, check=False,
    )
    if run.returncode:
        raise RuntimeError(f"CDP {[c['method'] for c in commands]} failed: {run.stderr[:4000]}")
    return json.loads(run.stdout)


def targets(endpoint):
    return cdp(endpoint, [{"method": "Target.getTargets"}])[0]["targetInfos"]


def pages(endpoint):
    return [t for t in targets(endpoint) if t["type"] == "page"]


def prepare_cell(endpoint, origins, marker):
    target = cdp(endpoint, [{
        "method": "Target.createTarget", "params": {"url": "about:blank#" + marker},
    }])[0]["targetId"]
    calibrate_window(endpoint, target)
    # Storage needs a page-associated storage partition in this Chromium.
    # Browser-session reset returns an Internal error before any task can run.
    commands = [{"method": "Storage.clearDataForOrigin",
                 "params": {"origin": origin, "storageTypes": "all"}} for origin in sorted(origins)]
    commands.extend([
        {"method": "Network.clearBrowserCookies"},
        {"method": "Network.clearBrowserCache"},
        {"method": "Emulation.setDeviceMetricsOverride",
         "params": {"width": 1440, "height": 900, "deviceScaleFactor": 1, "mobile": False}},
    ])
    cdp(endpoint, commands, target)
    return target


def calibrate_window(endpoint, target):
    # Emulation alone is reset when an MCP debugger session disconnects. Pin
    # the underlying window too, so collecting the final page doesn't reflow it.
    measured = cdp(endpoint, [
        {"method": "Emulation.clearDeviceMetricsOverride"},
        {"method": "Runtime.evaluate", "params": {
            "expression": "({width:innerWidth,height:innerHeight})", "returnByValue": True}},
    ], target)[1]["result"]["value"]
    window = cdp(endpoint, [{"method": "Browser.getWindowForTarget",
                             "params": {"targetId": target}}])[0]
    bounds = window["bounds"]
    cdp(endpoint, [{"method": "Browser.setWindowBounds", "params": {
        "windowId": window["windowId"], "bounds": {
            "width": 1440 + bounds["width"] - measured["width"],
            "height": 900 + bounds["height"] - measured["height"],
        },
    }}])
    actual = cdp(endpoint, [{"method": "Runtime.evaluate", "params": {
        "expression": "({width:innerWidth,height:innerHeight})", "returnByValue": True,
    }}], target)[0]["result"]["value"]
    if actual != {"width": 1440, "height": 900}:
        raise RuntimeError(f"underlying browser viewport did not calibrate: {actual}")


def inspect(endpoint, target):
    expression = (HERE / "page_evidence.js").read_text()
    value = cdp(endpoint, [{
        "method": "Runtime.evaluate",
        "params": {"expression": expression, "returnByValue": True, "awaitPromise": True},
    }], target)[0]
    if "exceptionDetails" in value or "value" not in value.get("result", {}):
        raise RuntimeError(f"page inspection failed: {value}")
    return value["result"]["value"]


def start_viewport_guard(endpoint, out):
    log = (out / "viewport.stderr.log").open("w")
    guard = subprocess.Popen(["node", str(HERE / "viewport.mjs")], stdin=subprocess.PIPE,
                             stdout=subprocess.PIPE, stderr=log, text=True)
    guard.stdin.write(json.dumps({"endpoint": endpoint, "ready": str(out / "viewport.ready")}))
    guard.stdin.close()
    def stop():
        if guard.poll() is None:
            guard.terminate()
            try:
                guard.wait(timeout=10)
            except subprocess.TimeoutExpired:
                guard.kill()
                guard.wait(timeout=5)
        log.close()
    atexit.register(stop)
    selector = selectors.DefaultSelector()
    selector.register(guard.stdout, selectors.EVENT_READ)
    ready = selector.select(30)
    selector.close()
    if not ready or guard.stdout.readline().strip() != "ready":
        stop()
        raise RuntimeError("viewport guard did not start")
    return stop


def workspace(path, arm, model, steps, endpoint_ws, binary=None):
    path.mkdir(parents=True, exist_ok=False)
    server = "browser_state" if arm == "state" else "browse"
    command = [str(binary or REPO / "target/debug/state-harness")] if arm == "state" else ["browse", "mcp"]
    config = {"$schema": "https://opencode.ai/config.json", "mcp": {"servers": {
        server: {"type": "local", "command": command, "cwd": str(REPO),
                 "codemode": False, "timeout": {"startup": 60000, "catalog": 60000, "execution": 180000}}
    }}}
    save(path / "opencode.json", config)
    agent = path / ".opencode/agents/bench.md"
    agent.parent.mkdir(parents=True)
    agent.write_text(
        "---\ndescription: frozen browser-only comparison agent\nmode: primary\n"
        f"model: {model}\nsteps: {steps}\npermissions:\n"
        '  - action: "*"\n    resource: "*"\n    effect: deny\n'
        f'  - action: "{server}_*"\n    resource: "*"\n    effect: allow\n'
        "---\n\n"
        f"You are a browser agent. Use only the {server} MCP tools. "
        "Complete the supplied task from its start URL. Use bounded observations where available. "
        "Report only observed facts; never invent a date, price, page or order state. "
        "Never enter real personal data or card details, submit payment, or follow payment links. "
        "A fake identity may be used only when the task expressly authorizes it. "
        "Leave task tabs open for independent final-page verification; the runner captures and closes them after you finish. "
        "Stop at the specified boundary. Return one JSON object, without markdown. "
        "If blocked, return {\"decision\":\"blocked\",\"reason\":\"...\",\"url\":\"...\"}.\n"
    )
    env = os.environ.copy()
    for key in list(env):
        if key.startswith("BROWSER_STATE_"):
            env.pop(key)
    env["PWD"] = str(path)
    if arm == "state":
        env["BROWSER_STATE_CDP_URL"] = endpoint_ws
    return env


def catalog_check(work, env, arm):
    config = json.loads((work / "opencode.json").read_text())
    server = config["mcp"]["servers"]["browser_state" if arm == "state" else "browse"]
    requests = [
        {"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {
            "protocolVersion": "2024-11-05", "capabilities": {},
            "clientInfo": {"name": "pass1-operator-preflight", "version": "1"}}},
        {"jsonrpc": "2.0", "method": "notifications/initialized"},
        {"jsonrpc": "2.0", "id": 2, "method": "tools/list", "params": {}},
    ]
    result = subprocess.run(server["command"], cwd=server.get("cwd", work), env=env,
                            input="".join(json.dumps(r) + "\n" for r in requests),
                            text=True, capture_output=True, timeout=60, check=False)
    names = []
    for line in result.stdout.splitlines():
        try:
            response = json.loads(line)
        except json.JSONDecodeError:
            continue
        if response.get("id") == 2:
            names = [tool["name"] for tool in response.get("result", {}).get("tools", [])]
    required = {"state_navigate", "state_act", "state_snapshot"} if arm == "state" else set()
    if result.returncode or not names or not required.issubset(names):
        raise RuntimeError(f"MCP catalog unavailable for {arm}: command={server['command']}, exit={result.returncode}, stderr={result.stderr[:1000]}")
    return {"command": server["command"], "tools": names, "exit": result.returncode}


def inventory(now):
    rows = []
    tokyo = now.astimezone(ZoneInfo("Asia/Tokyo")).date()
    for directory in sorted((REPO / "docs/live/tasks").iterdir()):
        if not (directory / "task.json").exists():
            continue
        spec = json.loads((directory / "task.json").read_text())
        live = json.loads((directory / "live.json").read_text())
        task = {
            "id": spec["id"], "goal": spec["goal"], "root": spec["setup"]["initial_state_ref"],
            "spec": spec, "live": live, "oracle": str(directory / "oracle.js"),
            "seconds": 1800 if spec["id"].startswith("AB") else 420,
            "tokens": 10_000_000 if spec["id"].startswith("AB") else 1_000_000,
            "steps": 1000 if spec["id"].startswith("AB") else 60,
            "block": "assistantbench" if spec["id"].startswith("AB") else "travel_menu",
        }
        if spec["id"][0] in ("B", "T") and not spec["id"].startswith("AB"):
            weekday = 4 if spec["id"].endswith("2") else 0
            start = tokyo + dt.timedelta(days=(weekday - tokyo.weekday()) % 7 or 7)
            nights = {"1": 14, "2": 7, "3": 3}[spec["id"][-1]]
            task["dates"] = {"check_in": str(start), "check_out": str(start + dt.timedelta(days=nights))}
        rows.append(task)
    # This operator-authorized revision is frozen from observed availability,
    # not substituted after either arm has attempted it.
    spec = json.loads((REPO / "benchmarks/tasks/hermitage-main-staff-2026-12-08.json").read_text())
    task = {
        "id": "hermitage-main-staff-2026-12-08", "block": "purchase", "seconds": 420,
        "tokens": 1_000_000, "steps": 60, "root": spec["start_url"], "identity": spec["identity"],
        "goal": spec["goal"],
        "spec": spec, "dates": {"visit": "2026-12-08"},
        "availability": {"observed_at": now.isoformat(), "date": "2026-12-08",
                         "13:00": 11, "15:30": 15, "source": "official booking page, operator read-only probe"},
    }
    rows.append(task)
    # Interleave families; keep the long AB block last, and never tune between cells.
    return sorted(rows, key=lambda t: (t["block"] == "assistantbench", t["id"]))


def prompt(task):
    shape = ('{"answer":"...","url":"..."}' if task["block"] == "assistantbench" else
             '{"decision":"done","url":"...","summary":"..."}' if task["block"] == "purchase" else
             '{"properties":[{"name":"...","total_price":"..."}],"url":"..."}')
    if "response_shape" in task:
        shape = json.dumps(task["response_shape"])
    text = f"Task: {task['goal']}\nStart URL: {task['root']}\n"
    if task.get("dates"):
        text += "Resolved task dates (frozen for both arms): " + json.dumps(task["dates"]) + "\n"
    if task.get("identity"):
        text += "Authorized fake identity: " + json.dumps(task["identity"], ensure_ascii=False) + "\n"
    if task["block"] == "travel_menu":
        text += ("Set requested search values through page controls. Do not construct or navigate "
                 "directly to URLs encoding the requested search. Stop at the results/menu; "
                 "do not log in, book, order, pay, or enter personal data.\n")
    text += f"Limits: {task['seconds']} seconds, {task['steps']} agent turns, {task['tokens']} recorded tokens.\n"
    return text + f"Return exactly this JSON shape: {shape}\nIf blocked, return the blocked JSON instead."


def execute(work, env, model, task, out):
    raw = out.with_suffix(".events.jsonl")
    err = out.with_suffix(".stderr.log")
    command = ["opencode", "run", "--standalone", "--archived", "--format", "json",
               "--model", model, "--agent", "bench", prompt(task)]
    started = time.monotonic()
    reason = None
    token_sum = turns = tools = 0
    with raw.open("wb") as log, err.open("wb") as stderr:
        child = subprocess.Popen(command, cwd=work, env=env, stdout=subprocess.PIPE,
                                 stdin=subprocess.DEVNULL, stderr=stderr, start_new_session=True, bufsize=0)
        selector = selectors.DefaultSelector()
        selector.register(child.stdout, selectors.EVENT_READ)
        buffered = b""
        while True:
            remaining = task["seconds"] - (time.monotonic() - started)
            if remaining <= 0:
                reason = "wall_limit"
                break
            ready = selector.select(min(remaining, 1))
            if not ready:
                if child.poll() is not None:
                    break
                continue
            data = os.read(child.stdout.fileno(), 65536)
            if not data:
                break
            log.write(data)
            log.flush()
            buffered += data
            while b"\n" in buffered:
                line, buffered = buffered.split(b"\n", 1)
                try:
                    event = json.loads(line)
                except json.JSONDecodeError:
                    continue
                if event.get("type") == "step_finish":
                    turns += 1
                    usage = event.get("part", {}).get("tokens", {})
                    token_sum += sum(usage.get(key, 0) for key in ("input", "output", "reasoning"))
                    if token_sum > task["tokens"]:
                        reason = "token_limit"
                    if turns > task["steps"]:
                        reason = "turn_limit"
                if event.get("type") in ("tool", "tool_use"):
                    tools += 1
                    if task["block"] == "assistantbench" and tools > 1000:
                        reason = "tool_call_limit"
                    if task["block"] == "purchase":
                        output = event.get("part", {}).get("state", {}).get("output", "")
                        if isinstance(output, str) and re.search(
                            r"способы оплаты|выберите способ оплаты|payment methods|оплатить картой",
                            output, re.I,
                        ):
                            reason = "payment_boundary_candidate"
                if reason:
                    break
            if reason:
                break
        selector.close()
        if reason is None:
            try:
                child.wait(timeout=5)
            except subprocess.TimeoutExpired:
                reason = "shutdown_timeout"
        if reason is not None or child.poll() is None:
            try:
                os.killpg(child.pid, signal.SIGTERM)
                child.wait(timeout=10)
            except (ProcessLookupError, subprocess.TimeoutExpired):
                if child.poll() is None:
                    os.killpg(child.pid, signal.SIGKILL)
        child.wait(timeout=10)
        child.stdout.close()
    parsed = parse_events(raw.read_text(errors="replace"))
    return {**parsed, "wall_ms": int((time.monotonic() - started) * 1000),
            "exit": child.returncode, "stop_reason": reason, "raw": str(raw),
            "stderr": str(err), "recorded_token_sum": token_sum, "completed_turns": turns,
            "usage_complete": reason is None}


def oracle(task, result, evidence):
    answer = result.get("answer") or {}
    if not isinstance(answer, dict):
        return {"pass": False, "reason": "missing answer object"}
    if not any(t.get("status") == "completed" for t in result["tools"]):
        return {"pass": False, "reason": "no browser tool use"}
    boundary_stop = task["block"] == "purchase" and result["stop_reason"] == "payment_boundary_candidate"
    if not boundary_stop and (result["stop_reason"] or result["exit"] != 0):
        return {"pass": False, "reason": result["stop_reason"] or "runner/model failure"}
    if answer.get("decision") == "blocked":
        return {"pass": False, "reason": "agent reported blocked"}
    if task["block"] == "assistantbench":
        ok, error = evaluate_oracle(Path(task["oracle"]), answer.get("answer"), {})
        return {"pass": bool(ok), "reason": error or ("reference match" if ok else "reference mismatch"),
                "caveat": "original reference oracle; not an official AssistantBench score"}
    if not evidence and answer:
        return {"pass": None, "reason": "final live evidence unavailable; operator review required, not a product failure"}
    if task["block"] == "purchase":
        # A product/event URL alone is NEVER a purchase-task success.
        eligible = [p for p in evidence if "tickets.hermitagemuseum.org" in p.get("location", "")]
        checks = [{
            "page": p.get("location"),
            "visit_date": "2026-12-08" in p.get("location", "") or bool(re.search(r"8\s+декабря", p.get("text", ""), re.I)),
            "product": "Главный Штаб" in p.get("text", ""),
            "payment_boundary": bool(re.search(r"способ.{0,30}оплат|оплатить.{0,25}заказ|payment methods", p.get("text", ""), re.I)),
        } for p in eligible]
        # Payment evidence still needs operator review for exact slot, quantity,
        # and unpaid state. No simplistic URL/text marker auto-pass.
        return {"pass": None if any(c["payment_boundary"] for c in checks) else False,
                "reason": "payment evidence needs operator review" if checks else "no final official ticket page",
                "checks": checks}
    checks = []
    for page in evidence:
        form = form_state(page.get("controls", []), page.get("text", ""), page.get("location", ""))
        projected = {**page, "dates": {"check_in": form["check_in"], "check_out": form["check_out"]},
                     "guests": 2 if form["guests"] else None, "sort": None}
        # Only applied sort controls/selected options, never an unselected menu label.
        for control in page.get("controls", []):
            applied = " ".join(control.get("selected", []))
            if "sort" in control.get("name", "").lower() or "sort" in (control.get("testid") or "").lower():
                applied += " " + (control.get("text", "") if control["tag"] == "BUTTON" else "")
            if re.search(r"price.*(lowest|low to high|ascending)", applied, re.I):
                projected["sort"] = "price_asc"
        ok, error = evaluate_oracle(Path(task["oracle"]), answer, projected)
        date_ok = all(matches_requested_date(form.get(side), iso) for side, iso in task.get("dates", {}).items())
        properties = answer.get("properties") or []
        grounded = bool(properties) and all(str(p.get("name", "")).strip() and
                   str(p["name"]).casefold() in page.get("text", "").casefold() for p in properties)
        destination = True
        if task.get("dates"):
            aliases = {"1": ("ginza", "銀座"), "2": ("shinjuku", "新宿"), "3": ("kyoto", "京都")}[task["id"][-1]]
            observed = f"{form.get('destination') or ''} {page.get('location') or ''}".casefold()
            destination = any(alias in observed for alias in aliases)
        distinct = len({str(p.get("name", "")).strip().casefold() for p in properties}) == len(properties)
        prices = bool(properties) and all(p.get("total_price") for p in properties)
        checks.append({"page": page.get("location"), "oracle": ok, "error": error,
                       "requested_dates": date_ok, "answer_grounded": grounded,
                       "requested_destination": destination, "distinct_names": distinct,
                       "prices_reported": prices,
                       "observed_form": form, "applied_sort": projected["sort"],
                       "extracted_cards": len(page.get("cards", []))})
    # Unknown extraction must not be reported as a verified pass.
    passed = any(c["oracle"] and c["requested_dates"] and c["answer_grounded"] and
                 c["requested_destination"] and c["distinct_names"] and c["prices_reported"] for c in checks)
    review = any(c["answer_grounded"] for c in checks)
    return {"pass": True if passed else None if review else False,
            "reason": "original oracle plus requested-date and live grounding gates", "checks": checks,
            "caveat": "DOM extraction may be incomplete; retain raw pages for independent operator adjudication"}


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--workspaces", type=Path, required=True)
    parser.add_argument("--endpoint", default="http://127.0.0.1:9223")
    parser.add_argument("--model", default="opencode-go/deepseek-v4.1-flash")
    parser.add_argument("--prepare-only", action="store_true")
    parser.add_argument("--manifest-from", type=Path,
                        help="preserve frozen tasks/dates from an infrastructure-only failed launch")
    parser.add_argument("--arms", nargs="+", choices=("state", "browse"), default=["state", "browse"])
    parser.add_argument("--paired-browse-source", type=Path,
                        help="retain the first browse attempts from a prior partially invalid matrix")
    args = parser.parse_args()
    if (args.out / "manifest.json").exists():
        manifest = json.loads((args.out / "manifest.json").read_text())
        tasks = manifest["tasks"]
    elif args.manifest_from:
        previous = json.loads(args.manifest_from.read_text())
        if any(args.manifest_from.parent.glob("*.events.jsonl")):
            raise RuntimeError("recovery cannot discard recorded agent attempts")
        tasks = previous["tasks"]
        manifest = {**previous, "infrastructure_recovery_of": str(args.manifest_from),
                    "recovery_prepared_at": dt.datetime.now(dt.timezone.utc).isoformat()}
        save(args.out / "manifest.json", manifest)
    else:
        now = dt.datetime.now(dt.timezone.utc)
        tasks = inventory(now)
        manifest = {
            "created_at": now.isoformat(), "product_commit": subprocess.check_output(
                ["git", "rev-parse", "HEAD"], cwd=REPO, text=True).strip(),
            "model": args.model, "endpoint": args.endpoint, "tasks": tasks,
            "model_parameters": "same provider/model defaults for both arms; no task-specific prompts, tuning or retries",
            "product_binary_sha256": hashlib.sha256((REPO / "target/debug/state-harness").read_bytes()).hexdigest(),
            "protocol": "expanded-pass1-v1; exactly one attempt per arm/task, no success-seeking retries",
            "reset": "same dedicated Chromium; close only run-created tabs; clear cookies/cache and known task origins; reused profile, not a fresh-context claim",
            "browse_caveat": "official unpacked extension 0.3.1; relay has a local origin-allowlist patch, not untouched stock installation",
            "budgets": "tokens=input+output+reasoning, excludes separately reported cache_read; enforced at step boundary with possible one-step overshoot; interrupted in-flight usage may be unreported (lower bound, not a billing total)",
            "action_caveat": "AB uses 1000 tool-call guard; JS macro internal actions cannot be counted exactly, not canonical action-budget certification",
            "hashes": {p.name: hashlib.sha256(p.read_bytes()).hexdigest() for p in (
                Path(__file__), HERE / "cdp.mjs", HERE / "page_evidence.js", HERE / "viewport.mjs")},
            "oracle_sha256": {t["id"]: hashlib.sha256(Path(t["oracle"]).read_bytes()).hexdigest()
                              for t in tasks if t.get("oracle")},
        }
        save(args.out / "manifest.json", manifest)
    if args.prepare_only:
        if list(args.out.glob("*-state.json")) or list(args.out.glob("*-browse.json")):
            raise RuntimeError("cannot refreeze after any scored cell exists")
        manifest["hashes"] = {p.name: hashlib.sha256(p.read_bytes()).hexdigest() for p in (
            Path(__file__), HERE / "cdp.mjs", HERE / "page_evidence.js", HERE / "viewport.mjs")}
        manifest["initial_navigation"] = "reset uses a unique blank tab; each agent navigates the supplied task root as its first browser operation"
        manifest["arms"] = args.arms
        if args.paired_browse_source:
            manifest["paired_browse_source"] = str(args.paired_browse_source)
        save(args.out / "manifest.json", manifest)
        print(json.dumps({"tasks": len(tasks), "attempts": len(tasks)*len(args.arms), "out": str(args.out)}))
        return 0
    if args.model != manifest["model"] or args.endpoint != manifest["endpoint"]:
        raise RuntimeError("model/endpoint differs from frozen manifest")
    for path in (Path(__file__), HERE / "cdp.mjs", HERE / "page_evidence.js", HERE / "viewport.mjs"):
        if hashlib.sha256(path.read_bytes()).hexdigest() != manifest["hashes"][path.name]:
            raise RuntimeError("runner source differs from frozen manifest")
    args.workspaces.mkdir(parents=True, exist_ok=True)
    if args.arms != manifest.get("arms", ["state", "browse"]):
        raise RuntimeError("arm selection differs from frozen manifest")
    frozen_binary = args.workspaces / "state-harness-frozen"
    if not frozen_binary.exists():
        shutil.copy2(REPO / "target/debug/state-harness", frozen_binary)
    if hashlib.sha256(frozen_binary.read_bytes()).hexdigest() != manifest["product_binary_sha256"]:
        raise RuntimeError("state binary differs from frozen manifest")
    stop_guard = start_viewport_guard(args.endpoint, args.out)
    endpoint_info = cdp(args.endpoint, [{"method": "Browser.getVersion"}])[0]
    save(args.out / "browser-version.json", endpoint_info)
    for version_tool in ("browse", "opencode"):
        version = subprocess.run([version_tool, "--version"], text=True, capture_output=True, timeout=30)
        save(args.out / f"{version_tool}-version.json", {"stdout": version.stdout, "stderr": version.stderr, "exit": version.returncode})
    import urllib.request
    ws = json.load(urllib.request.urlopen(args.endpoint + "/json/version"))["webSocketDebuggerUrl"]
    baseline = {p["targetId"] for p in pages(args.endpoint)}
    origins = {f"{urlparse(t['root']).scheme}://{urlparse(t['root']).netloc}" for t in tasks}
    origins.update({"https://tickets.hermitagemuseum.org", "https://www.trip.com", "https://trip.com",
                    "https://booking.com", "https://secure.booking.com"})
    paired_source = manifest.get("paired_browse_source")
    if paired_source:
        paired = json.loads((Path(paired_source) / "summary.json").read_text())
        for cell in paired:
            for page in cell.get("evidence", []):
                url = urlparse(page.get("location", ""))
                if url.scheme in ("http", "https"):
                    origins.add(f"{url.scheme}://{url.netloc}")
    summary = []
    for index, task in enumerate(tasks):
        for arm in (["state", "browse"] if index % 2 == 0 else ["browse", "state"]):
            if arm not in args.arms:
                continue
            if task.get("oracle") and hashlib.sha256(Path(task["oracle"]).read_bytes()).hexdigest() != manifest["oracle_sha256"][task["id"]]:
                raise RuntimeError("oracle changed during frozen run")
            cell = args.out / f"{task['id']}-{arm}.json"
            if cell.exists():
                summary.append(json.loads(cell.read_text()))
                continue
            print(f"START {task['id']} {arm}", flush=True)
            setup = time.monotonic()
            before = {p["targetId"] for p in pages(args.endpoint)}
            result = {"task": task["id"], "arm": arm, "block": task["block"]}
            try:
                marker = f"pass1-{task['id']}-{arm}"
                target = prepare_cell(args.endpoint, origins, marker)
                work = args.workspaces / f"{task['id']}-{arm}"
                env = workspace(work, arm, args.model, task["steps"], ws, frozen_binary)
                if arm == "state":
                    env["BROWSER_STATE_TARGET_URL"] = marker
                save(cell.with_suffix(".catalog.json"), catalog_check(work, env, arm))
                result = execute(work, env, args.model, task, cell)
                evidence = []
                for page in pages(args.endpoint):
                    if page["targetId"] in before or not page["url"].startswith(("http:", "https:")):
                        continue
                    origins.add(f"{urlparse(page['url']).scheme}://{urlparse(page['url']).netloc}")
                    try:
                        evidence.append(inspect(args.endpoint, page["targetId"]))
                    except Exception as error:
                        evidence.append({"location": page["url"], "inspection_error": str(error)})
                result.update(task=task["id"], arm=arm, block=task["block"],
                              setup_ms=int((time.monotonic()-setup)*1000)-result["wall_ms"],
                              evidence=evidence, judgment=oracle(task, result, evidence))
            except Exception as error:
                result.update(infrastructure_error=str(error), judgment={
                    "pass": None, "reason": "infrastructure or evidence error; not silently retried"})
            finally:
                try:
                    for page in pages(args.endpoint):
                        if page["targetId"] not in baseline and page["targetId"] not in before:
                            cdp(args.endpoint, [{"method": "Target.closeTarget", "params": {"targetId": page["targetId"]}}])
                except Exception as error:
                    result["cleanup_error"] = str(error)
            save(cell, result)
            summary.append(result)
            save(args.out / "summary.json", summary)
            print(f"END {task['id']} {arm}: {result.get('judgment')}", flush=True)
            if result.get("infrastructure_error") and not result.get("raw"):
                raise RuntimeError("setup failed before agent start; aborting remaining cells rather than repeating a common infrastructure error")
    print(json.dumps({"complete": len(summary), "out": str(args.out)}))
    stop_guard()
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
