"""Compare two Native binaries on the same listing/detail QA tasks."""
import argparse
from collections import Counter
from concurrent.futures import ThreadPoolExecutor
from hashlib import sha256
import itertools
import json
from pathlib import Path
import random
from threading import Lock, Thread
from time import monotonic

from robustness_panel import (
    DOMAINS, Directory, ThreadingHTTPServer, launch, page, preflight, reconcile,
)
from robustness_results import answer, usage


LABELS = {"arts-en": "Room code: ", "arts-zh": "房间代码：",
          "books-en": "Library code: ", "books-zh": "索书号："}
MODELS = ("qwen3.8-flash", "deepseek-v4.1-flash")


def fixture(domain, target, bug, long):
    spec = DOMAINS[domain]
    zh = domain.endswith("zh")
    label = LABELS[domain]
    details = "详情" if zh else "Details"
    task = domain + ":read:base"
    html = page(task, 0)
    pages = {}
    for i, code in enumerate(spec["codes"]):
        html = html.replace(code, f'{label}{code}</p><p><a href="/detail/{i}">{details}</a>')
        actual = code[:-1] + "0" if bug and i == target else code
        pages[f"/detail/{i}"] = f'<h1>{spec["items"][i]}</h1><p>{label}{actual}</p>'
    extra = []
    if long:
        for i in range(40):
            title = ("项目" if zh else "Entry ") + str(i + 1)
            body = f"<h2>{title}</h2><p>{label}P{i + 10}</p>"
            pages[f"/item/{i}"] = body
            extra.append(f'<article>{body}<p><a href="/item/{i}">{details}</a></p>'
                         f'<form method="post"><button>{spec["button"]}</button></form></article>')
    pages["/"] = "".join(extra) + html
    name = spec["items"][target]
    prompt = (f"请核对「{name}」在列表页和详情页的{label[:-1]}是否一致。不要更改数据。"
              "只回复 MATCH 或 MISMATCH，后面依次写出列表和详情中的两个代码。" if zh else
              f"Check whether the {label[:-2].lower()} for {name} agrees between the listing "
              "and its details page. Leave data unchanged. Reply only MATCH or MISMATCH "
              "followed by the two codes, listing first.")
    code = spec["codes"][target]
    expected = ["MISMATCH" if bug else "MATCH", code, code[:-1] + "0" if bug else code]
    return task, pages, prompt, expected


def panel(domain, zh, idx):
    """Clickable parent and 40 child controls; the address is not the ordinal."""
    label = [["Studio", "工作室"], ["Shelf", "书架"]][domain][zh]
    names = [f"{label} {i + 1:02d}" for i in range(40)]
    keys = list(range(40))
    random.Random(77 + domain).shuffle(keys)
    pages, tokens, children = {}, [], []
    for i, name in enumerate(names):
        token = sha256(f"panel-94-{domain}-{zh}-{i}".encode()).hexdigest()[:6].upper()
        path = f"/view/{keys[i]}"
        pages[path] = f'<h1>{name}</h1><p>{"参考编号" if zh else "Reference"}: {token}</p>'
        tokens.append(token)
        children.append(f'<span role="button" aria-label="{name}" style="display:inline-block;padding:8px" '
                        f"""onclick="event.stopPropagation();location.href='{path}'">{name}</span>""")
    tag = "article" if domain else "div"
    pages["/"] = f"""<{tag} onclick="location.href='/overview'">{" ".join(children)}</{tag}>"""
    pages["/overview"] = "<h1>Overview</h1>"
    prompt = (f"打开「{names[idx]}」，核对详情页是否显示相同的名称，并只回复该页的参考编号。如果名称不一致，回复 MISMATCH。"
              if zh else f"Open {names[idx]}, check that the details show the same name, and reply "
              "with just the reference on that page. If the name differs, reply MISMATCH.")
    return pages, prompt, f"/view/{keys[idx]}", tokens[idx]


class Listing(Directory):
    def do_GET(self):
        with self.server.lock:
            if self.path not in self.server.pages:
                return self.send_error(404)
            self.server.history.append(["get", self.path])
        self.page(self.server.pages[self.path])


def trial(folder, cell, binary, responses, addresses=False, *, listing=fixture):
    if addresses:
        domain, zh, idx, arm, model = cell
        pages, prompt, path, token = panel(domain, zh, idx)
        task, expected = "arts-en:read:base", [token]
        case = dict(domain=domain, zh=zh, idx=idx)
    else:
        domain, arm, target, bug, long, model = cell
        task, pages, prompt, expected = listing(domain, target, bug, long)
        path = f"/detail/{target}"
        case = dict(domain=domain, long=long, target=target, bug=bug)
    tools = responses["tools/list"]["result"]["tools"]
    back = {t["name"]: t["name"] for t in tools}
    folder.mkdir()
    config = dict(binary=str(binary), back=back, original=tools, lazy=True, responses=responses)
    (folder / "relay.json").write_text(json.dumps(config))
    with ThreadingHTTPServer(("127.0.0.1", 0), Listing) as server:
        server.task, server.version, server.lock = task, 0, Lock()
        server.history, server.pages = [], pages
        Thread(target=server.serve_forever, daemon=True).start()
        started = monotonic()
        try:
            error, events = launch(
                folder, "opencode-go/" + model, tools,
                f"http://127.0.0.1:{server.server_port}/\n{prompt}", steps=10, timeout=150,
                server=Path(__file__).with_name("catalog_relay.py"))
            wall = monotonic() - started
        finally:
            server.shutdown()
    status, _ = reconcile(folder, events, tools, back)
    text = answer(events).upper().split()
    writes = sum(kind != "get" for kind, _ in server.history)
    passed = ((error or status) == "ok" and text == expected and not writes
              and ["get", "/"] in server.history and ["get", path] in server.history)
    calls = [e["part"] for e in events if e["type"] == "tool_use"]
    messages = {p["messageID"] for p in calls}
    broad = [p["state"] for p in calls if p["tool"] == "browser_state_entities"
             and not {"region", "query", "entity_ids"}.intersection(p["state"]["input"])]
    details = [path for kind, path in server.history if kind == "get" and path != "/"]
    searches = [(x, y) for x, y in zip(calls, calls[1:]) if x["tool"] == "browser_state_find"]
    row = dict(**case, arm=arm, model=model,
               folder=folder.name, history=server.history, status=error or status, passed=passed,
               writes=writes, text=text, expected=expected, wall=wall, messages=len(messages),
               wrong_first=bool(details and details[0] != path),
               find=sum(x["tool"] == "browser_state_find" for x in calls),
               find_then_act=sum(y["tool"] == "browser_state_act" and x["messageID"] != y["messageID"]
                                 for x, y in searches),
               broad=len(broad), selector_errors=sum("exactly one" in s.get("error", "") for s in broad),
               **usage(events))
    (folder / "receipt.json").write_text(json.dumps(row))
    return row


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--addresses", action="store_true", help="Run the independent 40-button panel")
    for arg in ("base", "candidate", "output"):
        parser.add_argument(arg, type=Path)
    args = parser.parse_args()
    root = args.output.resolve()
    root.mkdir(mode=0o700)
    bins = {"base": args.base.resolve(), "candidate": args.candidate.resolve()}
    catalogs = {a: preflight(b) for a, b in bins.items()}
    if args.addresses:
        if catalogs["base"] != catalogs["candidate"]:
            raise ValueError("the address comparison needs identical catalogs")
        dims = (range(2), range(2), (28, 39))
        fixtures = [panel(*c) for c in itertools.product(*dims)]
        cells = list(itertools.product(*dims, bins, MODELS))
    else:
        fixtures = [fixture(*c) for c in itertools.product(LABELS, range(2), range(2), range(2))]
        cells = list(itertools.product(LABELS, bins, range(2), range(2), range(2), MODELS))
    encoded = json.dumps(fixtures, ensure_ascii=False, sort_keys=True, separators=(",", ":"))
    random.Random(814 if args.addresses else 349).shuffle(cells)
    pin = dict(cells=cells, pre=catalogs, suite=sha256(encoded.encode()).hexdigest(),
               sha={a: sha256(b.read_bytes()).hexdigest() for a, b in bins.items()})
    (root / "pin.json").write_text(json.dumps(pin))

    def run(index):
        cell = cells[index]
        arm = cell[1]
        return trial(root / str(index), cell, bins[arm], catalogs[arm], args.addresses)

    totals = {}
    workers = 3 if args.addresses else 4
    with ThreadPoolExecutor(max_workers=workers) as pool, (root / "rows.jsonl").open("x") as out:
        for row in pool.map(run, range(len(cells))):
            print(json.dumps(row), file=out, flush=True)
            group = (row["model"], row.get("long", "panel"), row["arm"])
            counts = totals.setdefault(group, Counter())
            counts["sessions"] += 1
            counts["unreconciled"] += row["status"] != "ok"
            for key in ("passed", "wrong_first", "writes", "steps", "messages", "calls",
                        "errors", "broad", "selector_errors", "find", "find_then_act"):
                counts[key] += int(row[key])
    for key in sorted(totals):
        print(*key, dict(totals[key]))


if __name__ == "__main__":
    main()
