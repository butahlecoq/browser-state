import assert from "node:assert/strict";
import test from "node:test";

import {
  createMockTransport,
  createTraceWriter,
  replayExact,
  replaySemantic,
} from "../src/index.mjs";

const BASE = {
  server: "mock",
  browseVersion: "mock-1",
  harness: "test",
  model: "none",
  limits: { steps: 20 },
  startUrl: "https://mock.test/login",
  now: () => "2026-12-12T10:00:00.000Z",
};

function writer() {
  return createTraceWriter(BASE);
}

function call(trace, tool, args, result) {
  trace.call({ tool, args, result, durationMs: 1, tab: "t1" });
}

function act(trace, step, { epoch, name, kind = "button", action = "click", valueSource, effect }) {
  trace.intent({
    step,
    kind: "act",
    tab: "t1",
    observationSeq: step,
    documentEpoch: epoch,
    target: { role: kind, name, kind, action },
    material: { role: kind, name, kind },
    ...(valueSource ? { valueSource } : {}),
    ...(effect ? { effect } : {}),
  });
}

function loginTrace() {
  const trace = writer();
  call(trace, "mock.goto", { url: "/login" }, { tab: "t1", url: "https://mock.test/login" });
  trace.intent({
    step: 1,
    kind: "goto",
    tab: "t1",
    observationSeq: 1,
    documentEpoch: 2,
    url: "/login",
  });
  call(trace, "mock.fill", { entityId: "username", value: "tomsmith" }, { ok: true, entityId: "username" });
  act(trace, 2, {
    epoch: 2,
    kind: "textbox",
    name: "Username",
    action: "fill",
    valueSource: { kind: "literal", value: "tomsmith" },
    effect: { kind: "value_equals", target: "Username", value: "tomsmith" },
  });
  call(trace, "mock.fill", { entityId: "password", value: "secret" }, { ok: true, entityId: "password" });
  act(trace, 3, {
    epoch: 2,
    kind: "textbox",
    name: "Password",
    action: "fill",
    valueSource: { kind: "secret", handle: "login.password" },
    effect: { kind: "value_equals", target: "Password", value: "«secret:login.password»" },
  });
  call(trace, "mock.click", { entityId: "login" }, { ok: true, entityId: "login", url: "https://mock.test/secure" });
  act(trace, 4, {
    epoch: 2,
    name: "Login",
    effect: { kind: "text_present", text: "You logged into a secure area!" },
  });
  call(trace, "mock.click", { entityId: "logout" }, { ok: true, entityId: "logout", url: "https://mock.test/login" });
  act(trace, 5, {
    epoch: 3,
    name: "Logout",
    effect: { kind: "text_present", text: "You logged out of the secure area!" },
  });
  trace.end({ status: "complete", steps: 5, completed: 5, wallMs: 100 });
  return trace.toString();
}

test("semantic replay completes a login flow with zero LLM calls", async () => {
  const transport = createMockTransport();
  const report = await replaySemantic({
    trace: loginTrace(),
    transport,
    secrets: { "login.password": "SuperSecretPassword!" },
  });
  assert.equal(report.status, "complete", JSON.stringify(report, null, 2));
  assert.equal(report.completed, 5);
  assert.equal(report.total, 5);
  assert.deepEqual(report.heals, []);
  assert.deepEqual(report.drifts, []);
  assert.equal(transport.page().route, "login");
  assert.match(transport.page().flash, /logged out/);
});

test("a re-read date drifts and the step still completes", async () => {
  const trace = writer();
  trace.intent({
    step: 1,
    kind: "goto",
    tab: "t1",
    observationSeq: 1,
    documentEpoch: 2,
    url: "/secure",
  });
  trace.intent({
    step: 2,
    kind: "read",
    tab: "t1",
    observationSeq: 2,
    documentEpoch: 2,
    fact: "date.today",
    entity: "report-date",
  });
  act(trace, 3, {
    epoch: 2,
    kind: "textbox",
    name: "Report date",
    action: "fill",
    valueSource: {
      kind: "read",
      fact: "date.today",
      observed: "2026-12-12",
    },
  });
  trace.end({ status: "complete", steps: 3, completed: 3, wallMs: 50 });

  const transport = createMockTransport({
    startRoute: "secure",
    clock: () => "2026-12-13",
  });
  const report = await replaySemantic({
    trace: trace.toString(),
    transport,
    readFact: async () => transport.getDate(),
  });
  assert.equal(report.status, "complete", JSON.stringify(report, null, 2));
  assert.deepEqual(report.drifts, [
    { step: 3, from: "2026-12-12", to: "2026-12-13" },
  ]);
  assert.equal(report.steps[2].drift.to, "2026-12-13");
});

test("a drifted value with a pinned literal effect is violated", async () => {
  const trace = writer();
  act(trace, 1, {
    epoch: 1,
    kind: "textbox",
    name: "Report date",
    action: "fill",
    valueSource: { kind: "read", fact: "date.today", observed: "2026-12-12" },
    effect: { kind: "value_equals", target: "Report date", value: "2026-12-12" },
  });
  trace.end({ status: "complete", steps: 1, completed: 1, wallMs: 10 });

  const transport = createMockTransport({
    startRoute: "secure",
    clock: () => "2026-12-13",
  });
  const report = await replaySemantic({
    trace: trace.toString(),
    transport,
    readFact: async () => "2026-12-13",
  });
  assert.equal(report.status, "effect_violated");
  assert.equal(report.steps[0].status, "effect_violated");
  assert.equal(report.completed, 0);
});

test("an ambiguous target stops before dispatch and marks the tail", async () => {
  const trace = writer();
  trace.intent({
    step: 1,
    kind: "goto",
    tab: "t1",
    observationSeq: 1,
    documentEpoch: 2,
    url: "/list",
  });
  act(trace, 2, { epoch: 2, name: "Delete" });
  act(trace, 3, { epoch: 2, name: "Save" });
  trace.end({ status: "complete", steps: 3, completed: 3, wallMs: 10 });

  const transport = createMockTransport({ startRoute: "list" });
  const report = await replaySemantic({ trace: trace.toString(), transport });
  assert.equal(report.status, "target_ambiguous");
  assert.equal(report.steps[1].status, "target_ambiguous");
  assert.equal(report.steps[1].resolution.candidates.length, 2);
  assert.equal(report.steps[2].status, "not_attempted");
  assert.equal(report.completed, 1);
  assert.equal(transport.page().route, "list");
});

test("a lost dispatch response is unknown and is not retried", async () => {
  const trace = writer();
  trace.intent({
    step: 1,
    kind: "goto",
    tab: "t1",
    observationSeq: 1,
    documentEpoch: 2,
    url: "/login",
  });
  act(trace, 2, {
    epoch: 2,
    kind: "textbox",
    name: "Username",
    action: "fill",
    valueSource: { kind: "literal", value: "tomsmith" },
  });
  act(trace, 3, {
    epoch: 2,
    kind: "textbox",
    name: "Password",
    action: "fill",
    valueSource: { kind: "secret", handle: "login.password" },
  });
  act(trace, 4, { epoch: 2, name: "Login" });
  trace.intent({
    step: 5,
    kind: "verify",
    tab: "t1",
    observationSeq: 5,
    documentEpoch: 3,
    effect: { kind: "text_present", text: "You logged into a secure area!" },
  });
  trace.end({ status: "unknown", steps: 5, completed: 3, wallMs: 10 });

  const transport = createMockTransport({
    unknownOn: ({ entityId }) => entityId === "login",
  });
  let clicks = 0;
  const originalAct = transport.act;
  transport.act = async (args) => {
    if (args.action === "click") {
      clicks += 1;
    }
    return originalAct(args);
  };

  const report = await replaySemantic({
    trace: trace.toString(),
    transport,
    secrets: { "login.password": "SuperSecretPassword!" },
  });
  assert.equal(report.status, "unknown");
  assert.equal(report.steps[3].status, "dispatch_unknown");
  assert.equal(report.steps[4].status, "not_attempted");
  assert.equal(clicks, 1);
  assert.equal(transport.page().route, "secure");
});

test("exact replay repeats calls and reports a mismatch without healing", async () => {
  const trace = writer();
  call(trace, "mock.fill", { entityId: "username", value: "tomsmith" }, { ok: true, entityId: "username" });
  call(trace, "mock.fill", { entityId: "password", value: "SuperSecretPassword!" }, { ok: true, entityId: "password" });
  call(trace, "mock.click", { entityId: "login" }, { ok: true, entityId: "login", url: "https://mock.test/secure" });
  trace.end({ status: "complete", steps: 3, completed: 3, wallMs: 10 });

  const okTransport = createMockTransport();
  const okReport = await replayExact({ trace: trace.toString(), transport: okTransport });
  assert.equal(okReport.status, "complete", JSON.stringify(okReport, null, 2));
  assert.equal(okReport.steps.length, 3);

  const bad = writer();
  call(bad, "mock.fill", { entityId: "username", value: "tomsmith" }, { ok: false });
  bad.end({ status: "complete", steps: 1, completed: 1, wallMs: 1 });
  const mismatch = await replayExact({
    trace: bad.toString(),
    transport: createMockTransport(),
  });
  assert.equal(mismatch.status, "mismatch");
  assert.equal(mismatch.steps[0].status, "replay_mismatch");
});
