import assert from "node:assert/strict";
import test from "node:test";

import { verifyEffect } from "../src/index.mjs";

function observation(overrides = {}) {
  return {
    tab: "t1",
    url: "https://mock.test/secure",
    documentEpoch: 2,
    observationSeq: 3,
    coverage: "complete_in_scope",
    freshness: "observed",
    text: "You logged into a secure area!",
    entities: [
      {
        id: "date",
        role: "textbox",
        name: "Report date",
        kind: "textbox",
        label: "Report date",
        value: "2026-12-12",
        actions: ["fill"],
      },
      {
        id: "remember",
        role: "checkbox",
        name: "Remember",
        kind: "checkbox",
        checked: true,
        actions: ["click"],
      },
      { id: "row1", role: "button", name: "Delete", kind: "button", actions: ["click"] },
      { id: "row2", role: "button", name: "Delete", kind: "button", actions: ["click"] },
    ],
    ...overrides,
  };
}

test("text presence is satisfied on a fresh observation", () => {
  const result = verifyEffect(
    { kind: "text_present", text: "You logged into a secure area!" },
    observation(),
  );
  assert.equal(result.status, "satisfied");
});

test("text absence is inconclusive with partial coverage", () => {
  const result = verifyEffect(
    { kind: "text_absent", text: "error" },
    observation({ coverage: "partial" }),
  );
  assert.equal(result.status, "inconclusive");
});

test("text absence is conclusive when coverage is complete in scope", () => {
  const result = verifyEffect({ kind: "text_absent", text: "error" }, observation());
  assert.equal(result.status, "satisfied");
});

test("url matches a path or a full address", () => {
  assert.equal(
    verifyEffect({ kind: "url_matches", url: "/secure" }, observation()).status,
    "satisfied",
  );
  assert.equal(
    verifyEffect(
      { kind: "url_matches", url: "https://mock.test/secure" },
      observation(),
    ).status,
    "satisfied",
  );
  assert.equal(
    verifyEffect({ kind: "url_matches", url: "/login" }, observation()).status,
    "violated",
  );
});

test("control state compares the live property", () => {
  assert.equal(
    verifyEffect(
      { kind: "control_state", target: "Remember", state: "checked", value: "true" },
      observation(),
    ).status,
    "satisfied",
  );
  assert.equal(
    verifyEffect(
      { kind: "control_state", target: "Remember", state: "checked", value: "false" },
      observation(),
    ).status,
    "violated",
  );
});

test("value equals resolves a secret placeholder", () => {
  const effect = {
    kind: "value_equals",
    target: "Report date",
    value: "«secret:report.date»",
  };
  assert.equal(
    verifyEffect(effect, observation(), { secrets: { "report.date": "2026-12-12" } }).status,
    "satisfied",
  );
  assert.equal(verifyEffect(effect, observation(), { secrets: {} }).status, "inconclusive");
});

test("a count is conclusive only with complete coverage", () => {
  const effect = { kind: "count", scope: { role: "button" }, count: 2 };
  assert.equal(verifyEffect(effect, observation()).status, "satisfied");
  assert.equal(
    verifyEffect(effect, observation({ coverage: "partial" })).status,
    "inconclusive",
  );
});

test("entity_present accepts an ambiguous match as present", () => {
  const result = verifyEffect(
    { kind: "entity_present", target: "Delete" },
    observation(),
  );
  assert.equal(result.status, "satisfied");
  assert.match(result.detail, /ambiguous/);
});

test("unknown freshness is inconclusive for every effect", () => {
  const unknown = observation({ freshness: "unknown" });
  assert.equal(
    verifyEffect({ kind: "text_present", text: "secure" }, unknown).status,
    "inconclusive",
  );
  assert.equal(verifyEffect({ kind: "url_matches", url: "/secure" }, unknown).status, "inconclusive");
  assert.equal(
    verifyEffect({ kind: "entity_present", target: "Save" }, unknown).status,
    "inconclusive",
  );
});
