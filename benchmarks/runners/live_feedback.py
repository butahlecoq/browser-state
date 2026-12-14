#!/usr/bin/env python3
"""Live-only iteration gate. Oracles and operator CDP never enter agent context."""
import argparse
from collections import deque
import datetime as dt
import hashlib
import json
import re
from pathlib import Path
import shutil
import subprocess
import time
import urllib.request
from urllib.parse import urlsplit

import pass1

SUITE = pass1.REPO / "benchmarks/tasks/live-feedback-v1.json"


def same_origin(left, right):
    a, b = urlsplit(left), urlsplit(right)
    return (a.scheme, a.netloc) == (b.scheme, b.netloc)


def admit_task(task):
    """Initial-state probe; action tasks finish on a different page."""
    admit = task.get("admit")
    if not admit:
        return task
    return {**task, "source": admit["source"],
            "fields": admit["fields"], "expected": admit["expected"]}


def digest(value):
    return hashlib.sha256(json.dumps(value, sort_keys=True).encode()).hexdigest()


def same_page(left, right):
    # Fragments may select a heading; query parameters and versions are material.
    return urlsplit(left)._replace(fragment="") == urlsplit(right)._replace(fragment="")


def expression(task):
    # Only read live DOM. No oracle values, annotations or document mutations.
    return """(() => {
      const fields = %s;
      const values = {}, excerpts = {};
      for (const [key, spec] of Object.entries(fields)) {
        const matched = document.querySelectorAll(spec.selector);
        if (spec.count) { values[key] = matched.length; continue; }
        const found = [];
        for (const el of matched) {
          const text = spec.property ? el[spec.property]
            : spec.attribute ? el[spec.attribute] : el.innerText;
          const m = String(text ?? '').match(new RegExp(spec.pattern));
          if (m) {
            const value = spec.value_selector ? el.querySelector(spec.value_selector)?.innerText : m[1];
            if (value !== undefined && value !== null) found.push(String(value).trim());
            excerpts[key] = String(text ?? '').slice(0, 1200);
          }
        }
        const unique = [...new Set(found)];
        values[key] = unique.length === 1 ? unique[0] : null;
      }
      return {location: location.href, ready: document.readyState,
              heading: document.querySelector('h1, h2, h3')?.innerText || '', values, excerpts};
    })()""" % json.dumps(task["fields"])


def extract(endpoint, target, task):
    value = pass1.cdp(endpoint, [{"method": "Runtime.evaluate", "params": {
        "expression": expression(task), "returnByValue": True,
    }}], target)[0]
    if "exceptionDetails" in value:
        raise RuntimeError("source extractor failed")
    return value["result"]["value"]


def valid_source(task, page):
    return same_page(page.get("location", ""), task["source"]) and page.get("values") == task["expected"]


def close_target(endpoint, target):
    try:
        pass1.cdp(endpoint, [{"method": "Target.closeTarget", "params": {"targetId": target}}])
    except RuntimeError as error:
        if "No target with given id found" not in str(error):
            raise


def probe_ready(task, page):
    if page.get("ready") != "complete":
        return False
    if task.get("availability_only"):
        # None is absence of evidence, never the successful expected value.
        # Several demo pages have no h1-h3; meaningful body text is the signal.
        body = (page.get("values", {}).get("body") or "").strip()
        return (same_page(page.get("location", ""), task["source"]) and
                len(body) >= 40)
    # A matched admit field is stronger than a heading heuristic: several demo
    # pages have no h1-h3 at all. An error page cannot reproduce the field.
    return (same_page(page.get("location", ""), task["source"]) and
            bool(page.get("values")) and page.get("values") == task["expected"])


def probe(endpoint, task, url=None):
    """Own a separate tab, inspect it, and always close only that tab."""
    target = pass1.cdp(endpoint, [{"method": "Target.createTarget",
        "params": {"url": "about:blank"}}])[0]["targetId"]
    try:
        pass1.cdp(endpoint, [{"method": "Page.enable"},
                            {"method": "Page.navigate", "params": {"url": url or task["source"]}}], target)
        # Bounded DOM readiness sampling, not agent/process polling.
        deadline = time.monotonic() + 20
        last = {}
        while time.monotonic() < deadline:
            last = extract(endpoint, target, task)
            if probe_ready(task, last):
                return last
            time.sleep(0.25)
        return last
    finally:
        close_target(endpoint, target)


def parse_answer(texts, keys):
    """Recover prose-prefixed JSON, but never choose a correct answer among alternatives."""
    candidates = {}
    decoder = json.JSONDecoder()
    for text in texts:
        for index, char in enumerate(text):
            if char != "{":
                continue
            try:
                obj, _ = decoder.raw_decode(text[index:])
            except ValueError:
                continue
            if isinstance(obj, dict) and set(obj) == set(keys) | {"url"}:
                candidates[digest(obj)] = obj
    return next(iter(candidates.values())) if len(candidates) == 1 else None


def normalize_answer(task, answer):
    out = dict(answer)
    for key, mode in task.get("normalize", {}).items():
        if mode == "trim_flash_close" and isinstance(out.get(key), str):
            out[key] = re.sub(r"\s*[×✕✖]\s*$", "", out[key]).strip()
        elif mode == "number" and isinstance(out.get(key), str):
            text = out[key].strip()
            if text.lstrip("-").isdigit():
                out[key] = int(text)
    return out


def judge(task, answer, pages, source_after, agent_ok=True):
    action = bool(task.get("actions"))
    pinned = task.get("stay_on_page", False)
    if pinned or task.get("cite_retained_page"):
        if not probe_ready(admit_task(task), source_after):
            return {"status": "invalid", "reason": "initial locale or controls changed"}
    elif action:
        # An action task legitimately ends on another page of the same origin.
        if not (same_origin(source_after.get("location", ""), task["source"]) and
                source_after.get("ready") == "complete"):
            return {"status": "invalid", "reason": "source unavailable; no product verdict"}
    elif not valid_source(task, source_after):
        return {"status": "invalid", "reason": "source unavailable or changed; no product verdict"}
    if not agent_ok:
        return {"status": "fail", "reason": "agent limit or nonzero exit"}
    if not isinstance(answer, dict):
        return {"status": "fail", "reason": "missing, malformed or conflicting answer"}
    if set(answer) != set(task["expected"]) | {"url"}:
        return {"status": "fail", "reason": "wrong answer fields"}
    if {key: normalize_answer(task, answer)[key] for key in task["expected"]} != task["expected"]:
        return {"status": "fail", "reason": "exact structured answer mismatch"}
    cited = answer["url"]
    if not isinstance(cited, str) or not (same_origin(cited, task["source"]) if action and not pinned
                                          else same_page(cited, task["source"])):
        return {"status": "fail", "reason": "wrong cited page/version"}
    if pages is None:
        return {"status": "invalid", "reason": "final evidence collection failed"}
    if pinned:
        grounded = any(probe_ready(task, page) for page in pages)
    elif task.get("cite_retained_page"):
        grounded = any(probe_ready({**task, "source": cited}, page) for page in pages)
    else:
        grounded = any(
            (same_origin(page.get("location", ""), task["source"]) and
             page.get("values") == task["expected"]) if action else valid_source(task, page)
            for page in pages)
    if not grounded:
        return {"status": "fail", "reason": "answer not grounded in retained final page"}
    return {"status": "pass", "reason": "exact answer and retained source evidence agree"}


def agent_task(task):
    # Explicit allowlist: never pass fields/selectors/expected/source to the model.
    if task.get("qa_steps"):
        steps = "\n".join(f"{index}. {step}" for index, step in enumerate(task["qa_steps"], 1))
        goal = (task["goal"] + "\nPerform these steps in order and verify each expected result:\n"
                + steps + "\nLeave the final page open.")
        suffix = ("\nThis is a QA scenario with a known step list. Use only the demo values "
                  "given in the task. Never enter real personal data, card details, or make "
                  "a real payment.")
    elif task.get("goal_only"):
        goal = task["goal"]
        suffix = "\nNever enter personal data, create records, place an order or make a payment."
    elif task.get("actions"):
        goal = task["goal"]
        suffix = ("\nYou may fill fields, select options, check boxes and submit this form. "
                  "Use only the demo values given in the task. Never enter real personal "
                  "data, card details, or make a payment.")
    else:
        goal = task["goal"]
        suffix = ("\nRead-only task: do not log in, submit forms that create records, "
                  "order, download archives, or enter personal data.")
    return {"id": task["id"], "root": task["root"], "goal": goal + suffix,
            "block": "reference", "seconds": 420, "tokens": 1_000_000, "steps": 60,
            "response_shape": {**{key: "..." for key in task["expected"]}, "url": "..."}}


def root_probe(endpoint, task):
    root_task = {**task, "source": task["root"], "fields": {
        "body": {"selector": "body", "pattern": r"([\s\S]{10,})"}}}
    return probe_root(endpoint, root_task)


def write_metrics(out, rows, requested, *, paired=True):
    metrics = {"requested_cells": requested, "recorded_cells": len(rows),
               "complete_valid_pairing": paired and len(rows) == requested and all(
                   r["judgment"]["status"] != "invalid" for r in rows), "arms": {}}
    for arm in ("state", "browse"):
        cells = [r for r in rows if r["arm"] == arm]
        results = [r["result"] for r in cells if "result" in r]
        valid = [r for r in cells if r["judgment"]["status"] != "invalid"]
        metrics["arms"][arm] = {
            "pass": sum(r["judgment"]["status"] == "pass" for r in valid),
            "fail": sum(r["judgment"]["status"] == "fail" for r in valid),
            "invalid": len(cells) - len(valid),
            "wall_ms_all_started": sum(r["wall_ms"] for r in results),
            "recorded_tokens_all_started": {
                k: sum(r["tokens"].get(k, 0) for r in results)
                for k in ("input", "output", "reasoning", "cache_read")},
            "tool_calls_all_started": sum(len(r["tools"]) for r in results),
        }
    pass1.save(out / "metrics.json", metrics)
    return metrics


def recovery_rows(directory, manifest):
    previous = json.loads((directory / "manifest.json").read_text())
    for key in ("suite_sha256", "model", "endpoint", "limits", "pass1_sha256", "task_ids", "capture_gate"):
        if previous.get(key) != manifest.get(key):
            raise RuntimeError(f"recovery changes frozen {key}")
    rows = json.loads((directory / "summary.json").read_text())
    indexed = {}
    for row in rows:
        key = (row["task"], row["arm"])
        if key in indexed or key[0] not in manifest["task_ids"] or key[1] not in ("state", "browse"):
            raise RuntimeError("recovery contains duplicate or unexpected cells")
        if row["judgment"]["status"] not in ("pass", "fail", "invalid"):
            raise RuntimeError("recovery contains unknown verdict")
        indexed[key] = row
    return previous, indexed


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("mode", choices=("preflight", "run"))
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--endpoint", default="http://127.0.0.1:9223")
    parser.add_argument("--tasks", nargs="+")
    parser.add_argument("--independent-pairs", action="store_true",
                        help="report unavailable pairs and continue the inventory; still exit 2 if incomplete")
    parser.add_argument("--capture-gate", choices=("scoped", "mirror"),
                        help="state-only experiment, not a paired comparison")
    parser.add_argument("--model", default="opencode-go/deepseek-v4.1-flash")
    parser.add_argument("--suite", type=Path, default=SUITE)
    parser.add_argument("--recover-from", type=Path,
                        help="explicit infrastructure recovery: retain every valid pass/fail; retry invalid cells only")
    args = parser.parse_args()
    if args.independent_pairs and (args.mode != "run" or args.capture_gate or args.recover_from):
        parser.error("--independent-pairs requires a fresh paired run")
    args.out.mkdir(parents=True, exist_ok=False)
    suite = json.loads(args.suite.read_text())
    tasks = suite["tasks"]
    if args.tasks:
        if not set(args.tasks).issubset({t["id"] for t in tasks}):
            parser.error("unknown task id")
        tasks = [t for t in tasks if t["id"] in args.tasks]
    manifest = {"created_at": dt.datetime.now(dt.timezone.utc).isoformat(),
                "suite": suite["id"], "suite_sha256": hashlib.sha256(args.suite.read_bytes()).hexdigest(),
                "product_commit": subprocess.check_output(["git", "rev-parse", "HEAD"],
                    cwd=pass1.REPO, text=True).strip(),
                "dirty": bool(subprocess.check_output(["git", "status", "--porcelain"],
                    cwd=pass1.REPO, text=True).strip()),
                "model": args.model, "endpoint": args.endpoint,
                "limits": {"seconds": 420, "turns": 60, "recorded_tokens": 1_000_000},
                "reset": "Dedicated Chromium, cleared cookies/cache/known-origin storage, reused paired profile; not a fresh-context claim",
                "browse_caveat": "Official extension 0.3.1 with local origin-allowlist-patched relay, not untouched stock",
                "task_ids": [t["id"] for t in tasks],
                "runner_sha256": hashlib.sha256(Path(__file__).read_bytes()).hexdigest(),
                "pass1_sha256": hashlib.sha256(Path(pass1.__file__).read_bytes()).hexdigest()}
    if args.capture_gate:
        manifest["capture_gate"] = args.capture_gate
    if args.independent_pairs:
        manifest["independent_pairs"] = True
    pass1.save(args.out / "manifest.json", manifest)
    if args.recover_from:
        previous, _ = recovery_rows(args.recover_from, manifest)
        manifest["recovery_of"] = {
            "directory": str(args.recover_from),
            "manifest_sha256": hashlib.sha256((args.recover_from / "manifest.json").read_bytes()).hexdigest(),
            "previous_runner_sha256": previous["runner_sha256"],
            "policy": "retain all valid pass/fail outcomes; retry only explicitly invalid cells; originals and invalid usage remain separate"}
        pass1.save(args.out / "manifest.json", manifest)
    admitted = admit_sources(args, tasks)
    if args.independent_pairs:
        manifest["unavailable"] = [key for key, item in admitted.items() if not item["admitted"]]
    elif not all(item["admitted"] for item in admitted.values()):
        return 2  # Do not silently drop bad tasks from a requested matrix.
    if args.mode == "preflight":
        return 0
    return run(args, tasks, manifest)


def admit_sources(args, tasks):
    """Recheck unavailable sources once after the sweep, before any agent call."""
    admitted = {}
    pending = deque(tasks)
    while pending:
        task = pending.popleft()
        previous = admitted.get(task["id"])
        try:
            # Verify source semantics, not just HTTP status. Action tasks admit
            # on their initial controls, not their post-action state.
            probe_task = admit_task(task)
            page = probe(args.endpoint, probe_task)
            root = root_probe(endpoint=args.endpoint, task=task)
            second = probe(args.endpoint, probe_task)
            ok = valid_source(probe_task, page) and valid_source(probe_task, second) and bool(
                root.get("values", {}).get("body"))
            # Run answer mutations against the ACTUAL live page, not just a
            # fabricated happy-path fixture. This is admission, not model success.
            mutations = False
            if ok and not task.get("actions"):
                correct = {**probe_task["expected"], "url": probe_task["source"]}
                assert judge(probe_task, correct, [page], second)["status"] == "pass"
                for key in probe_task["expected"]:
                    assert judge(probe_task, {**correct, key: "WRONG"}, [page], second)["status"] == "fail"
                assert judge(probe_task, correct, [], second)["status"] == "fail"
                mutations = True
            admitted[task["id"]] = {"admitted": ok, "source": page,
                "second_source": second, "live_answer_mutations_checked": mutations,
                "action_task": bool(task.get("actions")),
                "source_semantic_sha256": digest(page.get("values"))}
        except Exception as error:
            admitted[task["id"]] = {"admitted": False, "error": str(error)}
        outcome = admitted[task["id"]]
        if previous is not None:
            outcome["previous_invalid"] = previous
        elif not outcome["admitted"]:
            pending.append(task)
        print(task["id"], "admitted" if outcome["admitted"] else "INVALID", flush=True)
    pass1.save(args.out / "admission.json", admitted)
    return admitted


def probe_root(endpoint, task):
    # Root availability uses the same bounded browser sampler; no expected answer.
    task = {**task, "expected": {"body": None}, "availability_only": True}
    page = probe(endpoint, task)
    if not same_page(page.get("location", ""), task["source"]):
        raise RuntimeError("start page redirected")
    if not probe_ready(task, page):
        raise RuntimeError(f"start page not ready: ready={page.get('ready')}, "
                           f"body_present={bool(page.get('values', {}).get('body'))}")
    text = (page.get("values", {}).get("body") or "").casefold()
    if any(marker in text for marker in ("verify you are human", "i challenge thee",
                                        "checking your browser", "access denied")):
        raise RuntimeError("start page is a challenge")
    return page


def run(args, tasks, manifest):
    gate = manifest.get("capture_gate")
    requested = len(tasks) if gate else len(tasks) * 2
    binary = args.out / "state-harness-frozen"
    source_binary = (args.recover_from / "state-harness-frozen" if args.recover_from
                     else pass1.REPO / "target/debug/state-harness")
    shutil.copy2(source_binary, binary)
    binary = binary.resolve()
    manifest["binary_sha256"] = hashlib.sha256(binary.read_bytes()).hexdigest()
    previous_rows = {}
    if args.recover_from:
        previous, previous_rows = recovery_rows(args.recover_from, manifest)
        if previous["binary_sha256"] != manifest["binary_sha256"]:
            raise RuntimeError("recovery changes frozen product binary")
        pass1.save(args.out / "recovery-overhead.json", [{
            "task": row["task"], "arm": row["arm"],
            "original": str(args.recover_from / f"{row['task']}-{row['arm']}.json"),
            "wall_ms": row.get("result", {}).get("wall_ms", 0),
            "tokens": row.get("result", {}).get("tokens", {}),
            "tool_calls": len(row.get("result", {}).get("tools", [])),
            "reason": row["judgment"]["reason"],
        } for row in previous_rows.values() if row["judgment"]["status"] == "invalid"])
    manifest["browser"] = pass1.cdp(args.endpoint, [{"method": "Browser.getVersion"}])[0]
    for executable in ("opencode", "browse"):
        version = subprocess.run([executable, "--version"], text=True,
                                 capture_output=True, timeout=30, check=False)
        manifest[executable + "_version"] = {
            "stdout": version.stdout, "exit": version.returncode}
    pass1.save(args.out / "manifest.json", manifest)
    ws = json.load(urllib.request.urlopen(args.endpoint + "/json/version"))["webSocketDebuggerUrl"]
    stop = pass1.start_viewport_guard(args.endpoint, args.out)
    origins = {f"{urlsplit(t['root']).scheme}://{urlsplit(t['root']).netloc}" for t in tasks}
    rows = []
    try:
        for index, task in enumerate(tasks):
            if task["id"] in manifest.get("unavailable", []):
                continue
            order = ("state", "browse") if index % 2 == 0 else ("browse", "state")
            for arm in (("state",) if gate else order):
                previous = previous_rows.get((task["id"], arm))
                if previous and previous["judgment"]["status"] != "invalid":
                    retained = {**previous, "retained_from": str(
                        args.recover_from / f"{task['id']}-{arm}.json")}
                    pass1.save(args.out / f"{task['id']}-{arm}.json", retained)
                    rows.append(retained)
                    pass1.save(args.out / "summary.json", rows)
                    write_metrics(args.out, rows, requested, paired=not gate)
                    print("RETAIN", task["id"], arm, previous["judgment"], flush=True)
                    continue
                before = {p["targetId"] for p in pass1.pages(args.endpoint)}
                path = args.out / f"{task['id']}-{arm}.json"
                row = {"task": task["id"], "arm": arm}
                if previous:
                    row["previous_invalid"] = str(args.recover_from / f"{task['id']}-{arm}.json")
                try:
                    probe_task = admit_task(task)
                    source_before = probe(args.endpoint, probe_task)
                    if not valid_source(probe_task, source_before):
                        raise RuntimeError("source changed before agent start")
                    if not root_probe(args.endpoint, task).get("values", {}).get("body"):
                        raise RuntimeError("start page unavailable before agent start")
                    marker = f"feedback-{task['id']}-{arm}"
                    pass1.prepare_cell(args.endpoint, origins, marker)
                    work = (args.out / "workspaces" / f"{task['id']}-{arm}").resolve()
                    env = pass1.workspace(work, arm, args.model, 60, ws, binary)
                    if gate:
                        env["BROWSER_STATE_CAPTURE"] = gate
                    if arm == "state":
                        env["BROWSER_STATE_TARGET_URL"] = marker
                    pass1.save(path.with_suffix(".catalog.json"), pass1.catalog_check(work, env, arm))
                    print("START", task["id"], arm, flush=True)
                    result = pass1.execute(work, env, args.model, agent_task(task), path)
                    row["result"] = result
                    if not result.get("completed_turns") and not result.get("tools") and result["exit"] != 0:
                        raise RuntimeError("model process failed before any recorded agent work")
                    pages, errors = [], []
                    action = bool(task.get("actions"))
                    for page in pass1.pages(args.endpoint):
                        if page["targetId"] in before:
                            continue
                        if not (same_origin(page["url"], task["source"]) if action
                                else same_page(page["url"], task["source"])):
                            continue
                        try:
                            pages.append(extract(args.endpoint, page["targetId"], task))
                        except Exception as error:
                            errors.append(str(error))
                    answer = parse_answer(result["texts"], task["expected"])
                    check_initial = task.get("stay_on_page") or task.get("cite_retained_page")
                    source_after = probe(args.endpoint, probe_task if check_initial else task)
                    # Preserve already-collected evidence even if a subsequent
                    # availability probe fails. Never reconstruct final state.
                    row.update(extracted_answer=answer, final_evidence=pages,
                               evidence_errors=errors, source_after=source_after)
                    if not root_probe(args.endpoint, task).get("values", {}).get("body"):
                        raise RuntimeError("start page unavailable after agent")
                    verdict = judge(task, answer, None if errors else pages, source_after,
                                    result["exit"] == 0 and result["stop_reason"] is None)
                    row.update(result=result, extracted_answer=answer, final_evidence=pages,
                               evidence_errors=errors, source_after=source_after, judgment=verdict)
                except Exception as error:
                    row["judgment"] = {"status": "invalid", "reason": str(error)}
                finally:
                    for page in pass1.pages(args.endpoint):
                        if page["targetId"] not in before:
                            close_target(args.endpoint, page["targetId"])
                pass1.save(path, row)
                rows.append(row)
                pass1.save(args.out / "summary.json", rows)
                write_metrics(args.out, rows, requested, paired=not gate)
                print("END", task["id"], arm, row["judgment"], flush=True)
                if row["judgment"]["status"] == "invalid" and not manifest.get("independent_pairs"):
                    return 2
    finally:
        stop()
    if manifest.get("independent_pairs"):
        pass1.save(args.out / "summary.json", rows)
        if not write_metrics(args.out, rows, requested)["complete_valid_pairing"]:
            return 2
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
