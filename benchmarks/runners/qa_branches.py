"""Replay QA branch-context inventories against separately supplied experimental binaries."""
import argparse
from concurrent.futures import ThreadPoolExecutor
from hashlib import sha256
import json
from pathlib import Path
import random

from qa_decisions import DOMAINS, LABELS, MODELS, fixture, preflight, trial


def cards(domain, target, bug, homonyms):
    task, pages, prompt, expected = fixture(domain, target, bug, False)
    names = DOMAINS[domain]["items"]
    zh = domain.endswith("zh")
    blocks = []
    for i, block in enumerate(pages["/"].split("</article>")[:-1]):
        if homonyms:
            area = (["北区", "南区"] if zh else ["North", "South"])[i]
            qualified = f"{names[0]} ({area})"
            if i == target:
                prompt = prompt.replace(names[i], qualified)
            block = block.replace(names[i], names[0]).replace("</h2>", f"</h2><p>{area}</p>")
            path = f"/detail/{i}"
            pages[path] = pages[path].replace(names[i], qualified)
        block = block.replace("<article>", "<div><header>").replace("</h2>", "</h2></header><div>")
        block = block.replace("<a ", "<span hidden>DECOY H99</span><script>/*DECOY*/</script><a ")
        blocks.append(block + "</div></div>")
    if domain.startswith("books") ^ zh:
        blocks.reverse()
    title = "目录" if zh else "Directory"
    pages["/"] = f'<div><h1>{title}</h1>{"".join(blocks)}</div>'
    return task, pages, prompt, expected


def adverse(domain, target, bug, aside):
    task, pages, prompt, expected = cards(domain, target, bug, False)
    spec, label = DOMAINS[domain], LABELS[domain]
    for i, code in enumerate(spec["codes"]):
        alt = label + code[0] + "91"
        noise = (f'<aside>{spec["items"][1-i]} {alt}</aside>' if aside
                 else f'<div style="opacity:0">{alt}</div>')
        start = "<p>" + label + code
        pages["/"] = pages["/"].replace(start, noise + start)
    return task, pages, prompt, expected


CASES = [(d, r, r ^ int(d.endswith("zh")) ^ variant, variant)
         for d in LABELS for variant in range(2) for r in range(2)]
SERIES = {
    "cards": (cards, 561, ("base", "context", "address", "both")),
    "challenge": (adverse, 102, ("base", "context")),
    "guard": (adverse, 611, ("base", "raw", "filtered")),
}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("series", choices=SERIES)
    parser.add_argument("output", type=Path)
    parser.add_argument("binaries", type=Path, nargs="+")
    args = parser.parse_args()
    listing, seed, arms = SERIES[args.series]
    if len(arms) != len(args.binaries):
        parser.error("provide binaries in this order: " + ", ".join(arms))
    binaries = dict(zip(arms, (p.resolve() for p in args.binaries), strict=True))
    responses = preflight(binaries["base"])
    if any(preflight(binaries[a]) != responses for a in arms[1:]):
        parser.error("catalogs must be identical")
    root = args.output.resolve()
    root.mkdir(mode=0o700)
    cells = [(d, arm, r, b, variant, model) for d, r, b, variant in CASES
             for model in MODELS for arm in arms]
    random.Random(seed).shuffle(cells)
    encoded = json.dumps([listing(*c) for c in CASES], sort_keys=True, ensure_ascii=False,
                         separators=(",", ":")).encode()
    pin = dict(cells=cells, suite=sha256(encoded).hexdigest(), pre=responses,
               sha={a: sha256(b.read_bytes()).hexdigest() for a, b in binaries.items()})
    (root / "pin.json").write_text(json.dumps(pin))

    def run(i):
        cell = cells[i]
        return trial(root / str(i), cell, binaries[cell[1]], responses, listing=listing)

    with ThreadPoolExecutor(max_workers=4) as pool, (root / "rows.jsonl").open("x") as out:
        for row in pool.map(run, range(len(cells))):
            print(json.dumps(row), file=out, flush=True)


if __name__ == "__main__":
    main()
