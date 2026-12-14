#!/usr/bin/env python3
"""Operator-only select probe. One explicit edit per fresh managed session.

No automatic retries. Print counts/times, never page text or form values.
"""
import argparse
import json
import os
from pathlib import Path
import subprocess
import time


# Independent check in the isolated world. Track original node objects, not
# their later positions. No synthetic events, network shaping or DOM writes.
INSTALL = """(() => {
  const rows = [...document.querySelectorAll('select')].map(node => {
    let last = null;
    const samples = [], frames = [];
    function sample() {
      const options = [...node.options].map(o => [o.label, o.value, o.disabled]);
      const disabled = node.matches(':disabled');
      const key = JSON.stringify([node.isConnected, disabled, options]);
      if (key !== last) {
        samples.push([performance.now(), node.isConnected, disabled, options.length]);
        last = key;
        if (samples.length === 2) {
          const frame = () => {
            sample();
            frames.push([performance.now(), last === key]);
            if (frames.length < 2) requestAnimationFrame(frame);
          };
          requestAnimationFrame(frame);
        }
      }
    }
    sample();
    return {sample, samples, frames};
  });
  const observer = new MutationObserver(() => rows.forEach(r => r.sample()));
  observer.observe(document, {subtree:true, childList:true, attributes:true, characterData:true});
  globalThis.finishTemporalProbe = () => {
    observer.disconnect();
    return rows.map(r => { r.sample(); return [r.samples,r.frames]; }).filter(([s]) => s.length > 1);
  };
  return rows.length;
})()"""


def one(seq):
    (item,) = seq
    return item


class ToolError(RuntimeError):
    def __init__(self, tool, text):
        super().__init__(f"{tool} failed")
        self.text = text


def client(proc):
    def rpc(method, params, ident):
        packet = dict(jsonrpc="2.0", method=method, params=params)
        if ident is not None:
            packet["id"] = ident
        print(json.dumps(packet), file=proc.stdin, flush=True)
        if ident is not None:
            while True:
                reply = json.loads(proc.stdout.readline())
                if reply.get("id") == ident:
                    return reply["result"]

    def call(name, /, **kwargs):
        response = rpc("tools/call", dict(name="state_" + name, arguments=kwargs), 2)
        if response.get("isError"):
            raise ToolError(name, response["content"][0]["text"])
        return json.loads(response["content"][0]["text"])

    def evaluate(page, expression):
        reply = call("eval", state_id=page["state_id"], expression=expression)
        if reply["dispatch"] != "acknowledged" or reply.get("exception") or reply.get("truncated"):
            raise RuntimeError("unconfirmed instrumentation")
        return json.loads(reply["value"])

    rpc("initialize", dict(protocolVersion="2025-03-26", capabilities={},
                           clientInfo=dict(name="temporal-probe", version="1")), 1)
    rpc("notifications/initialized", {}, None)
    return call, evaluate


def probe(proc, args):
    call, evaluate = client(proc)

    def field(page, label):
        return one(c for c in page["controls"]
                   if c.get("operation") == "select" and c["name"] == label)

    page = call("navigate", url=args.url, compact=True)
    source = field(page, args.field)
    target = field(page, args.watch)
    choice = one(c for c in source["choices"] if c["label"] == args.choice)
    if any(choice.get(k) for k in ("current", "marked_disabled", "repeated_value")):
        raise ValueError("need a distinct unambiguous option")
    text = {"op": "exists", "text": args.witness}
    baseline = call("read", state_id=page["state_id"], expect=text)["result"]
    condition = (text if args.condition == "exists" else
                 {"op": "changed", "entity": target["entity"], "field": "options"})
    count = evaluate(page, INSTALL)
    start = time.monotonic()
    result = call("act", state_id=page["state_id"], action_id=source["action_id"],
                  value=choice["value"], compact=True, wait_ms=1500,
                  expect=condition)
    if result["dispatch"] != "acknowledged":
        raise RuntimeError("unconfirmed edit")
    samples = []
    for i in range(5):
        page = result["next"] if i == 0 else call("observe", refresh=True)
        elapsed = round(1000 * (time.monotonic() - start))
        control = field(page, args.watch)
        row = call("read", entity_id=control["entity"], state_id=page["state_id"])
        fact = row["facts"].get("options", {})
        size = len(fact["value"]) if fact.get("kind") == "options" else None
        present = None if size is None else any(o["label"] == args.witness for o in fact["value"])
        preview = any(c["label"] == args.witness for c in control.get("choices", []))
        samples.append([page["observation_id"], elapsed, size, present, preview])
    timelines = evaluate(page, "finishTemporalProbe()")
    return dict(controls=count, baseline_text=baseline, effect=result["effect"],
                condition=args.condition, wait=result["expectation"]["wait"],
                samples=samples, changes=[[[round(t - line[1][0]), attached, disabled, size]
                                          for t, attached, disabled, size in line[1:]]
                                         for line, _ in timelines],
                frames=[[[round(t - line[1][0]), equal] for t, equal in frames]
                        for line, frames in timelines])


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    for arg in ("url", "field", "choice", "watch", "witness"):
        parser.add_argument(arg)
    parser.add_argument("--binary", type=Path, default=Path("target/debug/state-harness"))
    parser.add_argument("--condition", choices=["changed", "exists"], default="changed")
    args = parser.parse_args()
    env = {k: v for k, v in os.environ.items() if not k.startswith("BROWSER_STATE_")}
    with subprocess.Popen([args.binary], stdin=-1, stdout=-1, text=True, env=env) as proc:
        print(json.dumps(probe(proc, args)))
