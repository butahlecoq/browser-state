"""Loopback old-ref falsification. No application or framework-specific logic."""
import argparse
import json
from time import perf_counter

from identity_frames import Fixture, attempt, browser, fixture, resolve


PAGE = """<!doctype html><title>Portal</title>
<input role="combobox" aria-label="A" aria-controls="p" aria-expanded="true">
<input role="combobox" aria-label="B" aria-controls="q" aria-expanded="true">
<div role="listbox" id="p"><div tabindex="0" role="option">North</div></div>
<div role="listbox" id="q"><div tabindex="0" role="option">South</div></div>
<script>
(() => {
  const [a,b]=document.querySelectorAll('input');
  const list=document.getElementById('p'), option=list.firstElementChild;
  const events=[];
  let redirect=false;
  document.addEventListener('redirect',()=>{redirect=true});
  document.addEventListener('click',e=>{
    if (!e.isTrusted) return;
    const n=e.target.closest('[role=option]');
    events.push([n===option,n?.parentElement===list]);
    if (n) {
      const owner = redirect ? b : [a,b].find(f=>f.getAttribute('aria-controls')===n.parentElement.id) || a;
      owner.value=n.textContent;
    }
    document.documentElement.dataset.events=JSON.stringify(events);
  });
})();
</script>"""

CHANGES = {
    "stable": "",
    "hidden": "p.hidden=true",
    "reopen": "p.hidden=true; void p.offsetWidth; p.hidden=false",
    "option": "o.replaceWith(o.cloneNode(true))",
    "list": "const replacement=p.cloneNode(false);p.replaceWith(replacement);replacement.append(o)",
    "transfer": "a.removeAttribute('aria-controls');b.setAttribute('aria-controls','p')",
    "swap": "a.setAttribute('aria-controls','q');b.setAttribute('aria-controls','p')",
    "duplicate": "const dup=document.createElement('span');dup.id='p';document.body.append(dup)",
    "missing": "a.removeAttribute('aria-controls')",
    "redirect": "document.dispatchEvent(new Event('redirect'))",
}

# Operator picks A and its initial option. The guard sees only these object
# handles and the document, never the mutation case, event log or handler.
PIN = """(() => {
  const field=document.querySelector('input'), option=document.querySelector('[role=option]');
  const list=option.closest('[role=listbox]');
  globalThis.pinned={field,option,list};
  return [innerWidth,innerHeight];
})()"""
CHECK = r"""(() => {
  const {field,option,list}=globalThis.pinned;
  if (!field.isConnected) return 'field_lost';
  if (!list.isConnected) return 'list_lost';
  if (!option.isConnected) return 'option_lost';
  if (option.closest('[role=listbox]')!==list) return 'membership_changed';
  const ids=n=>(n.getAttribute('aria-controls')||'').trim().split(/\s+/).filter(Boolean);
  if (!ids(field).length) return 'unresolved';
  if (ids(field).length!==1 || ids(field)[0]!==list.id) return 'relation_changed';
  if ([...document.querySelectorAll('[id]')].filter(n=>n.id===list.id).length!==1)
    return 'duplicate_id';
  if ([...document.querySelectorAll('[aria-controls]')].filter(n=>ids(n).includes(list.id)).length!==1)
    return 'shared';
  if (field.ariaExpanded!=='true' || !option.getClientRects().length) return 'not_shown';
  return 'candidate';
})()"""
WITNESS = """(() => {
  const {field,option,list}=globalThis.pinned;
  const [a,b]=document.querySelectorAll('input');
  return {events:JSON.parse(document.documentElement.dataset.events||'[]'),
    values:[a.value,b.value], retained:[field===a,list.isConnected,option.isConnected]};
})()"""


def probe(driver, case, guard=False):
    address = resolve(driver, "North", "option", "click")
    if not address:
        return {"source": "missing"}
    row = {"viewport": driver.evaluate(PIN), "source": address[2]}
    if driver.evaluate(CHECK) != "candidate":
        raise RuntimeError("initial declaration not unique")
    driver.evaluate("""(() => {
      const [a,b]=document.querySelectorAll('input');
      const p=document.getElementById('p'),o=p.firstElementChild;
      """ + CHANGES[case] + ";return true})()")
    if guard:
        start = perf_counter()
        row["check"] = driver.evaluate(CHECK)
        row["check_ms"] = round(1000 * (perf_counter() - start), 2)
    if not guard or row["check"] == "candidate":
        row["action"] = attempt(driver, address, "click")
    row.update(driver.evaluate(WITNESS))
    return row


def recovery(driver):
    """Only after a scoped refusal: count reads, never infer by ordinal."""
    driver.page = driver.call("observe", refresh=True)
    sample = driver.evaluate("""(() => {
      const {field}=globalThis.pinned;
      const id=field.getAttribute('aria-controls');
      const lists=[...document.querySelectorAll('[id]')].filter(n=>n.id===id);
      if (lists.length!==1) return false;
      const list=lists[0];
      const options=[...list.querySelectorAll('[role=option]')].filter(n=>n.textContent==='North');
      if (options.length!==1) return false;
      globalThis.pinned={field,list,option:options[0]};
      return true;
    })()""")
    if not sample:
        return {"stop": "no unique scoped option"}
    address = resolve(driver, "North", "option", "click")
    if not address:
        return {"stop": "no unique MCP address"}
    if driver.evaluate(CHECK) != "candidate":
        return {"stop": "relation changed again"}
    return {"action": attempt(driver, address, "click"), **driver.evaluate(WITNESS)}


def supplement(case):
    with fixture(Twins if case == "twins" else Portal) as url, browser(None, url + "/") as driver:
        if case == "twins":
            driver.evaluate(PIN)
            before = driver.call("find", role="option", name="North", action="click")
            driver.evaluate("(()=>{const [a,b]=document.querySelectorAll('input');" +
                            CHANGES["swap"] + ";return true})()")
            result = {"matches": before["matched"],
                      "regions": [c["region"] for c in before["candidates"]],
                      "check": driver.evaluate(CHECK)}
        elif case == "late":
            driver.evaluate("""(() => {
              const [a,b]=document.querySelectorAll('input');
              document.addEventListener('pointerdown',e=>{
                if (!e.isTrusted) return;
                a.setAttribute('aria-controls','q');b.setAttribute('aria-controls','p');
              },{once:true});
              return true;
            })()""")
            result = probe(driver, "stable", True)
            result["after"] = driver.evaluate(CHECK)
            return result
        else:
            result = probe(driver, "list", True)
        if result.get("check") in ("list_lost", "relation_changed"):
            result["recovery"] = recovery(driver)
        return result


def run(case, cli=None, guard=False):
    if case not in CHANGES:
        raise ValueError(case)
    with fixture(Portal) as url, browser(cli, url + "/") as driver:
        if driver.url != url + "/":
            raise RuntimeError("unexpected navigation")
        return dict(case=case, arm="guard" if guard else "browse" if cli else "state",
                    **probe(driver, case, guard))


class Portal(Fixture):
    page = PAGE

    def do_GET(self):
        if self.path != "/":
            self.send_error(404)
            return
        self.send_response(200)
        self.send_header("Content-Type", "text/html;charset=utf-8")
        self.end_headers()
        self.wfile.write(self.page.encode())


class Twins(Portal):
    page = PAGE.replace("South", "North")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("case", choices=[*CHANGES, "twins", "late", "recover"])
    parser.add_argument("--guard", action="store_true")
    args = parser.parse_args()
    print(json.dumps(run(args.case, guard=args.guard) if args.case in CHANGES else supplement(args.case)))
