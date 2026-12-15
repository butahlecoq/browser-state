"""Operator conformance: local controlled mutations, separate public observations."""
import argparse
from contextlib import contextmanager
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
import os
import re
import subprocess
from threading import Thread

from pointer_pair import Browse, State
from temporal_probe import ToolError


IDENTITY = """<!doctype html><title>Identity</title>
<div><a href="#original">Details</a></div>
<div><a href="#other">Other</a></div>
<script>
const original = document.querySelector('a');
document.addEventListener('click', e => {
  e.preventDefault();
  if (e.isTrusted) document.title = JSON.stringify([e.target === original,
    e.target.textContent, e.target.hash]);
});
</script>"""
CHANGES = {
    "move": "n.style.marginLeft='260px'",
    "clone": "n.replaceWith(n.cloneNode(true))",
    "destination": "n.href='#changed'",
    "reorder": "document.body.prepend(n.parentNode.nextElementSibling)",
    "rename": "n.textContent='Changed'",
}
CHILD = """<!doctype html><title>Child</title>
<input aria-label="Note"><button>Mark</button>
<script>
for (const kind of ['input','click']) document.addEventListener(kind, e => {
  if (!e.isTrusted) return;
  if (kind==='input' || e.target.localName==='button')
    parent.postMessage([kind,document.querySelector('input').value], '*');
});
</script>"""
FRAMES = ("same", "cross", "overlay")
PUBLIC = {
    "selenium": ("https://www.selenium.dev/selenium/web/iframes.html",
                 "Hello there", "button", "click"),
    "tryit": ("https://www.w3schools.com/html/tryit.asp?filename=tryhtml_form_submit",
              "First name:", "textbox", "fill"),
}
MAPS = "https://www.libreriadesnivel.com/mapas/"


class Fixture(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def do_GET(self):
        if self.path == "/child":
            html = CHILD
        elif self.path == "/identity":
            html = IDENTITY
        elif self.path[1:] in FRAMES:
            host = "localhost" if self.path == "/cross" else "127.0.0.1"
            html = f"""<!doctype html><title>Frame</title>
            <iframe style="margin:100px" src="http://{host}:{self.server.server_port}/child"></iframe>
            <script>const events=[];
            function record(data) {{
              events.push(data);
              document.documentElement.dataset.events=JSON.stringify(events);
            }}
            document.documentElement.dataset.events='[]';
            onmessage=e=>{{if(e.source===frames[0])record(e.data)}};
            onclick=e=>{{if(e.isTrusted)record(['parent'])}}</script>"""
            if self.path == "/overlay":
                html += '<div style="position:fixed;inset:0;background:white"></div>'
        else:
            self.send_error(404)
            return
        self.send_response(200)
        self.send_header("Content-Type", "text/html;charset=utf-8")
        self.end_headers()
        self.wfile.write(html.encode())


@contextmanager
def fixture(handler=Fixture):
    with ThreadingHTTPServer(("127.0.0.1", 0), handler) as server:
        thread = Thread(target=server.serve_forever, daemon=True)
        thread.start()
        try:
            yield f"http://127.0.0.1:{server.server_port}"
        finally:
            server.shutdown()
            thread.join()


def resolve(driver, label, role, kind, option=None):
    if isinstance(driver, Browse):
        pattern = rf'^\s*- {role} "{re.escape(label)}"[^\n]*?\[ref=((?:f\d+)?[ae]\d+)\b'
        for mode in ({}, {"mode": "aria"}):
            text = driver.call("snapshot", find=label, context=0, **mode)
            refs = re.findall(pattern, text, re.MULTILINE)
            if len(refs) == 1:
                return refs[0], option, mode.get("mode", "default")
        return None
    view = driver.call("find", role=role, action=kind, name=label)
    if view["state_id"] != driver.page["state_id"] or view["matched"] != view["shown"]:
        return None
    ids = [a["id"] for c in view["candidates"] for a in c["actions"]
           if (a["role"], a["name"], a["kind"]) == (role, label, kind)]
    if len(ids) != 1:
        return None
    value = None
    if option:
        choices = [o["value"] for item in view.get("select_arguments", {}).get("items", [])
                   if item["action_id"] == ids[0] for o in item["choices"] if o["label"] == option]
        if len(choices) != 1:
            return None
        value = choices[0]
    return ids[0], value, "find"


def attempt(driver, address, kind):
    if address is None:
        return {"source": "missing"}
    ref, value, source = address
    step = {"source": source}
    try:
        if kind == "click":
            step["reply"] = driver.click(ref)
        elif isinstance(driver, Browse):
            args = dict(value="sample") if kind == "fill" else dict(values=value, by="label")
            step["reply"] = driver.call(kind, ref=ref, **args)[:100]
        else:
            result = driver.call("act", state_id=driver.page["state_id"], action_id=ref,
                                 operation=kind, value="sample" if kind == "fill" else value,
                                 compact=True)
            step["reply"] = result["dispatch"]
            step["effect"] = result["effect"]
            if result.get("next"):
                driver.page = result["next"]
    except RuntimeError as exc:
        step["error"] = (exc.text if isinstance(exc, ToolError) else str(exc))[:200]
    return step


def identity(driver, case, row):
    address = resolve(driver, "Details", "link", "click")
    if address is None:
        row["missing"] = True
        return
    row["changed"] = driver.evaluate(
        "(()=>{const n=document.querySelector('a');" + CHANGES[case] +
        ";return [n.isConnected,n.hash,n.textContent,n.getBoundingClientRect().x,n.parentNode?.previousElementSibling?.localName]})()")
    row["old"] = attempt(driver, address, "click")
    row["witness"] = driver.evaluate("document.title")
    if case == "clone" and row["witness"] == "Identity" and "error" in row["old"]:
        # Inspect availability, never repeat the write.
        if isinstance(driver, State):
            driver.page = driver.call("observe", refresh=True)
        fresh = resolve(driver, "Details", "link", "click")
        row["fresh_lookup"] = fresh is not None


def inspect(driver, case, row):
    row["viewport"] = driver.evaluate("[innerWidth,innerHeight]")
    if isinstance(driver, State):
        row["coverage"] = driver.page["envelope"]["coverage"]
        row["issues"] = sorted({s.split(":")[0] for s in driver.page["issues"]})
    if case in CHANGES:
        identity(driver, case, row)
    elif case in FRAMES:
        for kind, label, role in [("fill", "Note", "textbox"), ("click", "Mark", "button")]:
            address = resolve(driver, label, role, kind)
            row[kind] = attempt(driver, address, kind)
            row[kind]["events"] = driver.evaluate("JSON.parse(document.documentElement.dataset.events)")
    elif case in PUBLIC:
        _, label, role, kind = PUBLIC[case]
        address = resolve(driver, label, role, kind)
        row["source"] = address[2] if address else "missing"
        check = "n.value==='Hello there'" if case == "selenium" else "n.name==='fname'"
        row["child_present"] = driver.evaluate(
            "[...document.querySelectorAll('iframe')].some(f =>"
            "[...f.contentDocument?.querySelectorAll('input') || []].some(n =>" + check + "))")
    else:
        maps(driver, row)


def maps(driver, row):
    row["initial"] = driver.evaluate("""(() => {
          const nodes = [...document.querySelectorAll('select')];
          globalThis.pairFields = ['Zona:', 'Subzona:'].map(label =>
            nodes.filter(n=>n.labels?.[0]?.textContent.trim()===label));
          return pairFields.map(group=>group.map(n=>n.options.length));
        })()""")
    if any(len(group) != 1 for group in row["initial"]):
        return
    for label, option in [("Zona:", "España"), ("Subzona:", "Pirineos")]:
        address = resolve(driver, label, "combobox", "select", option)
        row[label] = attempt(driver, address, "select")
        row[label]["live"] = driver.evaluate("""pairFields.map(([n]) =>
          [n.isConnected,n.options.length,n.selectedOptions[0]?.label,
           [...n.options].some(o=>o.label==='Pirineos')])""")
        live = row[label]["live"]
        if ("error" in row[label] or not address or not all(n[0] for n in live)
                or live[0][2] != "España"):
            return


@contextmanager
def browser(cli, url):
    if cli:
        yield Browse(cli, url)
    else:
        env = {k: v for k, v in os.environ.items() if not k.startswith("BROWSER_STATE_")}
        with subprocess.Popen(["target/debug/state-harness"], stdin=-1, stdout=-1,
                              text=True, env=env) as proc:
            yield State(proc, url)


def run(case, root, cli=None):
    if case in CHANGES:
        url = root + "/identity"
    elif case in FRAMES:
        url = root + "/" + case
    else:
        url = MAPS if case == "maps" else PUBLIC[case][0]
    row = dict(case=case, arm="browse" if cli else "state")
    try:
        with browser(cli, url) as driver:
            if driver.url == url:
                inspect(driver, case, row)
            else:
                row["redirect"] = True
    except (ValueError, KeyError, RuntimeError, OSError, subprocess.TimeoutExpired) as exc:
        row["error"] = type(exc).__name__
    return row


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("case", choices=[*CHANGES, *FRAMES, *PUBLIC, "maps"])
    parser.add_argument("--browse", help="stock CLI on fresh dedicated profile")
    args = parser.parse_args()

    def external(*command):
        p = subprocess.run([args.browse, *command], capture_output=True, text=True, timeout=60)
        if p.returncode:
            raise RuntimeError(p.stderr + p.stdout)
        return p.stdout

    with fixture() as base:
        print(json.dumps(run(args.case, base, external if args.browse else None)))
