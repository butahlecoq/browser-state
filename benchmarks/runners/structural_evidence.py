"""Operator-only comparison of local heading evidence and actual recipients."""
import argparse
from collections import Counter
from contextlib import ExitStack
from http.server import ThreadingHTTPServer
from pathlib import Path
from threading import Thread
from urllib.parse import parse_qs

from catalog_chromium import Fixture
from catalog_relay import start
from robustness_cases import DOMAINS
from temporal_probe import client


# The fixture has two identically named native buttons. The probe sees no
# task text, expected names, form values, URLs, order convention or receipts.
PROBE = """(() => {
    const buttons = Array.from(document.querySelectorAll('button'));
    const headings = root => Array.from(root.querySelectorAll('h1,h2,h3,h4,h5,h6,[role=heading]'))
        .filter(h => h.getClientRects().length && getComputedStyle(h).visibility === 'visible')
        .map(h => h.innerText.trim()).filter(Boolean);
    return buttons.map(button => {
        let branch = button;
        while (branch.parentElement &&
               !buttons.some(b => b !== button && branch.parentElement.contains(b))) {
            branch = branch.parentElement;
        }
        const titles = headings(branch);
        const refs = (button.getAttribute('aria-describedby') || '').trim().split(/\\s+/).filter(Boolean);
        const described = refs.length === 1 ? document.getElementById(refs[0]) : null;
        const description = described?.innerText.trim() || null;
        const title = titles.length === 1 ? titles[0] : null;
        const external = !!button.form && !branch.contains(button.form);
        const conflict = refs.length > 0 && (!description || (title && description !== title));
        return {branch: title, description, guarded: external || conflict ? null : title};
    });
})()"""

SHAPES = ("adjacent", "paragraph", "wrapped", "outside", "second_heading",
          "shared", "description", "conflict", "external_form", "misleading", "hidden_swap")


def markup(spec, shape, reverse):
    order = (1, 0) if reverse else (0, 1)
    items = spec["items"]
    headings = [f'<h2 id="h{i}">{name}</h2>' for i, name in enumerate(items)]
    blocks = []
    for i in order:
        heading = headings[i]
        extra = f'<p>{spec["codes"][i]}</p>'
        attrs = ""
        if shape == "adjacent":
            extra = ""
        if shape == "second_heading":
            extra += f'<aside><h3>{items[1-i]}</h3></aside>'
        if shape in ("shared", "description"):
            heading = extra = ""
        if shape in ("description", "conflict"):
            ref = i if shape == "description" else 1 - i
            attrs = f' aria-describedby="h{ref}"'
        if shape == "external_form":
            attrs = f' form="f{1-i}"'
        if shape == "misleading":
            heading = headings[1-i]
        button = f'<button name="intent" value="select"{attrs}>{spec["button"]}</button>'
        form = f'<form id="f{i}" method="post" action="/{i}">{button}</form>'
        if shape == "wrapped":
            form = f"<div><div>{form}</div></div>"
        blocks.append(f"<article>{heading}{extra}{form}</article>")
    before = "".join(headings) if shape in ("shared", "description") else ""
    if shape == "outside":
        before = "<aside><h2>Other</h2></aside>"
    return before + "".join(blocks)


class Store(Fixture):
    def do_GET(self):
        if self.path != "/":
            return self.send_error(404)
        self.page(self.server.html)

    def do_POST(self):
        data = parse_qs(self.rfile.read(int(self.headers["Content-Length"])).decode())
        if self.path not in ("/0", "/1") or data != {"intent": ["select"]}:
            return self.send_error(400)
        self.server.records.append(int(self.path[1:]) ^ self.server.swap)
        self.page("<h1>Received</h1>")


def trial(binary, server, spec, shape, reverse):
    server.html = markup(spec, shape, reverse)
    server.swap = int(shape == "hidden_swap")
    server.records = []
    with ExitStack() as stack:
        call, evaluate = client(start(stack, binary))
        view = call("navigate", url=f"http://127.0.0.1:{server.server_port}/")
        controls = view["actions"]
        if [a["name"] for a in controls] != [spec["button"]] * 2:
            raise ValueError(f"{shape}: unexpected action inventory")
        evidence = evaluate(view, PROBE)
        hints = [dict(native=a.get("heading"), **e) for a, e in zip(controls, evidence, strict=True)]
        result = call("act", state_id=view["state_id"], action_id=controls[0]["id"])
        if (result["dispatch"] != "acknowledged"
                or call("wait", text="Received", timeout_ms=3000)["status"] != "satisfied"
                or len(server.records) != 1):
            raise ValueError(f"{shape}: incomplete dispatch or receipt")
        recipient, = server.records
        if recipient != int(reverse) ^ int(shape in ("external_form", "hidden_swap")):
            raise ValueError(f"{shape}: unexpected recipient")
        return view, hints, recipient


def run(binary):
    counts = {shape: Counter() for shape in SHAPES}
    with ThreadingHTTPServer(("127.0.0.1", 0), Store) as server:
        Thread(target=server.serve_forever, daemon=True).start()
        try:
            for spec in DOMAINS.values():
                for reverse in (False, True):
                    for shape in SHAPES:
                        view, hints, recipient = trial(binary, server, spec, shape, reverse)
                        if shape == "paragraph":
                            original = view, hints, recipient
                        if shape == "hidden_swap" and (view, hints, 1 - recipient) != original:
                            raise ValueError("hidden pair no longer indistinguishable")
                        for key, value in hints[0].items():
                            match = "absent" if value is None else (
                                "same" if value == spec["items"][recipient] else "different")
                            counts[shape][key, match] += 1
        finally:
            server.shutdown()
    print("shape native branch description guarded (same/different/absent)")
    for shape, c in counts.items():
        print(shape, *("/".join(str(c[key, k]) for k in ("same", "different", "absent"))
                       for key in ("native", "branch", "description", "guarded")))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    run(parser.parse_args().binary.resolve())
