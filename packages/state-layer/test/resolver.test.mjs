import assert from "node:assert/strict";
import test from "node:test";

import { resolve } from "../src/index.mjs";

function observation(entities, overrides = {}) {
  return {
    tab: "t1",
    url: "https://mock.test/list",
    documentEpoch: 1,
    observationSeq: 7,
    coverage: "complete_in_scope",
    freshness: "observed",
    entities,
    ...overrides,
  };
}

const button = (id, name, region) => ({
  id,
  role: "button",
  name,
  kind: "button",
  region,
  actions: ["click"],
});

const list = observation([
  button("row1", "Delete", [
    { role: "main" },
    { role: "list" },
    { role: "row", name: "Row 1" },
  ]),
  button("row2", "Delete", [
    { role: "main" },
    { role: "list" },
    { role: "row", name: "Row 2" },
  ]),
  button("save", "Save", [
    { role: "main" },
    { role: "form", name: "Editor" },
  ]),
]);

test("a unique material match binds one candidate", () => {
  const result = resolve(list, { role: "button", name: "Save" });
  assert.equal(result.status, "ok");
  assert.equal(result.best.entityId, "save");
  assert.deepEqual(result.heals, []);
});

test("two identical names are ambiguous and are not narrowed by guesswork", () => {
  const result = resolve(list, { role: "button", name: "Delete" });
  assert.equal(result.status, "ambiguous");
  assert.equal(result.candidates.length, 2);
  assert.equal(result.best, null);
  assert.deepEqual(result.narrowedBy, []);
});

test("a recorded region narrows an ambiguous name", () => {
  const result = resolve(list, {
    role: "button",
    name: "Delete",
    region: [{ role: "row", name: "Row 2" }],
  });
  assert.equal(result.status, "ok");
  assert.equal(result.best.entityId, "row2");
  assert.deepEqual(result.narrowedBy, ["region"]);
  assert.deepEqual(result.heals, []);
});

test("a unique target with a moved region is ok plus an explicit heal", () => {
  const result = resolve(list, {
    role: "button",
    name: "Save",
    region: [{ role: "form", name: "Old editor" }],
  });
  assert.equal(result.status, "ok");
  assert.equal(result.best.entityId, "save");
  assert.deepEqual(result.heals.map((heal) => heal.strategy), ["region"]);
});

test("a renamed control is not_found, not a lookalike", () => {
  const renamed = observation([
    button("submit", "Submit", [
      { role: "main" },
      { role: "form", name: "Editor" },
    ]),
  ]);
  const result = resolve(renamed, { role: "button", name: "Save" });
  assert.equal(result.status, "not_found");
  assert.deepEqual(result.candidates, []);
});

test("a label narrows two same-named fields", () => {
  const form = observation([
    {
      id: "work",
      role: "textbox",
      name: "Email",
      kind: "textbox",
      label: "Work",
      region: [{ role: "form", name: "Contact" }],
      actions: ["fill"],
    },
    {
      id: "personal",
      role: "textbox",
      name: "Email",
      kind: "textbox",
      label: "Personal",
      region: [{ role: "form", name: "Contact" }],
      actions: ["fill"],
    },
  ]);
  const result = resolve(form, {
    role: "textbox",
    name: "Email",
    label: "Personal",
  });
  assert.equal(result.status, "ok");
  assert.equal(result.best.entityId, "personal");
  assert.deepEqual(result.narrowedBy, ["label"]);
});

test("state_before narrows two same-named checkboxes", () => {
  const boxes = observation([
    { id: "on", role: "checkbox", name: "Enable", kind: "checkbox", checked: true, actions: ["click"] },
    { id: "off", role: "checkbox", name: "Enable", kind: "checkbox", checked: false, actions: ["click"] },
  ]);
  const result = resolve(boxes, {
    role: "checkbox",
    name: "Enable",
    state_before: { checked: true },
  });
  assert.equal(result.status, "ok");
  assert.equal(result.best.entityId, "on");
  assert.deepEqual(result.narrowedBy, ["state"]);
});

test("an unobserved tab is unobserved, not an empty candidate list", () => {
  const result = resolve(observation([], { coverage: "unobserved" }), {
    name: "Save",
  });
  assert.equal(result.status, "unobserved");
  assert.deepEqual(result.candidates, []);
});

test("unknown freshness does not become a match", () => {
  const result = resolve(observation(list.entities, { freshness: "unknown" }), {
    name: "Save",
  });
  assert.equal(result.status, "unknown");
  assert.equal(result.best, null);
});
