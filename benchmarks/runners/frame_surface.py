"""Local operator diagnostic: distinguish a shell match from an iframe edit."""
import html
import json
import subprocess
import sys

from identity_frames import fixture
from portal_drift import Portal
from temporal_probe import client, ToolError


CHILD = """<!doctype html><body hidden>
<h2>库存目录</h2><form>
<input readonly role="combobox" aria-controls="choices" aria-expanded="false"
 placeholder="选择颜色" onclick="this.setAttribute('aria-expanded','true');choices.hidden=false">
</form>
<table><tr><td>12</td><td><a href="#edit" onclick="event.preventDefault();if(event.isTrusted)editor.hidden=false">海蓝</a></td></tr></table>
<div id="choices" role="listbox" hidden>
<div role="option" onclick="if(event.isTrusted)document.querySelector('input').value='Blue'">
<span>B42</span> <span>蓝色</span></div></div>
<h2 hidden id="editor">编辑记录</h2></body>"""


class Shell(Portal):
    source = 'src="/child"'

    def do_GET(self):
        if self.path == "/child":
            self.page = CHILD
            self.path = "/"
        else:
            self.page = f"""<!doctype html><nav>库存目录</nav>
            <button onclick="frames[0].document.body.hidden=false">Mount</button>
            <iframe width="600" height="400" {self.source}></iframe>"""
        super().do_GET()


class Inline(Shell):
    source = f'srcdoc="{html.escape(CHILD)}"'


def run(proc, url, scoped_wait=False):
    call, evaluate = client(proc)
    call("navigate", url=url, compact=True)
    result = {}

    def rendered(selector):
        return evaluate(call("observe", refresh=False), f"""(() => {{
          const doc = document.querySelector('iframe').contentDocument;
          const el = doc.querySelector({json.dumps(selector)});
          return !!el && el.getClientRects().length > 0 && doc.body.innerText.includes(el.innerText);
        }})()""")

    def wait(text):
        return call("wait", text=text, timeout_ms=500)["status"]

    def projected(text):
        state = call("observe", refresh=False)
        return call("wait", state_id=state["state_id"], timeout_ms=700,
                    expect={"op": "exists", "text": text})["status"]

    def document_wait(text, disappears=False):
        state = call("observe", refresh=False)
        (anchor,) = find("海蓝", role="link", state_id=state["state_id"])
        return call("wait", text=text, state_id=state["state_id"], document_of=anchor["id"],
                    text_disappears=disappears, timeout_ms=500)["status"]

    def find(name, **kwargs):
        found = call("find", name=name, **kwargs)
        return [a for c in found["candidates"] for a in c["actions"] if name in a["name"]]

    def click(name, scoped=False):
        page = call("observe", refresh=True)
        pin = dict(state_id=page["state_id"])
        if scoped:
            controllers = find("选择颜色", role="combobox", **pin)
            if len(controllers) != 1:
                result["controllers"] = len(controllers)
                return
            pin["controlled_by"] = controllers[0]["id"]
        actions = find(name, **pin)
        result[name] = [(a["role"], a["kind"]) for a in actions]
        if len(actions) == 1 and actions[0]["kind"] == "click":
            result[name].append(call("act", action_id=actions[0]["id"], compact=True, **pin)["dispatch"])

    result["shell"] = wait("库存目录")
    result["link_before"] = rendered("a")
    result["before"] = wait("海蓝")
    result["before_projected"] = projected("海蓝")
    click("Mount")
    result["after"] = wait("海蓝")
    result["after_projected"] = projected("海蓝")
    result["disappeared"] = call("wait", text="海蓝", text_disappears=True, timeout_ms=500)["status"]
    result["link_after"] = rendered("a")
    if scoped_wait:
        result["local_link"] = document_wait("海蓝")
        result["local_disappeared"] = document_wait("海蓝", True)
        result["local_before"] = document_wait("编辑记录")
    click("选择颜色")
    try:
        click("蓝色", scoped=True)
    except ToolError as error:
        result["scope_error"] = error.text[:150]
    click("海蓝")
    result["editor_wait"] = wait("编辑记录")
    result["editor_projected"] = projected("编辑记录")
    result["editor_rendered"] = rendered("#editor")
    if scoped_wait:
        result["local_editor"] = document_wait("编辑记录")
    result["witness"] = evaluate(call("observe", refresh=True), """(() => {
      const doc = document.querySelector('iframe').contentDocument;
      return [doc.querySelector('input').value === 'Blue', !doc.querySelector('#editor').hidden];
    })()""")
    return result


if __name__ == "__main__":
    for handler in (Shell, Inline):
        with fixture(handler) as root:
            for binary in (arg for arg in sys.argv[1:] if arg != "--scoped"):
                with subprocess.Popen([binary], stdin=-1, stdout=-1, text=True) as proc:
                    print(handler.__name__, json.dumps(run(proc, root + "/", "--scoped" in sys.argv),
                                                       ensure_ascii=False))
