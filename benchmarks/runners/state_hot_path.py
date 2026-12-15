"""Release MCP A/B: fresh processes, fixed stored reads, then one full refresh."""
import argparse
import json
import os
from pathlib import Path
from statistics import median
import subprocess
from time import perf_counter_ns

from temporal_probe import client


PAGES = {
    "form": "https://www.selenium.dev/selenium/web/web-form.html",
    "python": "https://docs.python.org/3/library/index.html",
    "rust": "https://doc.rust-lang.org/1.85.0/std/vec/struct.Vec.html",
    "element": "https://element.eleme.io/#/en-US/component/date-picker",
    "flatpickr": "https://flatpickr.js.org/examples/",
    "prime": "https://primevue.dev/datatable/",
}
READS = {
    "text": {"name": "17"},
    "miss": {"name": "__missing__", "action": "click"},
    "links": {"role": "link"},
    "click": {"action": "click"},
}


def millis(start):
    return (perf_counter_ns() - start) / 1e6


def run(binary, url):
    env = {k: v for k, v in os.environ.items() if not k.startswith("BROWSER_STATE_")}
    with subprocess.Popen([binary], stdin=-1, stdout=-1, text=True, env=env) as proc:
        call, _ = client(proc)
        start = perf_counter_ns()
        page = call("navigate", url=url, compact=True)
        row = dict(navigate_ms=round(millis(start), 2), same_url=page["url"] == url,
                   coverage=page["envelope"]["coverage"], surface_bytes=len(page["surface"].encode()))
        answers = {}
        for key, args in READS.items():
            samples = []
            for _ in range(7):
                start = perf_counter_ns()
                answer = call("find", state_id=page["state_id"], **args)
                samples.append(millis(start))
                if answer != answers.setdefault(key, answer):
                    raise ValueError("stored answer changed")
            row[key] = [answer["matched"], round(median(samples), 3)]
        start = perf_counter_ns()
        fresh = call("observe", refresh=True)
        row.update(refresh_ms=round(millis(start), 2),
                   refresh_coverage=fresh["envelope"]["coverage"],
                   generations=fresh["state_id"] - page["state_id"])
        status = Path(f"/proc/{proc.pid}/status").read_text().splitlines()
        row["peak_kib"] = int(next(line for line in status if line.startswith("VmHWM:")).split()[1])
        return row, answers


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("baseline")
    parser.add_argument("candidate")
    parser.add_argument("pages", nargs="*")
    args = parser.parse_args()
    for key in args.pages or PAGES:
        baseline = None
        for arm in "ABBA":
            try:
                row, answers = run(args.baseline if arm == "A" else args.candidate, PAGES[key])
                if baseline is None and arm == "A":
                    baseline = answers
                if baseline is not None:
                    row["different"] = [k for k in READS if answers[k] != baseline[k]]
            except (OSError, ValueError, KeyError, RuntimeError) as error:
                row = {"error": type(error).__name__}
            print(json.dumps(dict(page=key, arm=arm, **row)), flush=True)
