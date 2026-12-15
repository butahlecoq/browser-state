"""One reversible pointer probe in a dedicated State or external Browse session."""
import argparse
import json
import os
import re
import subprocess

from active_crash import CASES, INSTALL, target
from runtime_map import complex_panel
from temporal_probe import ToolError, client


def snapshot_ref(snapshot, label):
    pattern = r'^\s*- button "' + re.escape(label) + r'"[^\n]*?\[ref=([ae]\d+)\b'
    refs = re.findall(pattern, snapshot, re.MULTILINE)
    return refs[0] if len(refs) == 1 else None


class Browse:
    def __init__(self, cli, url):
        self.cli = cli
        page = json.loads(cli("navigate", url))
        self.tab = page["tab"]
        self.url = page["url"]

    def call(self, tool, **args):
        return self.cli(tool, "--json", json.dumps(dict(tab=self.tab, **args)))

    def evaluate(self, expression):
        return json.loads(self.call("eval", expression=expression))

    def resolve(self, label):
        for mode in ({}, {"mode": "aria"}):
            ref = snapshot_ref(self.call("snapshot", find=label, context=0, **mode), label)
            if ref:
                return ref, mode.get("mode", "default")
        return None, "missing"

    def click(self, ref):
        return bool(json.loads(self.call("click", ref=ref)).get("clicked"))


class State:
    def __init__(self, proc, url):
        self.call, self.eval_page = client(proc)
        self.page = self.call("navigate", url=url, compact=True)
        self.url = self.page["url"]

    def evaluate(self, expression):
        return self.eval_page(self.page, expression)

    def resolve(self, label):
        return target(self.call, self.page, label, False), "find"

    def click(self, ref):
        result = self.call("act", state_id=self.page["state_id"], action_id=ref,
                           operation="click", compact=True)
        self.page = result["next"]
        return result["dispatch"]


def probe(driver, site, log):
    if driver.url != dict(complex_panel())[site]:
        log["stop"] = "redirect"
        return
    log["viewport"] = driver.evaluate("[innerWidth,innerHeight]")
    label, field = CASES[site]
    for undo in (False, True):
        if undo and site == "EDIT1":
            label = "Selection"
        step = log["return" if undo else "forward"] = {}
        ref, step["source"] = driver.resolve(label)
        if ref is None:
            return
        before = driver.evaluate(INSTALL.replace("ARGS", json.dumps([label, field, "", True])))
        step["before"] = before
        expected = "true" if undo and site != "EDIT1" else "false"
        if not before.get("connected") or before["value"] != expected:
            return
        try:
            step["reply"] = driver.click(ref)
        except RuntimeError as exc:
            if isinstance(exc, ToolError):
                step["error"] = exc.text[:500]
                if exc.text.startswith("{"):
                    error = json.loads(exc.text)
                    if error.get("error") == "target_obstructed" and error["dispatch"] == "not_sent":
                        step["obstruction"] = error
            else:
                step["error"] = str(exc)[:500]
        after = driver.evaluate("crashSample()")
        step["after"] = after
        if ("error" in step or step["reply"] not in (True, "acknowledged")
                or not after["connected"] or after["hits"] != 1 or after["other"]
                or after["value"] != ("false" if expected == "true" else "true")):
            return


def recover_menu(driver, log, escape=False):
    """Separate operator follow-up; never change the paired verdict."""
    step = log.get("return", {})
    if "obstruction" not in step and not any(s in step.get("error", "") for s in ("is on top", "covered by")):
        return
    status = """[crashSample(), document.querySelectorAll('dialog[open]').length,
                 !!document.activeElement?.closest('dialog[open]')]"""
    before, dialogs, focused = driver.evaluate(status)
    if (dialogs != 1 or not focused or not before["connected"] or before["value"] != "true"
            or before["hits"] or before["other"]):
        return
    recovery = log["recovery"] = {"before": before}
    dialog = (step.get("obstruction", {}).get("stored_context") or {}).get("dialog")
    if dialog:
        ref = target(driver.call, step["obstruction"], "إغلاق القائمة", False,
                     region=dialog["region"])
        recovery["source"] = "stored_dialog"
    else:
        ref, recovery["source"] = driver.resolve("إغلاق القائمة")
    if escape:
        recovery["pressed"] = json.loads(driver.call("press", key="Escape")).get("pressed")
    elif ref is not None:
        recovery["reply"] = driver.click(ref)
    recovery["after"] = driver.evaluate(status)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("site", choices=["MEDIA2", "DATA1", "LIST3", "EDIT1"])
    parser.add_argument("--browse", help="external CLI connected to a fresh dedicated profile")
    parser.add_argument("--recover", choices=["close", "escape"])
    args = parser.parse_args()
    if args.recover and (args.site != "MEDIA2" or (args.recover == "escape" and not args.browse)):
        parser.error("recovery requires MEDIA2; focused Escape requires Browse")

    def run(driver):
        probe(driver, args.site, row)
        if args.recover:
            recover_menu(driver, row, args.recover == "escape")

    url = dict(complex_panel())[args.site]
    row = dict(site=args.site, arm="browse" if args.browse else "state")
    try:
        if args.browse:
            def cli(*command):
                result = subprocess.run([args.browse, *command], capture_output=True,
                                        text=True, timeout=60)
                if result.returncode:
                    raise RuntimeError(result.stderr + result.stdout)
                return result.stdout

            run(Browse(cli, url))
        else:
            env = {k: v for k, v in os.environ.items() if not k.startswith("BROWSER_STATE_")}
            with subprocess.Popen(["target/debug/state-harness"], stdin=-1, stdout=-1,
                                  text=True, env=env) as proc:
                run(State(proc, url))
    except (ValueError, KeyError, RuntimeError, OSError, subprocess.TimeoutExpired) as exc:
        row["error"] = type(exc).__name__
    print(json.dumps(row))
