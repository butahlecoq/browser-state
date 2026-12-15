"""Operator-only transition evidence. Observers never supply action refs."""
import json
import re
import argparse
import subprocess

from identity_frames import Browse, attempt, browser, fixture, resolve
from portal_drift import Portal


CASES = ("inline", "move", "clone", "new", "parallel", "foreign", "redirect", "calendar")

# One same-document before/after pair. Keep original parents: walking the
# current tree after reparenting cannot recover a previous common ancestor.
PIN = """(() => {
  const field = FIELD;
  if (!field) throw Error('missing opener');
  const shown = n => !!n.getClientRects().length &&
    n.checkVisibility({visibilityProperty:true,opacityProperty:true});
  const before = new Map([...document.body.querySelectorAll('*')].map(n =>
    [n,{parent:n.parentElement,shown:shown(n)}]));
  globalThis.regionPair = {before,field,shown};
  return [field.readOnly,field.hasAttribute('aria-controls'),shown(field)];
})()"""

DIFF = """(() => {
  const {before,field,shown} = globalThis.regionPair;
  const visible = new Set([...document.body.querySelectorAll('*')].filter(shown));
  const added = new Set([...visible].filter(n=>!before.get(n)?.shown));
  const roots = [...added].filter(n=>!added.has(n.parentElement));
  const chain = n => {
    const path=[];
    for (;n && n!==document.body;n=before.get(n)?.parent) path.push(n);
    return path;
  };
  const path=chain(field);
  return {retained:field.isConnected,focused:document.activeElement===field,
    count:roots.length,roots:roots.slice(0,12).map(n=>{
      const old=before.get(n);
      const common=old && chain(n).find(a=>path.includes(a));
      return {kind:!old?'new':old.parent===n.parentElement?'inline':'moved',
        shared:!!common, distance:common?path.indexOf(common)+chain(n).indexOf(common):null,
        tag:n.localName,tables:n.querySelectorAll('table').length};
    })};
})()"""

PAGE = """<!doctype html><title>Continuity</title>
<style>td{padding:10px} table{display:inline-table}</style>
<section><input readonly placeholder="Origin"><div hidden><button>North</button></div></section>
<section><input readonly placeholder="Other"><div hidden><button>West</button></div></section>
<script>
const mode=MODE, [a,b]=document.querySelectorAll('input');
let p=a.nextElementSibling, q=b.nextElementSibling;
if(mode==='new') p.remove();
if(mode==='calendar') {
  p.innerHTML=['April','May'].map(m=>`<table><caption>${m}</caption><tr>${
    [16,17,18].map(d=>`<td><div><span>${d}</span></div></td>`).join('')}</tr></table>`).join('');
}
a.onclick=e=>{
  if(!e.isTrusted)return;
  if(mode==='clone'){p.remove();p=p.cloneNode(true)}
  if(mode==='foreign'){p=q;p.firstChild.textContent='North'}
  if(mode==='parallel'){document.body.append(q);q.hidden=false}
  if(mode!=='inline')document.body.append(p);
  p.hidden=false;
  p.onclick=e=>{
    if(!e.isTrusted)return;
    const cell=e.target.closest('td');
    const value=cell ? cell.closest('table').caption.textContent+' '+cell.textContent :
      e.target.closest('button')?.textContent;
    if(value)(['redirect','foreign'].includes(mode)?b:a).value=value;
  };
};
</script>"""


def calendar(driver):
    """Require a ref in May context. Never choose by occurrence or click a table."""
    if isinstance(driver, Browse):
        for mode in ("default", "aria"):
            text = driver.call("snapshot", **({} if mode == "default" else {"mode": mode}))
            tables = re.split(r"(?m)^\s*- table\b", text)[1:]
            ids = [ref for t in tables if "May" in t and "April" not in t
                   for ref in re.findall(r'cell "17" \[ref=([ae]\d+)\b', t)]
            if len(ids) == 1:
                return ids[0], None, mode
        return None
    view = driver.call("find", name="17", action="click", cap=32)
    if view["matched"] != view["shown"]:
        return None
    ids = [a["id"] for c in view["candidates"] for a in c["actions"]
           if a["kind"] == "click" and a["name"] == "17" and a.get("heading") == "May"]
    return (ids[0], None, "find") if len(ids) == 1 else None


def run(case, cli=None, canonical=False):
    if case not in CASES:
        raise ValueError(case)

    class Local(Portal):
        page = PAGE.replace("MODE", json.dumps(case))

    with fixture(Local) as url:
        if canonical:
            output = subprocess.check_output([
                "target/debug/examples/region_continuity", url + "/", "Origin",
                "17" if case == "calendar" else "North",
            ], text=True, timeout=60)
            return dict(case=case, arm="canonical", **json.loads(output))
        with browser(cli, url + "/") as d:
            return probe(d, case)


def probe(d, case):
    row = dict(case=case, arm="browse" if isinstance(d, Browse) else "state")
    row["before"] = d.evaluate(PIN.replace("FIELD", "document.querySelector('input')"))
    row["open"] = attempt(d, resolve(d, "Origin", "textbox", "click"), "click")
    if row["open"].get("reply") not in (True, "acknowledged"):
        return row
    row["diff"] = d.evaluate(DIFF)
    ref = calendar(d) if case == "calendar" else resolve(d, "North", "button", "click")
    row["choose"] = attempt(d, ref, "click")
    row["values"] = d.evaluate("[...document.querySelectorAll('input')].map(n=>n.value)")
    return row


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--canonical", action="store_true")
    parser.add_argument("cases", nargs="*")
    args = parser.parse_args()
    for name in args.cases or CASES:
        print(json.dumps(run(name, canonical=args.canonical)), flush=True)
