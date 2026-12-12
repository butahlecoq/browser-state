import assert from "node:assert/strict";
import test from "node:test";

import {
  materialOf,
  normalizeMaterial,
  normalizeName,
  regionMatches,
  scoreEntity,
} from "../src/index.mjs";

const entity = (overrides = {}) => ({
  id: "e1",
  role: "button",
  name: "save",
  displayName: "Save",
  kind: "button",
  label: null,
  region: [{ role: "main", name: "" }, { role: "form", name: "editor" }],
  visible: true,
  actions: ["click"],
  ...overrides,
});

test("normalizeName trims, collapses, casefolds, and drops a required marker", () => {
  assert.equal(normalizeName("  User   Name * "), "user name");
  assert.equal(normalizeName(undefined), "");
});

test("normalizeMaterial accepts snake_case state and normalizes paths", () => {
  const material = normalizeMaterial({
    role: "checkbox",
    name: "Remember *",
    state_before: { checked: false },
    region: [{ role: "Form", name: "Login" }],
  });
  assert.equal(material.name, "remember");
  assert.deepEqual(material.stateBefore, { checked: false });
  assert.deepEqual(material.region, [{ role: "Form", name: "login" }]);
});

test("regionMatches allows extra wrappers but keeps order", () => {
  const observed = [
    { role: "main", name: "" },
    { role: "section", name: "account" },
    { role: "form", name: "editor" },
  ];
  assert.equal(regionMatches(observed, [{ role: "form", name: "editor" }]), true);
  assert.equal(
    regionMatches(observed, [
      { role: "form", name: "editor" },
      { role: "main", name: "" },
    ]),
    false,
  );
  assert.equal(regionMatches(observed, [{ role: "form", name: "old" }]), false);
});

test("materialOf records label, region, and state without coordinates", () => {
  const material = materialOf(
    entity({ role: "checkbox", kind: "checkbox", label: "Accept", checked: true }),
  );
  assert.equal(material.role, "checkbox");
  assert.equal(material.label, "Accept");
  assert.equal(material.region.length, 2);
  assert.deepEqual(material.stateBefore, { checked: true });
  assert.equal("x" in material, false);
  assert.equal("boundingBox" in material, false);
});

test("scoreEntity rejects a role or name mismatch", () => {
  const material = normalizeMaterial({ role: "button", name: "Save" });
  assert.equal(scoreEntity(entity(), material).score, 100);
  assert.equal(scoreEntity(entity({ role: "link" }), material), null);
  assert.equal(scoreEntity(entity({ name: "submit" }), material), null);
});

test("scoreEntity reports label and region drift instead of hiding it", () => {
  const material = normalizeMaterial({
    role: "button",
    name: "Save",
    label: "Old",
    region: [{ role: "form", name: "old" }],
  });
  const scored = scoreEntity(entity(), material);
  assert.ok(scored.drift.includes("label"));
  assert.ok(scored.drift.includes("region"));
  assert.ok(scored.score < 100);
});
