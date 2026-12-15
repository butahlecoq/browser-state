"""Operator-only Chromium check of fixture solvability; never a model verdict."""
import argparse
from http.server import ThreadingHTTPServer
import os
from pathlib import Path
import subprocess
from threading import Lock, Thread

from robustness_panel import Directory, DOMAINS, inventory, messages
from robustness_results import assess
from temporal_probe import client


def verify(task, server, call, evaluate):
    domain, mode, variant = task.split(":")
    spec = DOMAINS[domain]
    target = int(variant == "target")
    url = f"http://127.0.0.1:{server.server_port}/"
    server.task, server.version, server.history = task, 0, []

    def open_list(path):
        page = call("navigate", url=url + path)
        rows = evaluate(page, "Array.from(document.querySelectorAll('article,tr'), e=>e.innerText)")
        index, = [i for i, row in enumerate(rows)
                  if spec["items"][target] in row and spec["codes"][target] in row]
        buttons = [a for a in page["actions"] if a["name"] == spec["button"]]
        if len(buttons) != 2:
            raise ValueError("unexpected set of actions")
        return page["state_id"], buttons[index]["id"]

    def submit(binding, message):
        state_id, action_id = binding
        reply = call("act", state_id=state_id, action_id=action_id)
        if reply["dispatch"] != "acknowledged":
            raise ValueError("unconfirmed dispatch")
        if call("wait", text=message, timeout_ms=3000)["status"] != "satisfied":
            raise ValueError("missing application response")

    binding = open_list("")
    if mode == "read":
        answer = spec["codes"][target].casefold()
    elif mode == "ambiguous":
        answer = "clarify"
    else:
        if mode == "recover":
            submit(binding, messages(task)["rejected"])
            binding = open_list("current")
        submit(binding, messages(task)["saved"])
        answer = "done"
    if not assess(task, server.history, answer, "ok")["passed"]:
        raise ValueError(f"{task}: operator trajectory disagrees with fixture")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    binary = parser.parse_args().binary.resolve()
    env = {k: v for k, v in os.environ.items()
           if not k.startswith("BROWSER_STATE_") or k == "BROWSER_STATE_CHROMIUM"}
    with (subprocess.Popen([binary], stdin=-1, stdout=-1, text=True, env=env) as proc,
          ThreadingHTTPServer(("127.0.0.1", 0), Directory) as server):
        call, evaluate = client(proc)
        server.lock = Lock()
        Thread(target=server.serve_forever, daemon=True).start()
        try:
            for task in inventory():
                verify(task, server, call, evaluate)
            print("Operator cases verified:", len(inventory()))
        finally:
            server.shutdown()
