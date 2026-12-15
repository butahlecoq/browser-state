"""Isolated local form and list tasks with server-side outcome records."""
from contextlib import ExitStack
from functools import partial
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
from pathlib import Path
from threading import Thread
from time import monotonic
from urllib.parse import parse_qs

from catalog_behavior import ARMS, experiment, options, reconcile
from catalog_relay import forward, start
from name_probe import launch


TASKS = {
    "profile": "Save a local display profile named Maple with weekly summaries and large print enabled.",
    "shelf": "Добавь в избранное книгу «Северный ветер» из раздела «Поэзия».",
}
PAGES = {
    "/profile": """<h1>Display profile</h1><form action="/save" method="post">
    <label>Name <input name="name"></label>
    <label>Summaries <select name="period"><option>Daily<option>Weekly<option>Monthly</select></label>
    <label><input type="checkbox" name="large">Large print</label>
    <button>Save</button></form>""",
    "/shelf": """<h1>Библиотека</h1><a href="/stories">Рассказы</a> <a href="/poems">Поэзия</a>""",
}
for section, heading in (("stories", "Рассказы"), ("poems", "Поэзия")):
    PAGES["/" + section] = f"<h1>{heading}</h1>" + "".join(
        f'<form action="/save" method="post"><h2>{title}</h2>'
        f'<button name="book" value="{section}-{i}">В избранное: {title}</button></form>'
        for i, title in enumerate(("Южный ветер", "Северный ветер", "Северный свет")))
EXPECTED = {"profile": {"name": ["Maple"], "period": ["Weekly"], "large": ["on"]},
            "shelf": {"book": ["poems-1"]}}


class Fixture(BaseHTTPRequestHandler):
    def log_message(self, *_):
        pass

    def page(self, html):
        body = ("<!doctype html><meta charset=utf-8>" + html).encode()
        self.send_response(200)
        self.send_header("Content-Type", "text/html; charset=utf-8")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def do_GET(self):
        if self.path not in PAGES:
            return self.send_error(404)
        self.server.visits.append(self.path)
        self.page(PAGES[self.path])

    def do_POST(self):
        if self.path != "/save":
            return self.send_error(404)
        data = self.rfile.read(int(self.headers["Content-Length"])).decode()
        self.server.posts.append(parse_qs(data, keep_blank_values=True))
        self.page("<h1>Saved / Сохранено</h1>")


def outcome(task, visits, posts):
    if not posts:
        return "missing"
    if len(posts) > 1:
        return "multiple"
    required = ["/profile"] if task == "profile" else ["/shelf", "/poems"]
    if not all(path in visits for path in required):
        return "unconfirmed"
    return "match" if posts == [EXPECTED[task]] else "wrong"


def preflight(binary):
    with ExitStack() as stack:
        proc = start(stack, binary)
        responses = {}
        for method in ("initialize", "tools/list", "ping"):
            reply = forward(proc, dict(jsonrpc="2.0", id=1, method=method, params={}))
            responses[method] = {"result": reply["result"]}
        return responses


def run(folder, model, tools, back, task, *, binary, responses=None):
    manifest = json.loads((folder.parent / "manifest.json").read_text())
    config = dict(binary=str(binary), back=back, original=manifest["tools"],
                  lazy=responses is not None, responses=responses)
    (folder / "relay.json").write_text(json.dumps(config))
    with ThreadingHTTPServer(("127.0.0.1", 0), Fixture) as server:
        server.visits, server.posts = [], []
        Thread(target=server.serve_forever, daemon=True).start()
        url = f"http://127.0.0.1:{server.server_port}/{task}"
        prompt = f"{url}\n{TASKS[task]}\nUse only this local demo. Stop when done."
        started = monotonic()
        try:
            error, events = launch(folder, model, tools, prompt, steps=12, timeout=150,
                                   server=Path(__file__).with_name("catalog_relay.py"))
        finally:
            elapsed = round(1000 * (monotonic() - started))
            server.shutdown()
    (folder / "http.json").write_text(json.dumps([server.visits, server.posts]))
    status, calls = reconcile(folder, events, tools, back)
    finishes = [e["part"]["tokens"] for e in events if e["type"] == "step_finish"]
    host = [e["part"]["state"] for e in events if e["type"] == "tool_use"]
    return dict(status=error or status, outcome=outcome(task, server.visits, server.posts),
                steps=len(finishes), ms=elapsed, calls=[name for name, _ in calls],
                errors=[i for i, h in enumerate(host) if h["status"] == "error"],
                input=sum(t["input"] for t in finishes), cached=sum(t["cache"]["read"] for t in finishes))


if __name__ == "__main__":
    args = options()
    binary = args.binary.resolve()
    runner = partial(run, binary=binary, responses=preflight(binary) if args.lazy else None)
    experiment(args, TASKS, runner, ("native", "examples") if args.examples else ARMS)
