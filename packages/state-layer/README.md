# State layer

The state contract for a browse-shaped runtime, as a dependency-free ESM
package. It turns an observation into a resolved target, records why a value was
chosen, verifies the effect, and replays a trace without a model.

Status: the core, the trace writer, the mock transport, and both replay engines
work and are covered by tests. The browse/Pi transport adapter is the remaining
integration. The separate [native CLI](../../docs/native-replay.ru.md)
launches `state-harness` for strict call recording and exact playback;
it does not use the mock or the browse/Pi transport.

Spec: [`docs/spec-state-layer-v1.ru.md`](../../docs/spec-state-layer-v1.ru.md).
Decision: [`docs/adr/0004-browse-runtime-state-layer.md`](../../docs/adr/0004-browse-runtime-state-layer.md).

## What it guarantees

- **No guess on ambiguity.** Two candidates with the same material context stop
  the flow with the list; the first match is never used.
- **Unknown is not success.** An unobserved tab, unknown freshness, or a missing
  secret produces `unobserved`, `unknown`, or `blocked`.
- **Material context, not selectors.** Role, accessible name, label, control
  kind, a bounded region path, and prior control state. No CSS, coordinates, or
  DOM ids.
- **Provenance.** A value is `literal`, `read`, `expr`, `template`, or `secret`.
  Replay re-reads `read`/`expr` and reports `value_drift`; a pinned literal that
  drifts is `violated`.
- **Dispatch and effect are separate.** A lost response is `dispatch_unknown`;
  the engine never retries a side effect.
- **Bounded healing.** Drift is explicit; the run cap is 20% of steps by default.

## Install and test

No dependencies, Node 20+.

```bash
node --test packages/state-layer/test/*.test.mjs
node packages/state-layer/examples/login-flow.mjs
```

Consume it from the harness by path or workspace link:

```js
import {
  createMockTransport,
  replaySemantic,
} from "@browser-state/state-layer";
```

## Transport contract

The engine needs five operations. A browse adapter maps them to the relay; the
mock implements them in memory.

| Operation | Input | Output |
|---|---|---|
| `call(tool, args, {tab})` | raw MCP tool call | raw result (exact replay) |
| `goto({tab, url})` | target URL | observation |
| `observe({tab})` | tab id | observation |
| `act({tab, entityId, action, value})` | resolved target | `{status: "ok"\|"unknown"\|"failed"}` |
| `tabs({action, tab, url})` | tab command | tabs result |

An observation is either already normalized or raw; the engine normalizes it:

```js
{
  tab: "t1",
  url: "https://app.test/login",
  documentEpoch: 2,
  observationSeq: 7,
  coverage: "complete_in_scope", // unobserved | partial | complete_in_scope | unsupported
  freshness: "observed",         // observed | dirty | unknown
  text: "page text when the backend has it",
  entities: [
    {
      id: "username",
      role: "textbox",
      name: "Username",
      kind: "textbox",
      label: "Username",
      region: [{ role: "main" }, { role: "form", name: "Login" }],
      value: "",
      actions: ["fill"],
    },
  ],
}
```

## Recording

`createTraceWriter` emits trace v1 JSONL (validated by
`benchmarks/readiness/check-state-trace.mjs`). Write the raw call first, then the
intent that describes the decision; replay walks the intents in order.

```js
const trace = createTraceWriter({
  server: "browse",
  browseVersion: "0.3.1",
  harness: "pi",
  model: "…",
  limits: { steps: 30 },
  startUrl: "https://app.test/login",
});

trace.call({ tool: "execute", args: { code }, result, durationMs: 120, tab });
trace.intent({
  step: 1,
  kind: "act",
  tab,
  observationSeq: 7,
  documentEpoch: 2,
  target: { role: "textbox", name: "Username", kind: "textbox", action: "fill" },
  material: { role: "textbox", name: "Username", label: "Username" },
  valueSource: { kind: "literal", value: "tomsmith" },
  effect: { kind: "value_equals", target: "Username", value: "tomsmith" },
});
trace.end({ status: "complete", steps: 1, completed: 1, wallMs: 120 });
```

## Replay

```js
import { replayExact, replaySemantic } from "@browser-state/state-layer";

const exact = await replayExact({ trace, transport });
const semantic = await replaySemantic({
  trace,
  transport,
  readFact: async (fact) => sourceOfTruth(fact),
  secrets: { "login.password": process.env.LOGIN_PASSWORD },
  policy: { healRatio: 0.2, maxHeals: 2 },
});
```

`semantic.status` is one of `complete`, `incomplete`, `target_not_found`,
`target_ambiguous`, `dispatch_unknown`, `dispatch_failed`, `effect_violated`,
`blocked`, `heal_budget_exceeded`, `transport_error`, `unknown`.

## Wiring to the Pi harness

1. Implement `Transport` over the browse MCP:
   - `call` → the raw `execute` / granular call, recorded as-is;
   - `observe` → a normalized read of the current tab (snapshot/DOM);
   - `act` → `execute`/`click`/`fill` for the resolved entity;
   - `goto` → navigation;
   - `tabs` → the existing `tabs` tool.
2. Wrap the MCP connection with a JSONL recorder; append intents from the
   helpers. No second MCP server and no second browser.
3. On replay, start a new session on the same profile or a restored one; the
   resolver re-binds targets by material context, so recorded refs are not
   required.

The `execute`-only catalog and a granular catalog are both supported by this
interface: the adapter chooses how `call` and `observe` are produced.

## Not in this package

- The browser relay, the extension, and MCP transport.
- Site selectors, routes, or task branches.
- A policy for solving ambiguity automatically. Ambiguity stops by design.
- A promise that a new flow is synthesized: replay repeats recorded intent, it
  does not invent a plan.
- A live-browser test. The mock covers the contract; #145 covers the stand.
