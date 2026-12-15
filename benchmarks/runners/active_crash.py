"""Operator-only reversible live actions for #283. No model or task verdict."""
import argparse
import json
import os
import subprocess
import time

from runtime_map import complex_panel
from temporal_probe import ToolError, client


CASES = {
    "SHOP3": ("キーワード検索", "value"),
    "MEDIA2": ("فتح القائمة", "aria-expanded"),
    "DATA1": ("How do you know?", "aria-expanded"),
    "LIST3": ("Toggle login menu", "aria-expanded"),
    "EDIT1": ("Rectangle", "aria-pressed"),
}
TEXT = "notebook"

# Observe trusted input at the original object even across open shadow roots.
INSTALL = """(([label, field, text, rendered]) => {
  const fill = field === 'value';
  const found = [];
  function visit(root) {
    for (const n of root.querySelectorAll('*')) {
      if (n.shadowRoot) visit(n.shadowRoot);
      if (n.matches(fill ? 'input[type=search]' : 'button') &&
          (!rendered || (n.offsetWidth && n.offsetHeight)) &&
          (n.getAttribute('aria-label') || n.placeholder || n.textContent.trim()) === label)
        found.push(n);
    }
  }
  visit(document);
  if (found.length !== 1) return {matches:found.length};
  const n = found[0];
  globalThis.crashTarget = n;
  let hits = 0, other = 0;
  const event = fill ? 'input' : 'click';
  window.addEventListener(event, e => {
    if (e.isTrusted) {
      if (e.composedPath().includes(n)) hits++; else other++;
    }
  }, true);
  globalThis.crashSample = () => {
    const r = n.getBoundingClientRect(), x=r.x+r.width/2, y=r.y+r.height/2;
    let hit = document.elementFromPoint(x,y);
    while (hit?.shadowRoot) {
      const child = hit.shadowRoot.elementFromPoint(x,y);
      if (!child || hit === child) break;
      hit = child;
    }
    const value = fill ? (n.value === '' ? 'empty' : n.value === text ? 'set' : 'other')
                       : n.getAttribute(field);
    return {connected:n.isConnected, center:n.contains(hit), value, hits, other};
  };
  return crashSample();
})(ARGS)"""


def target(call, page, label, fill, *, region=None):
    role, kind = ("textbox", "fill") if fill else ("button", "click")
    scope = {} if region is None else {"region": region}
    view = call("find", name=label, role=role, action=kind, **scope)
    if view["state_id"] != page["state_id"] or view["matched"] != 1:
        return None
    ids = [a["id"] for c in view["candidates"] for a in c["actions"]
           if (a["role"], a["kind"], a["name"]) == (role, kind, label)]
    return ids[0] if len(ids) == 1 else None


def baseline_ok(before, live, expected, diagnostic):
    if not live.get("connected") or live["value"] != expected:
        return False
    # In the obstruction diagnostic only, let preparation adjudicate hit drift.
    if diagnostic:
        live = dict(live, center=before["center"])
    return before == live


def run(proc, site, delay, log, diagnostic=False):
    call, evaluate = client(proc)
    label, field = CASES[site]
    fill = field == "value"
    url = dict(complex_panel())[site]
    page = call("navigate", url=url, compact=True)
    log["initial"] = page["total_actions"]
    for undo in (False, True):
        step = log["undo" if undo else "forward"] = {}
        if undo and site == "EDIT1":
            label = "Selection"
        action = target(call, page, label, fill)
        if action is None and not undo:
            page = call("observe", refresh=True)
            step["refreshed"] = True
            action = target(call, page, label, fill)
        if action is None or page["url"] != url:
            step["stop"] = "missing unique action or changed URL"
            return
        if site == "EDIT1":
            step["canvas_roles"] = call("find", role="canvas")["matched"]
        params = [label, field, TEXT, diagnostic]
        before = evaluate(page, INSTALL.replace("ARGS", json.dumps(params)))
        step["before"] = before
        if delay and not undo:
            time.sleep(delay)
        live = evaluate(page, "crashSample()") if "connected" in before else before
        step["live"] = live
        expected = ("set" if undo else "empty") if fill else (
            "true" if undo and site != "EDIT1" else "false")
        if not baseline_ok(before, live, expected, diagnostic):
            step["stop"] = "unconfirmed baseline or drift"
            return
        args = dict(state_id=page["state_id"], action_id=action, compact=True,
                    operation="fill" if fill else "click")
        if fill:
            args["value"] = "" if undo else TEXT
        start = time.monotonic()
        try:
            result = call("act", **args)
        except ToolError:
            step["after_error"] = evaluate(call("observe", refresh=False), "crashSample()")
            raise
        step.update(ms=round(1000*(time.monotonic()-start)), dispatch=result["dispatch"],
                    effect=result["effect"])
        if diagnostic:
            step["capture_error"] = bool(result.get("capture_error"))
        page = result.get("next") or call("observe", refresh=False)
        after = evaluate(page, "crashSample()")
        step["after"] = after
        goal = ("empty" if undo else "set") if fill else (
            "false" if undo and site != "EDIT1" else "true")
        if (result["dispatch"] != "acknowledged" or not after["connected"]
                or not after["hits"] or after["other"] or after["value"] != goal):
            return
        if not undo and page["state_id"] != args["state_id"]:
            try:
                call("act", **args)
            except ToolError as exc:
                error = json.loads(exc.text)
                log["stale"] = (error.get("request_executed") is False
                                and "not the current state" in error.get("error", "")
                                and evaluate(page, "crashSample()") == after)
                if not log["stale"]:
                    return
            else:
                log["stale"] = False
                return


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--diagnostic", action="store_true")
    diagnostic = parser.parse_args().diagnostic
    env = {k: v for k, v in os.environ.items() if not k.startswith("BROWSER_STATE_")}
    for delay in (0, 3):
        for site in (("MEDIA2", "SHOP3") if diagnostic else CASES):
            row = dict(site=site, delay=delay)
            try:
                with subprocess.Popen(["target/debug/state-harness"], stdin=-1, stdout=-1,
                                      text=True, env=env) as proc:
                    run(proc, site, delay, row, diagnostic)
            except ToolError as exc:
                row["error"] = str(exc)
                row["detail"] = exc.text[:160]
            except (ValueError, KeyError, RuntimeError, OSError) as exc:
                row["error"] = type(exc).__name__
            print(json.dumps(row), flush=True)
