import { readFileSync } from "node:fs";
import assert from "node:assert/strict";
import test from "node:test";

import { validateTrace } from "./check-state-trace.mjs";

const FIXTURE = new URL("./fixtures/state-trace-valid.jsonl", import.meta.url);
const SCHEMA = new URL("./state-trace.schema.json", import.meta.url);

const TS = "2026-12-11T10:00:00.000Z";
const base = (type, seq, extra = {}) => ({
  v: 1,
  seq,
  ts: TS,
  type,
  session: "s1",
  ...extra,
});

function validEvents() {
  return [
    base("session", 1, {
      server: "browse",
      browse_version: "0.3.1",
      harness: "pi",
      model: "test-model",
      limits: { steps: 30 },
    }),
    base("call", 2, {
      tool: "execute",
      args: { code: "await page.goto('https://example.test')" },
      result: { tab: "t1" },
      error: null,
      duration_ms: 12,
    }),
    base("intent", 3, {
      step: 1,
      kind: "goto",
      tab: "t1",
      observation_seq: 1,
      document_epoch: 1,
      url: "https://example.test",
    }),
    base("intent", 4, {
      step: 2,
      kind: "act",
      tab: "t1",
      observation_seq: 2,
      document_epoch: 1,
      target: { role: "textbox", name: "Username", action: "fill" },
      material: { role: "textbox", name: "Username" },
      value_source: { kind: "literal", value: "tomsmith" },
      effect: { kind: "value_equals", target: "Username", value: "tomsmith" },
    }),
    base("effect", 5, { step: 2, status: "satisfied" }),
    base("end", 6, {
      status: "complete",
      steps: 2,
      completed: 2,
      llm_calls: 0,
      wall_ms: 100,
    }),
  ];
}

const asJsonl = (events) => events.map((event) => JSON.stringify(event)).join("\n");

function clone(events) {
  return structuredClone(events);
}

function expectCode(events, code) {
  const result = validateTrace(asJsonl(events));
  assert.equal(result.ok, false, `expected failure with ${code}`);
  const codes = result.errors.map((error) => error.code);
  assert.ok(
    codes.includes(code),
    `expected ${code}, got ${JSON.stringify(codes)}`,
  );
  return result;
}

test("the checked-in fixture is valid", () => {
  const result = validateTrace(readFileSync(FIXTURE, "utf8"));
  assert.equal(result.ok, true, JSON.stringify(result.errors, null, 2));
  assert.equal(result.steps, 4);
});

test("the schema file parses and documents every line type", () => {
  const schema = JSON.parse(readFileSync(SCHEMA, "utf8"));
  const refs = schema.oneOf.map((entry) => entry.$ref);
  for (const type of [
    "session",
    "call",
    "intent",
    "effect",
    "annotation",
    "end",
  ]) {
    assert.ok(refs.includes(`#/$defs/${type}`), `schema misses ${type}`);
    assert.ok(schema.$defs[type], `schema has no $defs/${type}`);
  }
});

test("a seq gap is rejected", () => {
  const events = clone(validEvents());
  events[2].seq = 99;
  expectCode(events, "seq_order");
});

test("a missing end line is rejected", () => {
  const events = clone(validEvents());
  events.pop();
  const result = expectCode(events, "missing_end");
  assert.ok(result.errors.some((error) => error.code === "end_not_last"));
});

test("an effect for an unknown step is rejected", () => {
  const events = clone(validEvents());
  events[4].step = 9;
  expectCode(events, "effect_unknown_step");
});

test("an intent without document_epoch is rejected", () => {
  const events = clone(validEvents());
  delete events[3].document_epoch;
  expectCode(events, "bad_document_epoch");
});

test("a raw secret under a forbidden key is rejected", () => {
  const events = clone(validEvents());
  events[1].args = { password: "hunter2" };
  expectCode(events, "secret_key");
});

test("a secret placeholder is accepted", () => {
  const events = clone(validEvents());
  events[1].args = { password: "«secret:login.password»" };
  const result = validateTrace(asJsonl(events));
  assert.equal(result.ok, true, JSON.stringify(result.errors, null, 2));
});

test("an unredacted token in a nested result is rejected", () => {
  const events = clone(validEvents());
  events[1].result = { headers: { authorization: "Bearer abc" } };
  expectCode(events, "secret_key");
});

test("a second version is rejected", () => {
  const events = clone(validEvents());
  events[3].v = 2;
  expectCode(events, "bad_v");
});

test("an event after end is rejected", () => {
  const events = clone(validEvents());
  events.push(base("annotation", 7, { key: "late", value: true }));
  expectCode(events, "after_end");
});

test("a negative duration is rejected", () => {
  const events = clone(validEvents());
  events[1].duration_ms = -1;
  expectCode(events, "bad_duration");
});

test("an unparseable timestamp is rejected", () => {
  const events = clone(validEvents());
  events[2].ts = "yesterday";
  expectCode(events, "bad_ts");
});

test("a region deeper than three ancestors is rejected", () => {
  const events = clone(validEvents());
  events[3].target.region = [
    { role: "main" },
    { role: "section" },
    { role: "form" },
    { role: "group" },
  ];
  expectCode(events, "target_region_too_deep");
});

test("an unknown line type is rejected", () => {
  const events = clone(validEvents());
  events[1].type = "screenshot";
  expectCode(events, "unknown_type");
});

test("an empty file is rejected", () => {
  const result = validateTrace("\n\n");
  assert.equal(result.ok, false);
  assert.equal(result.errors[0].code, "empty");
});
