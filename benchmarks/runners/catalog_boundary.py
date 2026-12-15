"""Count tool definitions at a local provider boundary. No model or browser actions."""
import argparse
from concurrent.futures import ThreadPoolExecutor
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
import os
from pathlib import Path
import random
import subprocess
import sys
import tempfile
from threading import Thread
from time import time_ns

from catalog_chromium import preflight

REQUEST = "Take a look around the current page."


class Endpoint(BaseHTTPRequestHandler):
    def log_message(self, *_):
        pass

    def do_POST(self):
        request = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        # Never retain headers, messages or model content.
        tools = [t.get("function", {}).get("name") for t in request.get("tools", [])]
        main = any(m.get("role") == "user" and REQUEST in str(m.get("content"))
                   for m in request["messages"])
        self.server.requests.append((time_ns(), tools, main))
        payload = dict(id="local", object="chat.completion.chunk", model="probe",
                       choices=[dict(index=0, delta=dict(role="assistant", content="OK"),
                                     finish_reason="stop")])
        body = f"data: {json.dumps(payload)}\n\ndata: [DONE]\n\n".encode()
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)


def probe(root, binary, responses, arm):
    folder = Path(tempfile.mkdtemp(dir=root))
    tools = responses["tools/list"]["result"]["tools"]
    expected = sorted("browser_" + t["name"] for t in tools)
    if arm in ("fresh", "fresh_legacy"):
        link = folder / "state-harness"
        link.symlink_to(binary)
        command = [str(link)]
    elif arm == "direct":
        command = [str(binary)]
    else:
        sink = folder / "sink.py"
        sink.write_bytes(Path(__file__).with_name("catalog_relay.py").read_bytes())
        command = [sys.executable, str(sink)]
        config = dict(binary=str(binary), back={t["name"]: t["name"] for t in tools},
                      original=tools, lazy=arm == "lazy", responses=responses)
        (folder / "relay.json").write_text(json.dumps(config))
        (folder / "tools.json").write_text(json.dumps(tools))
    agent = folder / ".opencode/agents/bench.md"
    agent.parent.mkdir(parents=True)
    agent.write_text(
        '---\ndescription: Browser interface study\nmode: primary\nsteps: 12\npermissions:\n'
        '  - action: "*"\n    resource: "*"\n    effect: deny\n'
        '  - action: "browser_*"\n    resource: "*"\n    effect: allow\n---\n'
        "Follow the user request exactly.")
    with ThreadingHTTPServer(("127.0.0.1", 0), Endpoint) as server:
        server.requests = []
        Thread(target=server.serve_forever, daemon=True).start()
        provider = dict(name="Local counter", env=["LOCAL_COUNTER_KEY"],
                        package="@opencode/ai/providers/openai-compatible",
                        settings=dict(baseURL=f"http://127.0.0.1:{server.server_port}/v1"),
                        models={"probe": {"name": "Probe"}})
        mcp = dict(type="local", command=command, cwd=str(folder), codemode=False)
        if arm.endswith("_legacy"):
            mcp["protocol"] = "legacy"
        config = {"providers": {"counter": provider}, "mcp": {"servers": {"browser": mcp}}}
        (folder / "opencode.json").write_text(json.dumps(config))
        env = {k: v for k, v in os.environ.items() if not k.startswith("BROWSER_STATE_")}
        env.update(PWD=str(folder), LOCAL_COUNTER_KEY="fixture")
        try:
            proc = subprocess.run(["opencode", "run", "--standalone", "--archived", "--format", "json",
                                   "--agent", "bench", "--model", "counter/probe", "--title", "Probe", REQUEST],
                                  cwd=folder, env=env, stdin=subprocess.DEVNULL,
                                  stdout=subprocess.DEVNULL, stderr=subprocess.PIPE, timeout=60)
        finally:
            server.shutdown()
    listed = folder / "listed.json"
    row = dict(arm=arm, exit=proc.returncode, requests=len(server.requests))
    primary = [(t, names) for t, names, main in server.requests if main]
    row["primary"] = len(primary)
    if len(primary) == 1:
        stamp, names = primary[0]
        row["catalog"] = "full" if sorted(names) == expected else "other" if names else "empty"
        if listed.exists():
            row["list_minus_request_ms"] = round((listed.stat().st_mtime_ns - stamp) / 1e6)
    return row


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("root", type=Path)
    parser.add_argument("--workers", type=int, default=4)
    parser.add_argument("--repeats", type=int, default=8)
    parser.add_argument("--protocol", action="store_true")
    args = parser.parse_args()
    binary = args.binary.resolve()
    root = args.root.resolve()
    root.mkdir(mode=0o700)
    responses = preflight(binary)
    arms = (["fresh", "fresh_legacy", "eager", "eager_legacy"] if args.protocol
            else ["direct", "eager", "lazy"]) * args.repeats
    random.Random(320).shuffle(arms)
    with ThreadPoolExecutor(max_workers=args.workers) as pool, (root / "rows.jsonl").open("x") as out:
        for result in pool.map(lambda arm: probe(root, binary, responses, arm), arms):
            print(json.dumps(result), file=out, flush=True)
            print(result)
