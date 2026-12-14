#!/usr/bin/env python3
"""Passive operator diagnostic: no page edits, dispatch retries or task scoring."""
import argparse
from collections import Counter
import json
import os
from pathlib import Path
import subprocess
import time
from urllib.parse import urlsplit

from decision_exposure import calls
from temporal_probe import client


SAMPLE = """(() => {
  const initial = !globalThis.qaCohort;
  const nodes = globalThis.qaCohort ??= Array.from(document.querySelectorAll(
    'a[href],button,input,textarea,select,[role=button]')).slice(0,512).map(n => ({n}));
  return {initial, frames: frames.length, ready: document.readyState,
    lang: document.documentElement.lang, dir: getComputedStyle(document.documentElement).direction,
    canvases: document.querySelectorAll('canvas').length,
    shadow: Array.from(document.querySelectorAll('*')).filter(n => n.shadowRoot).length,
    rows: nodes.map(item => {
      const {n} = item;
      if (!n.isConnected) return null;
      const {x,y,width:w,height:h} = n.getBoundingClientRect();
      const cx=x+w/2, cy=y+h/2;
      const center = w>0 && h>0 && cx>=0 && cy>=0 && cx<innerWidth && cy<innerHeight;
      const hit = center && n.contains(document.elementFromPoint(cx,cy));
      const key = JSON.stringify([x,y,w,h,n.matches(':disabled'),center,hit]);
      if (initial) item.key = key;
      return Number(center) + 2*Number(hit) + 4*Number(item.key !== key);
    })};
})()"""


def cohort(samples):
    if not samples[0]["initial"] or any(s["initial"] for s in samples[1:]):
        return {"reset": True}
    counts = Counter(lost_hit=0)
    for row in zip(*(s["rows"] for s in samples), strict=True):
        first = row[0]
        if first is None:
            continue
        counts["tracked"] += 1
        counts["disconnected"] += int(None in row)
        counts["changed"] += int(any(r != first for r in row[1:]))
        counts["initial_centers"] += int(bool(first & 1))
        counts["initial_misses"] += int(first == 1)
        if first & 2:
            for later in row[1:]:
                if later is None:
                    counts["lost_detached"] += 1
                elif not (later & 1):
                    counts["lost_no_center"] += 1
                elif not (later & 2):
                    counts["lost_center_miss"] += 1
                else:
                    continue
                counts["lost_hit"] += 1
                break
        if row[1] == first:
            counts["equal_pair"] += 1
            counts["later_changed"] += int(any(r != first for r in row[2:]))
    return dict(counts)


def inspect(proc, url, via):
    call, evaluate = client(proc)
    result = {"samples": []}
    if via:
        before = call("navigate", url=via, compact=True)
        result["via_frames"] = evaluate(before, "frames.length")
    samples = []
    start = time.monotonic()
    for i in range(6):
        begin = time.monotonic()
        page = call("observe", refresh=True) if i else call("navigate", url=url, compact=True)
        end = time.monotonic()
        live = evaluate(page, SAMPLE)
        samples.append(live)
        result["samples"].append(dict(
            ms=round((end-begin)*1000), elapsed=round((time.monotonic()-start)*1000),
            title=page["title"][:80],
            same_host=urlsplit(page["url"]).hostname == urlsplit(url).hostname,
            at_root=urlsplit(page["url"])._replace(fragment="") == urlsplit(url)._replace(fragment=""),
            coverage=page["envelope"]["coverage"], dirty=bool(page["dirty_scopes"]),
            frames=live["frames"], ready=live["ready"],
            lang=live["lang"], direction=live["dir"], canvases=live["canvases"],
            shadow_hosts=live["shadow"],
            issues=Counter(s.split(":")[0] for s in page["issues"]),
            choices=sum(len(c.get("choices", [])) for c in page.get("controls", [])),
            actions=page["total_actions"]))
    result["cohort"] = cohort(samples)
    return result


def historical(path):
    totals = Counter()
    for cell in json.loads((path / "summary.json").read_text()):
        if cell["arm"] != "state" or not cell.get("result"):
            continue
        totals["sessions"] += 1
        kinds = set()
        with Path(cell["result"]["raw"]).open() as raw:
            for call in calls(map(json.loads, raw)):
                view = call.result or {}
                page = view.get("next", view)
                if page and "issues" in page and "observation_id" in page:
                    totals["receipts"] += 1
                    kinds.update(issue.split(":")[0] for issue in page["issues"])
        totals.update(kinds)
    return totals


def panel():
    tasks = Path(__file__).resolve().parents[1] / "tasks"
    for suite, ids in [("goals-domains-v1", None), ("qa-combined-v2", {"QA15", "QA22"}),
                       ("qa-zh-v1", {"ZH3"}), ("live-feedback-combined-v3", {"LF1", "LF2", "LF6"})]:
        for task in json.loads((tasks / (suite + ".json")).read_text())["tasks"]:
            if ids is None or task["id"] in ids:
                yield task["id"], task["root"]


def complex_panel():
    path = Path(__file__).resolve().parents[1] / "runtime/complex-v1.json"
    for site in json.loads(path.read_text())["sites"]:
        yield site["id"], site["url"]


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, default=Path("target/debug/state-harness"))
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--history", action="store_true")
    mode.add_argument("--archive", type=Path)
    mode.add_argument("--complex", action="store_true", help="probe the separate complex-v1 inventory")
    parser.add_argument("--only", nargs="+", help="select site IDs for an independent diagnostic")
    args = parser.parse_args()
    if args.archive:
        if args.only:
            parser.error("--only selects live sites, not archives")
        for path in sorted(args.archive.glob("*/summary.json")):
            print(path.parent.name, json.dumps(historical(path.parent)))
    else:
        env = {k: v for k, v in os.environ.items() if not k.startswith("BROWSER_STATE_")}
        routes = [(name, url, None) for name, url in (complex_panel() if args.complex else panel())]
        if args.history:
            url = dict(panel())["QA15"]
            routes = [("direct", url, None)] + [
                (route, url, "https://the-internet.herokuapp.com/" + route)
                for route in ("iframe", "nested_frames")]
        if args.only:
            missing = set(args.only) - {name for name, _, _ in routes}
            if missing:
                parser.error(f"unknown site IDs: {sorted(missing)}")
            routes = [r for r in routes if r[0] in args.only]
        for name, url, via in routes:
            try:
                with subprocess.Popen([args.binary], stdin=-1, stdout=-1, text=True, env=env) as proc:
                    data = inspect(proc, url, via)
            except (ValueError, KeyError, RuntimeError, OSError) as exc:
                data = {"unavailable": type(exc).__name__}
            print(json.dumps({"case": name, **data}), flush=True)
