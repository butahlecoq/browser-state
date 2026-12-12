#!/usr/bin/env node
// Worked example: record a login + date flow against the in-memory transport,
// replay it from scratch on the next day, and show that the date is re-read.
//
// Run: node packages/state-layer/examples/login-flow.mjs

import {
  createMockTransport,
  createTraceWriter,
  replaySemantic,
} from "../src/index.mjs";

const DAY_ONE = "2026-12-12";
const DAY_TWO = "2026-12-13";

function record() {
  const trace = createTraceWriter({
    server: "mock",
    browseVersion: "mock-1",
    harness: "example",
    model: "none",
    limits: { steps: 20 },
    startUrl: "https://mock.test/login",
  });
  trace.call({
    tool: "mock.goto",
    args: { url: "/login" },
    result: { tab: "t1", url: "https://mock.test/login" },
    durationMs: 5,
    tab: "t1",
  });
  trace.intent({
    step: 1,
    kind: "goto",
    tab: "t1",
    observationSeq: 1,
    documentEpoch: 2,
    url: "/login",
  });
  trace.intent({
    step: 2,
    kind: "act",
    tab: "t1",
    observationSeq: 2,
    documentEpoch: 2,
    target: { role: "textbox", name: "Username", kind: "textbox", action: "fill" },
    material: { role: "textbox", name: "Username", kind: "textbox", label: "Username" },
    valueSource: { kind: "literal", value: "tomsmith" },
    effect: { kind: "value_equals", target: "Username", value: "tomsmith" },
  });
  trace.intent({
    step: 3,
    kind: "act",
    tab: "t1",
    observationSeq: 3,
    documentEpoch: 2,
    target: { role: "textbox", name: "Password", kind: "textbox", action: "fill" },
    material: { role: "textbox", name: "Password", kind: "textbox", label: "Password" },
    valueSource: { kind: "secret", handle: "login.password" },
    effect: {
      kind: "value_equals",
      target: "Password",
      value: "«secret:login.password»",
    },
  });
  trace.intent({
    step: 4,
    kind: "act",
    tab: "t1",
    observationSeq: 4,
    documentEpoch: 2,
    target: { role: "button", name: "Login", kind: "button", action: "click" },
    material: { role: "button", name: "Login", kind: "button" },
    effect: { kind: "text_present", text: "You logged into a secure area!" },
  });
  trace.intent({
    step: 5,
    kind: "read",
    tab: "t1",
    observationSeq: 5,
    documentEpoch: 3,
    fact: "date.today",
    entity: "report-date",
  });
  trace.intent({
    step: 6,
    kind: "act",
    tab: "t1",
    observationSeq: 6,
    documentEpoch: 3,
    target: { role: "textbox", name: "Report date", kind: "textbox", action: "fill" },
    material: { role: "textbox", name: "Report date", kind: "textbox", label: "Report date" },
    valueSource: {
      kind: "read",
      fact: "date.today",
      entity: "report-date",
      observed: DAY_ONE,
    },
  });
  trace.end({ status: "complete", steps: 6, completed: 6, wallMs: 1200 });
  return trace.toString();
}

const recorded = record();
const transport = createMockTransport({
  startRoute: "login",
  clock: () => DAY_TWO,
});
const report = await replaySemantic({
  trace: recorded,
  transport,
  readFact: async () => transport.getDate(),
  secrets: { "login.password": "SuperSecretPassword!" },
});

console.log(`recorded trace: ${recorded.trim().split("\n").length} lines`);
console.log(
  JSON.stringify(
    {
      status: report.status,
      completed: `${report.completed}/${report.total}`,
      drifts: report.drifts,
      wallMs: report.wallMs,
      steps: report.steps.map((step) => ({
        step: step.step,
        kind: step.kind,
        status: step.status,
        detail: step.detail ?? undefined,
      })),
    },
    null,
    2,
  ),
);

if (report.status !== "complete" || report.drifts.length !== 1) {
  process.exit(1);
}
