"""Compare existing DOM hit candidates with a denser grid; never click grid points."""
import argparse
import json
import os
from pathlib import Path
import subprocess

from active_crash import CASES, INSTALL, target
from runtime_map import complex_panel
from temporal_probe import client


GRID = Path(__file__).with_suffix(".js").read_text()


def inspect(proc, url, menu, row, repeat):
    call, evaluate = client(proc)
    page = call("navigate", url=url, compact=True)
    row.update(at_root=page["url"] == url, title=page["title"][:60])
    if menu:
        label, field = CASES["MEDIA2"]
        action = target(call, page, label, False)
        if action is None or not row["at_root"]:
            return
        setup = INSTALL.replace("ARGS", json.dumps([label, field, "", True]))
        before = evaluate(page, setup)
        row["before"] = before
        if before.get("value") != "false" or not before["connected"]:
            return
    row["first"] = evaluate(page, GRID)
    if menu:
        result = call("act", state_id=page["state_id"], action_id=action,
                      operation="click", compact=True)
        row["dispatch"] = result["dispatch"]
        page = result["next"]
        row["after"] = evaluate(page, "crashSample()")
        row["opened"] = evaluate(page, GRID)
    page = call("observe", refresh=True)
    row["last"] = evaluate(page, GRID)
    if row["last"]["initial"]:
        row["reset"] = True
    if repeat:
        page = call("observe", refresh=True)
        row["third"] = evaluate(page, GRID)
        if row["third"]["initial"]:
            row["reset"] = True


if __name__ == "__main__":
    env = {k: v for k, v in os.environ.items() if not k.startswith("BROWSER_STATE_")}
    sites = dict(complex_panel())
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--repeat", choices=sites, help="three fresh passive three-sample sessions")
    repeat = parser.parse_args().repeat
    for name in ([repeat]*3 if repeat else [*sites, "menu1", "menu2"]):
        row = dict(site=name)
        menu = name not in sites
        try:
            with subprocess.Popen(["target/debug/state-harness"], stdin=-1, stdout=-1,
                                  text=True, env=env) as proc:
                inspect(proc, sites["MEDIA2" if menu else name], menu, row, repeat)
        except (ValueError, KeyError, RuntimeError, OSError, TypeError) as exc:
            row["error"] = type(exc).__name__
        print(json.dumps(row), flush=True)
