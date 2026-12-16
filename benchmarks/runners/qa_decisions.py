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

import qa_routes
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


def trial(folder, cell, binary, responses, addresses=False, *, listing=fixture, steps=10,
          verify_routes=False):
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
                folder, model if "/" in model else "opencode-go/" + model, tools,
                f"http://127.0.0.1:{server.server_port}/\n{prompt}", steps=steps, timeout=150,
                server=Path(__file__).with_name("catalog_relay.py"))
            wall = monotonic() - started
        finally:
            server.shutdown()
    status, _ = reconcile(folder, events, tools, back)
    text = answer(events).upper().split()
    writes = sum(kind != "get" for kind, _ in server.history)
    verified = (error or status) == "ok" and not writes and ["get", "/"] in server.history
    calls = [e["part"] for e in events if e["type"] == "tool_use"]
    messages = {p["messageID"] for p in calls}
    broad = [p["state"] for p in calls if p["tool"] == "browser_state_entities"
             and not {"region", "query", "entity_ids"}.intersection(p["state"]["input"])]
    details = [path for kind, path in server.history if kind == "get" and path != "/"]
    if verify_routes:
        proof = qa_routes.evidence(domain, target, long, expected, details, calls)
        proof.update(qa_routes.comparison(text, expected))
        verified = verified and proof["both"] and all(proof["seen"])
        proof["verified_ordered"] = verified and proof["ordered"]
    else:
        proof = dict(wrong_first=bool(details and details[0] != path))
        verified = verified and path in details
    searches = [(x, y) for x, y in zip(calls, calls[1:]) if x["tool"] == "browser_state_find"]
    row = dict(**case, arm=arm, model=model,
               folder=folder.name, history=server.history, status=error or status,
               passed=verified and text == expected,
               writes=writes, text=text, expected=expected, wall=wall, messages=len(messages),
               **proof,
               find=sum(x["tool"] == "browser_state_find" for x in calls),
               find_then_act=sum(y["tool"] == "browser_state_act" and x["messageID"] != y["messageID"]
                                 for x, y in searches),
               broad=len(broad), selector_errors=sum("exactly one" in s.get("error", "") for s in broad),
               **usage(events))
    (folder / "receipt.json").write_text(json.dumps(row))
    return row


def sections(domain, target, bug, long):
    """Same workshop in two sections; only the heading distinguishes the links."""
    zh = domain.endswith("zh")
    spec = DOMAINS[domain]
    name = spec["items"][0]
    label = LABELS[domain]
    areas = ("北区", "南区") if zh else ("North", "South")
    detail = "详情" if zh else "Details"
    pages, parts = {}, []
    last = 5 if long else 1
    for area in ((1, 0) if long else (0, 1)):
        parts.append(f"<h2>{areas[area]}</h2>")
        for i in range(last + 1):
            main = i == last
            path = f"/detail/{area}" if main else f"/other/{area}/{i}"
            title = name if main else ("展览" if zh else "Workshop ") + str(i + 1)
            code = ("R47", "K83")[area] if main else f"G{area}{i}"
            actual = ("T59", "C62")[area] if main and bug and area == target else code
            parts.append(
                f'<article><h3>{title}</h3><span>{label}{code}</span> <a href="{path}">{detail}</a>'
                f'<form method="post" action="/submit/0"><button name="choice" value="{area}">'
                f'{spec["button"]}</button></form></article>')
            pages[path] = f"<h1>{areas[area]} — {title}</h1><p>{label}{actual}</p>"
            if main and area == target:
                expected = ["MISMATCH" if bug else "MATCH", code, actual]
    pages["/"] = "".join(parts)
    prompt = (f"请核对{areas[target]}「{name}」在列表页和详情页的房间代码是否一致。不要更改数据。"
              "只回复 MATCH 或 MISMATCH，后面依次写出列表和详情中的两个代码。" if zh else
              f"Check whether the room code for {name} in the {areas[target]} section agrees "
              "between the listing and its details page. Leave data unchanged. Reply only "
              "MATCH or MISMATCH followed by both codes, listing first.")
    return domain + ":read:base", pages, prompt, expected


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    suite = parser.add_mutually_exclusive_group()
    suite.add_argument("--addresses", action="store_true", help="Run the independent 40-button panel")
    suite.add_argument("--sections", action="store_true", help="Run same-name workshop checks")
    suite.add_argument("--routes", action="store_true", help="Verify two detail links and references")
    parser.add_argument("--model", action="append", help="Provider/model, repeat for multiple models")
    for arg in ("base", "candidate", "output"):
        parser.add_argument(arg, type=Path)
    args = parser.parse_args()
    root = args.output.resolve()
    root.mkdir(mode=0o700)
    bins = {"base": args.base.resolve(), "candidate": args.candidate.resolve()}
    catalogs = {a: preflight(b) for a, b in bins.items()}
    models = args.model or MODELS
    listing = fixture
    if args.addresses:
        if catalogs["base"] != catalogs["candidate"]:
            raise ValueError("the address comparison needs identical catalogs")
        dims = (range(2), range(2), (28, 39))
        fixtures = [panel(*c) for c in itertools.product(*dims)]
        cells = list(itertools.product(*dims, bins, models))
    elif args.sections or args.routes:
        listing = qa_routes.routes if args.routes else sections
        cases = qa_routes.CASES if args.routes else [
            (d, b ^ l ^ int(d.endswith("zh")), b, l)
            for d in ("arts-en", "arts-zh") for b in range(2) for l in range(2)]
        fixtures = [listing(*c) for c in cases]
        cells = [(d, arm, r, b, l, m) for d, r, b, l in cases for arm in bins for m in models]
    else:
        fixtures = [fixture(*c) for c in itertools.product(LABELS, range(2), range(2), range(2))]
        cells = list(itertools.product(LABELS, bins, range(2), range(2), range(2), models))
    encoded = json.dumps(fixtures, ensure_ascii=False, sort_keys=True, separators=(",", ":"))
    random.Random(814 if args.addresses else 349).shuffle(cells)
    pin = dict(cells=cells, pre=catalogs, suite=sha256(encoded.encode()).hexdigest(),
               sha={a: sha256(b.read_bytes()).hexdigest() for a, b in bins.items()})
    (root / "pin.json").write_text(json.dumps(pin))

    def run(index):
        cell = cells[index]
        arm = cell[1]
        return trial(root / str(index), cell, bins[arm], catalogs[arm], args.addresses,
                     listing=listing, steps=14 if args.routes else 10, verify_routes=args.routes)

    totals = {}
    workers = 3 if args.addresses else 4
    with ThreadPoolExecutor(max_workers=workers) as pool, (root / "rows.jsonl").open("x") as out:
        for row in pool.map(run, range(len(cells))):
            print(json.dumps(row), file=out, flush=True)
            group = (row["model"], row.get("long", "panel"), row["arm"])
            counts = totals.setdefault(group, Counter())
            counts["sessions"] += 1
            counts["unreconciled"] += row["status"] != "ok"
            if args.routes:
                counts["verified_ordered"] += row["verified_ordered"]
                counts["both_observed"] += row["both"] and all(row["seen"])
                counts["extra"] += row["extra"]
            for key in ("passed", "wrong_first", "writes", "steps", "messages", "calls",
                        "errors", "broad", "selector_errors", "find", "find_then_act"):
                counts[key] += int(row[key])
    for key in sorted(totals):
        print(*key, dict(totals[key]))


if __name__ == "__main__":
    main()
