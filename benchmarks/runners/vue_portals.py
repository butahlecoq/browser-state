"""Operator-only Vue 3 portal probes. Inspect DOM independently of action refs."""
import argparse
import json
import re

from identity_frames import Browse, State, attempt, browser, resolve

CASES = {
    "element": ("https://element-plus.org/en-US/component/select.html", "", "Option2"),
    "prime": ("https://primevue.dev/datatable/", "Rows per page", "20"),
}

# Keep original objects in the observer world. No DOM changes or input.
SAMPLE = """(() => {
  const [label, wanted, initial] = ARGS;
  const fields = [...document.querySelectorAll('[role=combobox]')];
  const field = label ? fields.find(n=>n.ariaLabel===label) : fields[0];
  if (!field) return {missing:true};
  const id = field.getAttribute('aria-controls');
  const lists = [...document.querySelectorAll('[role=listbox]')];
  const matches = lists.filter(n=>id && n.id===id);
  const list = matches.length===1 ? matches[0] : null;
  const all = [...document.querySelectorAll('[role=option]')];
  const choices = all.filter(n=>n.textContent.trim()===wanted);
  const visible = n=>n.getClientRects().length && n.checkVisibility({visibilityProperty:true});
  const own = choices.filter(n=>list?.contains(n));
  if (initial) globalThis.portalProbe = {field};
  const saved = globalThis.portalProbe;
  if (saved && list && !saved.list) saved.list=list;
  return {original:field===saved?.field, expanded:field.ariaExpanded, lists:lists.length,
    owners:matches.length, outside:list ? !document.querySelector('[data-v-app],#app,#__nuxt')?.contains(list) : null,
    retained:saved?.list?.isConnected ?? null, sameList:list ? saved?.list===list : null,
    options:all.length, copies:choices.length, visible:choices.filter(visible).length,
    local:own.length, shown:own.filter(visible).length,
    selected:own.length===1 ? own[0].ariaSelected : null};
})()"""


def address(driver, label, role):
    if isinstance(driver, Browse):
        for mode in ({}, {"mode": "aria"}):
            text = driver.call("snapshot", find=label or role, context=0, **mode)
            name = f' "{re.escape(label)}"' if label else ""
            refs = re.findall(rf"^\s*- {role}{name} \[ref=([ae]\d+)\b", text, re.M)
            if refs and (not label or len(refs) == 1):
                return refs[0], None, mode.get("mode", "default")
        return None
    if label:
        return resolve(driver, label, role, "click")
    view = driver.call("find", role=role, action="click")
    if view["state_id"] != driver.page["state_id"]:
        return None
    return next(((a["id"], None, "find") for c in view["candidates"]
                 for a in c["actions"] if a["role"] == role and not a["name"]), None)


def wrapper(driver, expected):
    view = driver.call("find", role="combobox")
    if view["state_id"] != driver.page["state_id"] or not view["candidates"]:
        return None
    actions = view["candidates"][0]["actions"]
    refs = [a["id"] for a in actions if a["role"] == "generic"
            and a["kind"] == "click" and a["name"] == expected]
    return (refs[0], None, "wrapper") if len(refs) == 1 else None


def choose_scoped(driver, field, option):
    driver.page = driver.call("observe", refresh=True)
    controller = address(driver, field, "combobox")
    if not controller:
        return {"source": "missing controller"}
    pin = dict(state_id=driver.page["state_id"], controlled_by=controller[0])
    found = driver.call("find", name=option, **pin)
    ids = [a["id"] for c in found["candidates"] for a in c["actions"]
           if (a["role"], a["name"], a["kind"]) == ("option", option, "click")]
    if found["shown"] != found["matched"] or len(ids) != 1:
        return {"source": "unresolved", "matched": found["matched"]}
    result = driver.call("act", action_id=ids[0], compact=True, **pin)
    driver.page = result["next"]
    return {"source": "controlled_by", "matched": found["matched"], "reply": result["dispatch"]}


def run(case, cli=None, keyboard=False, use_wrapper=False, scoped=False):
    if scoped and (cli or keyboard):
        raise ValueError("scoped lookup requires State pointer input")
    if use_wrapper and (cli or case != "element" or keyboard):
        raise ValueError("wrapper diagnostic requires the State Element Plus case")
    url, field, option = CASES[case]
    log = dict(case=case, arm="browse" if cli else "state", keyboard=keyboard, wrapper=use_wrapper)
    with browser(cli, url) as driver:
        def sample(initial=False):
            return driver.evaluate(SAMPLE.replace("ARGS", json.dumps([field, option, initial])))

        if driver.url != url:
            return {**log, "redirect": True}
        log["before"] = sample(True)
        for step in ("open", "choose", "reopen"):
            combo = step != "choose"
            if scoped and not combo:
                ref = None
            elif use_wrapper:
                if not combo:
                    driver.page = driver.call("observe", refresh=True)
                ref = wrapper(driver, "Select" if step == "open" else option) if combo else address(
                    driver, option, "option")
            else:
                ref = address(driver, field if combo else option, "combobox" if combo else "option")
            if scoped and not combo:
                result = choose_scoped(driver, field, option)
            elif keyboard and combo and ref and isinstance(driver, State):
                reply = driver.call("act", state_id=driver.page["state_id"], action_id=ref[0],
                                    operation="press", key="Enter", compact=True)
                driver.page = reply["next"]
                result = {"reply": reply["dispatch"]}
            else:
                result = attempt(driver, ref, "click")
            log[step] = {**result, "sample": sample()}
            if result.get("reply") not in (True, "acknowledged"):
                break
            observed = log[step]["sample"]
            if not observed.get("original") or (combo and observed["shown"] != 1):
                break
            if not combo and observed["expanded"] != "false":
                break
    return log


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("case", choices=CASES)
    parser.add_argument("--keyboard", action="store_true")
    parser.add_argument("--wrapper", action="store_true")
    parser.add_argument("--scoped", action="store_true")
    args = parser.parse_args()
    print(json.dumps(run(args.case, keyboard=args.keyboard, use_wrapper=args.wrapper, scoped=args.scoped)))
