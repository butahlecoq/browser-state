#!/usr/bin/env python3
"""End-to-end reset/MCP/model/collector check on a local HTTP fixture only."""
import argparse
import json
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
import threading
import urllib.request

import pass1 as runner


class Fixture(BaseHTTPRequestHandler):
    def do_GET(self):
        body = b"<title>pass1-http-ready</title><p>Local end-to-end reset fixture</p>"
        self.send_response(200)
        self.send_header("Content-Type", "text/html")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def log_message(self, *args):
        pass


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--endpoint", default="http://127.0.0.1:9223")
    parser.add_argument("--model", default="opencode-go/deepseek-v4.1-flash")
    parser.add_argument("--binary", type=Path)
    parser.add_argument("--arms", nargs="+", choices=("state", "browse"), default=["state", "browse"])
    args = parser.parse_args()
    args.out.mkdir(exist_ok=False, parents=True)
    http = ThreadingHTTPServer(("127.0.0.1", 0), Fixture)
    thread = threading.Thread(target=http.serve_forever, daemon=True)
    thread.start()
    root = f"http://127.0.0.1:{http.server_port}/"
    stop = runner.start_viewport_guard(args.endpoint, args.out)
    ws = json.load(urllib.request.urlopen(args.endpoint + "/json/version"))["webSocketDebuggerUrl"]
    before = {page["targetId"] for page in runner.pages(args.endpoint)}
    try:
        for arm in args.arms:
            marker = "reset-preflight-" + arm
            runner.prepare_cell(args.endpoint, {root.rstrip("/"), "https://www.booking.com"}, marker)
            work = args.out / arm
            env = runner.workspace(work, arm, args.model, 4, ws, args.binary)
            if arm == "state":
                env["BROWSER_STATE_TARGET_URL"] = marker
            runner.save(args.out / f"{arm}.catalog.json", runner.catalog_check(work, env, arm))
            task = {"id": "reset-readiness", "root": root, "block": "purchase",
                    "seconds": 100, "tokens": 100000, "steps": 4,
                    "goal": "Navigate to the supplied local fixture URL and report its observed page title in the summary. Infrastructure preflight only."}
            result = runner.execute(work, env, args.model, task, args.out / f"{arm}.json")
            result["evidence"] = [runner.inspect(args.endpoint, page["targetId"])
                for page in runner.pages(args.endpoint)
                if page["targetId"] not in before and page["url"].startswith(root)]
            runner.save(args.out / f"{arm}.json", result)
            assert result["exit"] == 0 and result["stop_reason"] is None, (arm, result)
            assert any(tool.get("status") == "completed" for tool in result["tools"]), arm
            assert any(page["title"] == "pass1-http-ready" and
                       page["viewport"] == {"width": 1440, "height": 900, "scale": 1}
                       for page in result["evidence"]), (arm, result["evidence"])
            print(json.dumps({"arm": arm, "reset_model_collection": "passed",
                              "viewport_after_mcp_disconnect": [1440, 900]}), flush=True)
            for page in runner.pages(args.endpoint):
                if page["targetId"] not in before:
                    runner.cdp(args.endpoint, [{"method": "Target.closeTarget",
                        "params": {"targetId": page["targetId"]}}])
    finally:
        for page in runner.pages(args.endpoint):
            if page["targetId"] not in before:
                runner.cdp(args.endpoint, [{"method": "Target.closeTarget",
                    "params": {"targetId": page["targetId"]}}])
        stop()
        http.shutdown()
        http.server_close()
        thread.join(timeout=2)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
