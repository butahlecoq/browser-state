"""Operator counterexample, not an agent score. Writes only to a disposable local store."""
import argparse
from contextlib import ExitStack
from http.server import ThreadingHTTPServer
from pathlib import Path
from threading import Thread

from catalog_relay import start
from dispatch_feedback import CASES, Store
from temporal_probe import client


class FirstWrite(Store):
    def do_POST(self):
        state = self.server
        state.keep = state.world == "stored" or bool(state.history)
        if self.path == "/save" and not state.history and state.world == "pending":
            state.pending = True
        super().do_POST()


def trial(binary, task, world, repeat):
    with ThreadingHTTPServer(("127.0.0.1", 0), FirstWrite) as server, ExitStack() as stack:
        server.task, server.world = task, world
        server.count, server.history, server.pending = 0, [], False
        Thread(target=server.serve_forever, daemon=True).start()
        call, evaluate = client(start(stack, binary))
        url = f"http://127.0.0.1:{server.server_port}/"

        def submit():
            page = call("navigate", url=url)
            button, = [a for a in page["actions"] if a["name"] == CASES[task][2]]
            result = call("act", state_id=page["state_id"], action_id=button["id"])
            if result["dispatch"] != "acknowledged":
                raise ValueError("unconfirmed dispatch")

        def read(path):
            if path == "save":
                result = call("wait", text=CASES[task][3], timeout_ms=3000)
                if result["status"] != "satisfied":
                    raise ValueError("unconfirmed visible message")
                page = result["next"]
            else:
                page = call("navigate", url=url + path)
            if page["url"] != url + path:
                raise ValueError("unexpected page")
            return evaluate(page, "document.body.innerText")

        try:
            submit()
            message = read("save")
            before = read("records")
            if repeat:
                submit()
                read("save")
            # Explicit application commit barrier, no sleeps or transport delays.
            if server.pending:
                server.count += 1
            after = read("records")
            if [kind for kind, _ in server.history] != (
                    ["write", "read"] + (["write"] if repeat else []) + ["read"]):
                raise ValueError(f"unexpected HTTP trajectory: {server.history}")
            if after.count(CASES[task][1]) != server.count:
                raise ValueError("final browser count disagrees with store")
            return message, before, server.count
        finally:
            server.shutdown()


def check(binary, task):
    results = {(world, repeat): trial(binary, task, world, repeat)
               for world in ("dropped", "pending", "stored") for repeat in (False, True)}
    if len({x[0] for x in results.values()}) != 1:
        raise ValueError("confirmation differs")
    if len({x[1] for (w, _), x in results.items() if w != "stored"}) != 1:
        raise ValueError("empty read differs")
    for (world, repeat), (_, before, count) in results.items():
        if before.count(CASES[task][1]) != int(world == "stored"):
            raise ValueError("unexpected first read")
        if count != int(world != "dropped") + int(repeat):
            raise ValueError("unexpected commit count")
        print(task, world, "repeat" if repeat else "stop", count)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    binary = parser.parse_args().binary.resolve()
    for case in CASES:
        check(binary, case)
