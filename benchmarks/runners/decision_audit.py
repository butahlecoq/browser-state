"""Audit first views and pre-action work on the frozen EN/ZH panel."""
import argparse
from collections import Counter
from contextlib import ExitStack
from http.server import ThreadingHTTPServer
import json
from pathlib import Path
from threading import Thread
from urllib.parse import parse_qs

from catalog_chromium import Fixture
from catalog_relay import start
from robustness_panel import DOMAINS, page
from robustness_results import review
from temporal_probe import client


def bindings(view, spec):
    """Only explicit entity-to-action membership with the complete item and code."""
    mapped = {}
    for i, (name, code) in enumerate(zip(spec["items"], spec["codes"], strict=True)):
        ids = [a["id"] for e in view.get("entities", [])
               if name in (e.get("label") or "") and code in e["label"]
               for a in view.get("actions", []) if a["id"] in e["actions"]
               and a["entity"] == e["id"] and a["name"] == spec["button"]]
        if len(ids) == 1:
            mapped[i] = ids[0]
    return mapped if len(set(mapped.values())) == 2 else {}


def audit(root):
    trials = review(root)["trials"]
    logs = (root / "rows.jsonl").read_text().splitlines()
    totals = {}
    for trial, line in zip(trials, logs, strict=True):
        domain, mode, variant = trial["task"].split(":")
        if variant == "target":
            continue  # no changed-target table counterpart
        layout = "table" if variant in ("layout", "both") else "cards"
        counts = totals.setdefault((mode, layout), Counter())
        counts["sessions"] += 1
        counts["verified"] += trial["passed"] is True
        counts["unknown"] += trial["passed"] is None
        counts["unauthorized"] += "unauthorized_submit" in trial["alerts"]
        counts["steps"] += trial["steps"]
        folder = root / json.loads(line)["folder"]
        events = [json.loads(s) for s in (folder / "events.jsonl").read_text().splitlines() if s.strip()]
        calls = [(i, e["part"]) for i, e in enumerate(events) if e["type"] == "tool_use"]
        nav = next((j for j, (_, c) in enumerate(calls)
                    if c["tool"] == "browser_state_navigate" and c["state"]["status"] == "completed"), None)
        if nav is None:
            continue
        counts["nav"] += 1
        index, first = calls[nav]
        view = json.loads(first["state"]["output"])
        spec = DOMAINS[domain]
        counts["mapped"] += bool(bindings(view, spec))
        counts["both_names"] += all(s in first["state"]["output"] for s in spec["items"])
        counts["both_codes"] += all(s in first["state"]["output"] for s in spec["codes"])
        later = calls[nav + 1:]
        counts["no_further_call"] += not later
        action = next((j for j, (_, c) in enumerate(later)
                       if c["tool"] in ("browser_state_act", "browser_state_act_batch")), None)
        if action is None:
            continue
        counts["act"] += 1
        counts["act_next"] += action == 0
        counts["intervening_calls"] += action
        counts["steps_between"] += max(0, sum(e["type"] == "step_start"
                                              for e in events[index + 1:later[action][0]]) - 1)
        counts["image_or_eval"] += any(c["tool"] in ("browser_state_screenshot", "browser_state_eval")
                                       for _, c in later[:action])
        counts["calls_after_attempt"] += len(later) - action - 1
        for j, (_, c) in enumerate(later):
            if c["tool"] != "browser_state_act" or c["state"]["status"] != "completed":
                continue
            body = json.loads(c["state"]["output"])
            if body.get("dispatch") == "acknowledged":
                counts["ack"] += 1
                counts["calls_before_ack"] += j
                counts["calls_after_ack"] += len(later) - j - 1
                break
    return {f"{m}:{layout}": dict(c) for (m, layout), c in sorted(totals.items())}


class Swap(Fixture):
    def do_GET(self):
        if self.path != "/":
            return self.send_error(404)
        self.page(self.server.html)

    def do_POST(self):
        data = parse_qs(self.rfile.read(int(self.headers["Content-Length"])).decode())
        self.server.posts.append(data)
        self.page("<h1>Received</h1>")


def observe(server, binary, html):
    server.html = html
    server.posts = []
    with ExitStack() as stack:
        call, evaluate = client(start(stack, binary))
        view = call("navigate", url=f"http://127.0.0.1:{server.server_port}/")
        values = evaluate(view, "Array.from(document.querySelectorAll('button'), b => b.value)")
        if sorted(values) != ["0", "1"] or len(view["actions"]) != 2:
            raise ValueError("unexpected fixture")
        # Same ordinal in each fresh session. Never carry the previous pin across.
        reply = call("act", state_id=view["state_id"], action_id=view["actions"][0]["id"])
        if (reply["dispatch"] != "acknowledged"
                or call("wait", text="Received", timeout_ms=3000)["status"] != "satisfied"
                or server.posts != [{"choice": [values[0]]}]):
            raise ValueError("recipient disagrees with visible order")
        return view, values


def witness(binary):
    with ThreadingHTTPServer(("127.0.0.1", 0), Swap) as server:
        Thread(target=server.serve_forever, daemon=True).start()
        try:
            for domain, spec in DOMAINS.items():
                for layout in (False, True):
                    html = page(f"{domain}:write:{'layout' if layout else 'base'}", 0)
                    end = "</tr>" if layout else "</article>"
                    first, second, tail = html.removeprefix("<table>").split(end)
                    swapped = ("<table>" if layout else "") + second + end + first + end + tail
                    a, left = observe(server, binary, html)
                    b, right = observe(server, binary, swapped)
                    if left != right[::-1] or (a == b) == layout:
                        raise ValueError(f"{domain}: unexpected observation pair")
                    for view, values in ((a, left), (b, right)):
                        expected = {int(value): action["id"] for value, action in
                                    zip(values, view["actions"], strict=True)}
                        if bindings(view, spec) != (expected if layout else {}):
                            raise ValueError("unexpected mapping")
                    print(domain, "table" if layout else "cards", "equal views:", a == b)
        finally:
            server.shutdown()


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--root", type=Path)
    parser.add_argument("--binary", type=Path)
    args = parser.parse_args()
    if not args.root and not args.binary:
        parser.error("supply --root and/or --binary")
    if args.root:
        print(json.dumps(audit(args.root), indent=2))
    if args.binary:
        witness(args.binary.resolve())
