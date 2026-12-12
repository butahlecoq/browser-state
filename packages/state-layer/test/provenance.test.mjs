import assert from "node:assert/strict";
import test from "node:test";

import {
  describeValueSource,
  expr,
  literal,
  read,
  resolveValue,
  secret,
  template,
  withObserved,
} from "../src/index.mjs";

test("a literal stays a literal", async () => {
  const result = await resolveValue(literal("tomsmith"));
  assert.deepEqual(result, { ok: true, kind: "literal", value: "tomsmith" });
});

test("a read is re-read and reports drift", async () => {
  const source = withObserved(read("date.today", { entity: "report-date" }), "2026-12-12");
  const result = await resolveValue(source, {
    readFact: async (fact, { entity }) => {
      assert.equal(fact, "date.today");
      assert.equal(entity, "report-date");
      return "2026-12-13";
    },
  });
  assert.equal(result.ok, true);
  assert.equal(result.value, "2026-12-13");
  assert.deepEqual(result.drift, { from: "2026-12-12", to: "2026-12-13" });
});

test("a read without a recorded observation has no drift", async () => {
  const result = await resolveValue(read("count"), {
    readFact: async () => 3,
  });
  assert.equal(result.value, "3");
  assert.equal(result.drift, undefined);
});

test("a template re-reads only its read parts", async () => {
  const source = template([
    literal("Report for "),
    withObserved(read("date.today"), "2026-12-12"),
  ]);
  const result = await resolveValue(source, {
    readFact: async () => "2026-12-13",
  });
  assert.equal(result.value, "Report for 2026-12-13");
  assert.deepEqual(result.drift, { from: "2026-12-12", to: "2026-12-13" });
});

test("a missing secret is blocked, never an empty string", async () => {
  const result = await resolveValue(secret("login.password"), { secrets: {} });
  assert.equal(result.ok, false);
  assert.equal(result.code, "blocked");
});

test("a present secret is used but not echoed by the description", async () => {
  const result = await resolveValue(secret("login.password"), {
    secrets: { "login.password": "SuperSecretPassword!" },
  });
  assert.equal(result.value, "SuperSecretPassword!");
  assert.equal(describeValueSource(secret("login.password")), "secret:login.password");
});

test("a failing expression is blocked, not a partial value", async () => {
  const result = await resolveValue(expr("new Date()"), {
    evalExpr: async () => {
      throw new Error("page context is gone");
    },
  });
  assert.equal(result.ok, false);
  assert.equal(result.code, "blocked");
  assert.match(result.detail, /page context is gone/);
});

test("an unknown source kind is invalid", async () => {
  const result = await resolveValue({ kind: "selector", value: "#date" });
  assert.equal(result.ok, false);
  assert.equal(result.code, "invalid");
});
