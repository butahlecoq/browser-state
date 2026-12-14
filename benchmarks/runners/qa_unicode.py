#!/usr/bin/env python3
"""Operator-only round trip on the unsubmitted draft controls of qa-i18n-v1."""
import hashlib
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile

import pass1
import replay_live


SUITE = pass1.REPO / "benchmarks/tasks/qa-i18n-v1.json"
FROZEN = "bf069d97b27fe3673d398a8e7e6861a27fe2f99a5ab3bd36a2db512a869556c5"
# Same input on every locale. Include combining and precomposed accents,
# Hangul, kana, a Persian non-joiner and a supplementary code point.
DRAFT = "é e\u0301 関数 한글 واژه\u200cنامه 🧪"


def round_trip(task, binary, digest, evidence):
    env = {k: v for k, v in os.environ.items()
           if not k.startswith(("BROWSER_STATE_", "STATE_TRACE_"))}
    fields = {k: f for k, f in task["fields"].items() if f.get("property") == "value"}
    env.update(EXTRACT_FIELDS=json.dumps(fields), RETAINED_PAGE=str(evidence))
    command = [sys.executable, replay_live.__file__, "observe", str(binary), digest]
    with subprocess.Popen(command, env=env, stdin=-1, stdout=-1, text=True) as child:
        def call(seq, tool, **args):
            req = {"jsonrpc": "2.0", "id": seq, "method": "tools/call",
                   "params": {"name": tool, "arguments": args}}
            print(json.dumps(req), file=child.stdin, flush=True)
            reply = json.loads(child.stdout.readline())
            if reply.get("id") != seq or reply.get("result", {}).get("isError") is not False:
                raise RuntimeError(f"{tool} rejected")
            return json.loads(reply["result"]["content"][0]["text"])

        page = call(1, "state_navigate", url=task["root"], compact=True)
        if page.get("url") != task["root"]:
            raise RuntimeError("unexpected page")
        found = call(2, "state_find", action="fill")
        ids = [a["id"] for candidate in found["candidates"] for a in candidate["actions"]
               if a["kind"] == "fill" and a["role"] == "textbox"]
        if not fields or found["matched"] != found["shown"] or len(ids) != len(fields):
            raise RuntimeError("unexpected draft inventory")
        result = call(3, "state_act_batch", state_id=found["state_id"],
                      items=[{"action_id": i, "value": DRAFT} for i in ids])
        child.stdin.close()
        if child.wait(timeout=45):
            raise RuntimeError("observer failed")
    items = result["items"]
    pages = json.loads(evidence.read_text())
    return {"controls": len(ids), "verified": len(items) == len(ids) and all(
        item["dispatch"] == "acknowledged" and item["verified"] and item["observed_value"] == DRAFT
        for item in items), "retained": any(
            p["location"] == task["root"] and p["ready"] == "complete"
            and p["values"] == dict.fromkeys(fields, DRAFT) for p in pages)}


def main():
    if hashlib.sha256(SUITE.read_bytes()).hexdigest() != FROZEN:
        raise RuntimeError("unexpected suite; recheck unsubmitted search controls")
    binary = pass1.REPO / "target/debug/state-harness"
    digest = replay_live.sha(binary)
    failed = False
    with tempfile.TemporaryDirectory() as tmp:
        for task in json.loads(SUITE.read_text())["tasks"]:
            try:
                result = round_trip(task, binary, digest, Path(tmp) / task["id"])
            except (OSError, ValueError, KeyError, RuntimeError, subprocess.TimeoutExpired) as error:
                result = {"error": str(error)}
            print(json.dumps({"id": task["id"], **result}), flush=True)
            failed |= not (result.get("verified") and result.get("retained"))
    return int(failed)


if __name__ == "__main__":
    sys.exit(main())
