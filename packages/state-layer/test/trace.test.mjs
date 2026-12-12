import assert from "node:assert/strict";
import test from "node:test";

import { validateTrace } from "../../../benchmarks/readiness/check-state-trace.mjs";
import { createTraceWriter, readTrace } from "../src/index.mjs";

function writer() {
  return createTraceWriter({
    server: "mock",
    browseVersion: "mock-1",
    harness: "test",
    model: "none",
    limits: { steps: 10 },
    startUrl: "https://mock.test/login",
    now: () => "2026-12-12T10:00:00.000Z",
  });
}

test("the writer emits a trace the repository validator accepts", () => {
  const trace = writer();
  trace.call({
    tool: "mock.fill",
    args: { entityId: "username", value: "tomsmith" },
    result: { ok: true },
    durationMs: 4,
    tab: "t1",
  });
  trace.intent({
    step: 1,
    kind: "act",
    tab: "t1",
    observationSeq: 1,
    documentEpoch: 1,
    target: { role: "textbox", name: "Username", kind: "textbox", action: "fill" },
    material: {
      role: "textbox",
      name: "Username",
      kind: "textbox",
      label: "Username",
      stateBefore: { checked: false },
    },
    valueSource: { kind: "literal", value: "tomsmith" },
    effect: { kind: "value_equals", target: "Username", value: "tomsmith" },
  });
  trace.effect({ step: 1, status: "satisfied", detail: "value equals" });
  trace.end({ status: "complete", steps: 1, completed: 1, wallMs: 20 });

  const result = validateTrace(trace.toString());
  assert.equal(result.ok, true, JSON.stringify(result.errors, null, 2));
  assert.equal(result.steps, 1);
});

test("the writer numbers events continuously and maps snake_case", () => {
  const trace = writer();
  trace.call({ tool: "mock.observe", args: {}, result: {}, durationMs: 0, tab: "t1" });
  trace.end({ status: "complete", steps: 0, completed: 0, wallMs: 1 });
  const events = readTrace(trace.toString());
  assert.deepEqual(events.map((event) => event.seq), [1, 2, 3]);
  assert.equal(events[0].type, "session");
  assert.equal(events[2].type, "end");
});

test("an intent serializes state_before and keeps the target action", () => {
  const trace = writer();
  trace.intent({
    step: 1,
    kind: "act",
    tab: "t1",
    observationSeq: 2,
    documentEpoch: 1,
    target: { role: "checkbox", name: "Remember", kind: "checkbox", action: "check" },
    material: {
      role: "checkbox",
      name: "Remember",
      stateBefore: { checked: false },
    },
  });
  trace.end({ status: "complete", steps: 1, completed: 1, wallMs: 1 });
  const intent = readTrace(trace.toString()).find((event) => event.type === "intent");
  assert.deepEqual(intent.material.state_before, { checked: false });
  assert.equal(intent.target.action, "check");
});

test("the writer refuses to append after end", () => {
  const trace = writer();
  trace.end({ status: "complete", steps: 0, completed: 0, wallMs: 1 });
  assert.throws(() => trace.call({ tool: "mock.observe", args: {} }), /already ended/);
});
