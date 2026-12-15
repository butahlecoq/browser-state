"""Compare two renderings at the same pin. Only edit a local data: fixture."""
import json
import os
import subprocess
import sys
from urllib.parse import quote

from context_cost import encoded
from decision_exposure import addresses, number
from state_hot_path import PAGES
from temporal_probe import client


def compare(call, full):
    compact = call("observe", refresh=False)
    if any(full[k] != compact[k] for k in ("state_id", "observation_id", "url")):
        raise ValueError("different observation")

    def refs(view):
        return {(number(key), operation) for key, operation, _ in addresses(view)
                if number(key) is not None and operation in ("click", "fill", "select")}

    a, b = refs(full), refs(compact)
    return dict(full=encoded(full), compact=encoded(compact), full_refs=len(a),
                compact_refs=len(b), only_full=len(a - b), only_compact=len(b - a),
                full_keys=sorted(full.keys() - compact.keys()),
                compact_keys=sorted(compact.keys() - full.keys()))


def restore(previous, delivered):
    full = delivered.copy()
    marker = full.pop("reuse")
    if marker["observation_id"] != previous["observation_id"]:
        raise ValueError("wrong delivery base")
    for key in marker["fields"]:
        if key in full or key not in previous:
            raise ValueError("invalid reuse marker")
        full[key] = previous[key]
    return full


def run(binary, page):
    env = {k: v for k, v in os.environ.items() if not k.startswith("BROWSER_STATE_")}
    with subprocess.Popen([binary], stdin=-1, stdout=-1, text=True, env=env) as proc:
        call, _ = client(proc)
        if page in PAGES:
            full = call("navigate", url=PAGES[page])
            if full.get("navigation_error") or full["url"] != PAGES[page]:
                raise ValueError("unconfirmed navigation")
            return compare(call, full)
        count = int(page)
        body = "".join(f'<input aria-label="Field {i}">' for i in range(count))
        view = call("navigate", url="data:text/html," + quote(body))
        result = call("act", state_id=view["state_id"], action_id=view["actions"][0]["id"],
                      value="sample", applied_observation_id=view["observation_id"])
        if result["dispatch"] != "acknowledged" or result["effect"] != "satisfied":
            raise ValueError("unconfirmed edit")
        full = restore(view, result["next"])
        return dict(compare(call, full), act=encoded(dict(result, next=full)),
                    relative=encoded(result), reused=result["next"]["reuse"]["fields"])


if __name__ == "__main__":
    for key in sys.argv[2:] or ["2", "24", "80", *PAGES]:
        try:
            row = run(sys.argv[1], key)
        except (ValueError, KeyError, RuntimeError, OSError) as exc:
            row = {"error": type(exc).__name__}
        print(key, json.dumps(row), flush=True)
