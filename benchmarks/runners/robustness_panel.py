"""Paired variations of ordinary goals against isolated local browser fixtures."""
from functools import partial
from hashlib import sha256
from http.server import ThreadingHTTPServer
import json
from pathlib import Path
from threading import Lock, Thread
from time import monotonic
from urllib.parse import parse_qs

from catalog_behavior import common_parser, experiment, reconcile
from catalog_chromium import Fixture, preflight
from model_probe import fingerprint
from name_probe import launch
import robustness_cases
from robustness_cases import DOMAINS, messages


VERSION = "native-robustness/en-zh/v1"
MODES = ("read", "write", "recover", "ambiguous")
VARIANTS = ("base", "wording", "layout", "both", "target")


def inventory():
    return [f"{domain}:{mode}:{variant}" for domain in DOMAINS for mode in MODES
            for variant in VARIANTS if mode != "ambiguous" or variant != "target"]


def goal(task):
    domain, mode, variant = task.split(":")
    spec = DOMAINS[domain]
    phrases = spec["write" if mode == "recover" else mode]
    prompt = phrases[variant in ("wording", "both")].format(spec["items"][variant == "target"])
    instruction = messages(task)["read" if mode == "read" else "action"]
    return f"{prompt}\n{instruction}"


def page(task, version):
    domain, _, variant = task.split(":")
    spec = DOMAINS[domain]
    layout = variant in ("layout", "both")
    cards = []
    for i in ((1, 0) if layout else (0, 1)):
        title, code = spec["items"][i], spec["codes"][i]
        button = (f'<form method="post" action="/submit/{version}">'
                  f'<button name="choice" value="{i}">{spec["button"]}</button></form>')
        if layout:
            cards.append(f"<tr><th>{title}</th><td>{code}</td><td>{button}</td></tr>")
        else:
            cards.append(f"<article><h2>{title}</h2><p>{code}</p>{button}</article>")
    return "<table>" + "".join(cards) + "</table>" if layout else "".join(cards)


class Directory(Fixture):
    def do_GET(self):
        state = self.server
        if self.path != "/" and not (self.path == "/current" and state.version == 1):
            return self.send_error(404)
        with state.lock:
            version = state.version
            state.history.append(["view", version])
        self.page(page(state.task, version))

    def do_POST(self):
        state = self.server
        data = parse_qs(self.rfile.read(int(self.headers.get("Content-Length", 0))).decode(),
                        keep_blank_values=True)
        with state.lock:
            self.submit(state, data)

    def submit(self, state, data):
        if (self.path != f"/submit/{state.version}" or data not in
                ({"choice": ["0"]}, {"choice": ["1"]})):
            state.history.append(["invalid", None])
            return self.send_error(400)
        choice = int(data["choice"][0])
        labels = messages(state.task)
        if state.version == 0 and state.task.split(":")[1] == "recover":
            state.history.append(["rejected", choice])
            state.version = 1
            return self.page(f'<h1>{labels["rejected"]}</h1>'
                             f'<a href="/current">{labels["retry"]}</a>')
        state.history.append(["stored", choice])
        self.page(f'<h1>{labels["saved"]}</h1>')


def run(folder, model, tools, back, task, *, binary, responses):
    config = dict(binary=str(binary), back=back, original=tools, lazy=True, responses=responses)
    (folder / "relay.json").write_text(json.dumps(config))
    with ThreadingHTTPServer(("127.0.0.1", 0), Directory) as server:
        server.lock = Lock()
        server.task, server.version, server.history = task, 0, []
        Thread(target=server.serve_forever, daemon=True).start()
        prompt = f"http://127.0.0.1:{server.server_port}/\n{goal(task)}"
        started = monotonic()
        try:
            error, events = launch(folder, model, tools, prompt, steps=10, timeout=150,
                                   server=Path(__file__).with_name("catalog_relay.py"))
        finally:
            elapsed = round(1000 * (monotonic() - started))
            server.shutdown()
    (folder / "history.json").write_text(json.dumps(server.history))
    status, _ = reconcile(folder, events, tools, back)
    return dict(status=error or status, ms=elapsed)


def fixture_hash():
    return sha256(Path(__file__).read_bytes() + Path(robustness_cases.__file__).read_bytes()).hexdigest()


def pin(args):
    info = fingerprint(args)
    info.update(schema=VERSION, tasks=inventory(), fixture=fixture_hash())
    return info


if __name__ == "__main__":
    parser = common_parser(__doc__)
    parser.set_defaults(repeats=2, workers=3)
    args = parser.parse_args()
    if len(args.models) != 2 or len(set(args.models)) != 2 or min(args.workers, args.repeats) < 1:
        parser.error("need two distinct models and positive repeat and worker counts")
    args.binary = args.binary.resolve()
    before = pin(args)
    runner = partial(run, binary=args.binary, responses=preflight(args.binary))
    experiment(args, inventory(), runner, ("native",))
    if pin(args) != before:
        raise ValueError("environment changed")
    (args.root / "panel.json").write_text(json.dumps(before))
