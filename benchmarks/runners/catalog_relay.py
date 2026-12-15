"""Stdio bridge for local catalog probes. Response experiments are opt-in."""
import json
from contextlib import ExitStack
import os
from pathlib import Path
import subprocess
import sys


def start(stack, binary):
    env = {k: v for k, v in os.environ.items() if not k.startswith("BROWSER_STATE_")}
    return stack.enter_context(subprocess.Popen([binary], stdin=-1, stdout=-1, text=True, env=env))


def forward(proc, request):
    print(json.dumps(request), file=proc.stdin, flush=True)
    if "id" not in request:
        return None
    reply = json.loads(proc.stdout.readline())
    if reply["id"] != request["id"]:
        raise ValueError("unpaired reply")
    return reply


def feedback(reply, arm):
    """Experimental text only, on the first qualifying single action."""
    result = reply.get("result", {})
    if result.get("isError") or not result.get("content"):
        return False
    block = result["content"][0]
    body = json.loads(block["text"])
    if body.get("dispatch") != "acknowledged" or body.get("effect") != "inconclusive":
        return False
    if arm == "rename":
        body["effect"] = "not_verified"
    elif arm == "explain":
        body["effect_note"] = (
            "The command was acknowledged. An inconclusive effect does not mean failure. "
            "Check the outcome independently before considering another submission."
        )
    elif arm == "original":
        return True
    else:
        raise ValueError("unknown feedback arm")
    block["text"] = json.dumps(body, separators=(",", ":"), ensure_ascii=False)
    return True


def relay():
    config = json.loads(Path("relay.json").read_text())
    with ExitStack() as stack:
        deferred = []
        proc = None if config["lazy"] else start(stack, config["binary"])
        for line in sys.stdin:
            request = json.loads(line)
            method = request["method"]
            if method == "tools/call":
                params = request["params"]
                with Path("calls.jsonl").open("a") as out:
                    print(json.dumps(params), file=out)
                params["name"] = config["back"][params["name"]]
                if proc is None:
                    proc = start(stack, config["binary"])
                    for earlier, expected in deferred:
                        if forward(proc, earlier) != expected:
                            raise ValueError("preflight differs from real server")
            if proc is not None:
                reply = forward(proc, request)
            else:
                reply = None
                if "id" in request:
                    reply = dict(jsonrpc="2.0", id=request["id"])
                    reply.update(config["responses"].get(method, {
                        "error": {"code": -32601, "message": f"unknown method {method}"}}))
                    if method == "initialize":
                        reply["result"]["protocolVersion"] = request["params"]["protocolVersion"]
                deferred.append((request, json.loads(json.dumps(reply))))
            if reply is None:
                continue
            if (method == "tools/call" and config.get("feedback")
                    and request["params"]["name"] == "state_act"
                    and feedback(reply, config["feedback"])):
                config.pop("feedback")
                Path("exposed.json").write_text(json.dumps(request["id"]))
            if method == "tools/list":
                if reply["result"]["tools"] != config["original"]:
                    raise ValueError("registry changed")
                tools = json.loads(Path("tools.json").read_text())
                reply["result"]["tools"] = tools
                Path("listed.json").write_text(json.dumps(tools))
            print(json.dumps(reply), flush=True)


if __name__ == "__main__":
    relay()
