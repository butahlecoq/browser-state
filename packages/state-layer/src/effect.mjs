// Three-valued effect verification. `inconclusive` is not success: it means the
// observation cannot prove or disprove the effect. Absence is only conclusive
// when coverage is complete in the declared scope.

import {
  isCompleteInScope,
  normalizeName,
  normalizeObservation,
  normalizeText,
  observationStatus,
} from "./observation.mjs";
import { resolve } from "./resolver.mjs";

const SECRET_PLACEHOLDER = /^«secret:([^»]+)»$/;

/**
 * @returns {{status: "satisfied"|"violated"|"inconclusive", detail: string, observed?: object}}
 */
export function verifyEffect(effect, observation, options = {}) {
  if (!effect || typeof effect !== "object" || typeof effect.kind !== "string") {
    return inconclusive("effect kind is missing");
  }
  const obs = normalizeObservation(observation);
  const state = observationStatus(obs);
  if (state !== "observed") {
    return inconclusive(`observation is ${state}`);
  }

  switch (effect.kind) {
    case "text_present":
      return verifyText(effect, obs, false);
    case "text_absent":
      return verifyText(effect, obs, true);
    case "url_matches":
      return verifyUrl(effect, obs);
    case "control_state":
      return verifyControlState(effect, obs);
    case "value_equals":
      return verifyValue(effect, obs, options);
    case "count":
      return verifyCount(effect, obs);
    case "entity_present":
      return verifyEntityPresent(effect, obs);
    default:
      return inconclusive(`unknown effect kind ${effect.kind}`);
  }
}

function verifyText(effect, obs, absent) {
  const expected = normalizeText(effect.text);
  if (!expected) {
    return inconclusive("text effect has no text");
  }
  if (absent && !isCompleteInScope(obs)) {
    return inconclusive("absence cannot be proven with partial coverage");
  }
  const found = pageText(obs).includes(expected);
  if (absent) {
    return found
      ? { status: "violated", detail: `text "${effect.text}" is present` }
      : { status: "satisfied", detail: `text "${effect.text}" is absent` };
  }
  return found
    ? { status: "satisfied", detail: `text "${effect.text}" is present` }
    : { status: "violated", detail: `text "${effect.text}" is absent` };
}

function pageText(obs) {
  const parts = [];
  if (obs.text) {
    parts.push(obs.text);
  }
  for (const entity of obs.entities) {
    parts.push(entity.displayName, entity.text, entity.label);
    if (typeof entity.value === "string") {
      parts.push(entity.value);
    }
  }
  return normalizeText(parts.filter(Boolean).join(" \n "));
}

function verifyUrl(effect, obs) {
  if (typeof effect.url !== "string" || effect.url.length === 0) {
    return inconclusive("url effect has no url");
  }
  return urlMatches(obs.url, effect.url)
    ? { status: "satisfied", detail: `url matches ${effect.url}`, observed: { url: obs.url } }
    : { status: "violated", detail: `url ${obs.url} does not match ${effect.url}`, observed: { url: obs.url } };
}

function urlMatches(actual, expected) {
  if (!actual) {
    return false;
  }
  try {
    const current = new URL(actual);
    if (expected.startsWith("/")) {
      const path = expected.replace(/\/+$/, "") || "/";
      return current.pathname === path || current.pathname.startsWith(`${path}/`);
    }
    const wanted = new URL(expected);
    return (
      current.origin === wanted.origin &&
      current.pathname.replace(/\/+$/, "") === wanted.pathname.replace(/\/+$/, "")
    );
  } catch {
    return actual.includes(expected);
  }
}

function verifyControlState(effect, obs) {
  const match = findByName(obs, effect.target);
  if (match.status === "not_found") {
    return { status: "violated", detail: `control ${effect.target} is absent` };
  }
  if (match.status === "ambiguous") {
    return inconclusive(`control ${effect.target} is ambiguous`);
  }
  const key = effect.state;
  if (!["checked", "expanded", "selected"].includes(key)) {
    return inconclusive("control_state needs checked, expanded, or selected");
  }
  const expected = asBoolean(effect.value);
  const actual = match.entity[key];
  const observed = { [key]: actual };
  return actual === expected
    ? { status: "satisfied", detail: `${key} is ${expected}`, observed }
    : { status: "violated", detail: `${key} is ${actual}, expected ${expected}`, observed };
}

function verifyValue(effect, obs, options) {
  const match = findByName(obs, effect.target);
  if (match.status === "not_found") {
    return { status: "violated", detail: `field ${effect.target} is absent` };
  }
  if (match.status === "ambiguous") {
    return inconclusive(`field ${effect.target} is ambiguous`);
  }
  let expected = String(effect.value ?? "");
  const placeholder = expected.match(SECRET_PLACEHOLDER);
  if (placeholder) {
    const handle = placeholder[1];
    if (!(handle in (options.secrets ?? {}))) {
      return inconclusive(`secret ${handle} is not available for comparison`);
    }
    expected = String(options.secrets[handle]);
  }
  const actual = match.entity.value === undefined || match.entity.value === null
    ? ""
    : String(match.entity.value);
  const observed = { value: actual };
  return actual === expected
    ? { status: "satisfied", detail: "value equals the expected value", observed }
    : { status: "violated", detail: "value differs from the expected value", observed };
}

function verifyCount(effect, obs) {
  if (!isCompleteInScope(obs)) {
    return inconclusive("count cannot be proven with partial coverage");
  }
  if (!Number.isInteger(effect.count) || effect.count < 0) {
    return inconclusive("count effect has no count");
  }
  const scope = effect.scope;
  let entities = obs.entities.filter((entity) => entity.visible);
  if (scope && typeof scope === "object") {
    if (scope.role) {
      entities = entities.filter((entity) => entity.role === scope.role);
    }
    if (scope.name) {
      const name = normalizeName(scope.name);
      entities = entities.filter((entity) => entity.name === name);
    }
  } else if (typeof scope === "string" && scope) {
    entities = entities.filter((entity) => entity.role === scope);
  }
  return entities.length === effect.count
    ? { status: "satisfied", detail: `count is ${effect.count}`, observed: { count: entities.length } }
    : { status: "violated", detail: `count is ${entities.length}, expected ${effect.count}`, observed: { count: entities.length } };
}

function verifyEntityPresent(effect, obs) {
  const match = findByName(obs, effect.target);
  if (match.status === "ok") {
    return { status: "satisfied", detail: `${effect.target} is present`, observed: { id: match.entity.id } };
  }
  if (match.status === "ambiguous") {
    return {
      status: "satisfied",
      detail: `${effect.target} is present but ambiguous`,
      observed: { candidates: match.candidates.length },
    };
  }
  return { status: "violated", detail: `${effect.target} is absent` };
}

function findByName(obs, target) {
  const result = resolve(obs, { name: target });
  if (result.status === "ok") {
    return { status: "ok", entity: result.best.entity };
  }
  if (result.status === "ambiguous") {
    return { status: "ambiguous", candidates: result.candidates };
  }
  return { status: "not_found" };
}

function asBoolean(value) {
  if (value === "true") {
    return true;
  }
  if (value === "false") {
    return false;
  }
  return value;
}

function inconclusive(detail) {
  return { status: "inconclusive", detail };
}
