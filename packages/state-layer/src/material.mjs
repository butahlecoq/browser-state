// Material context: the minimal facts that make a target the same target.
// Coordinates, CSS, DOM ids, and page title are deliberately absent.

import { normalizeName, normalizeRegion } from "./observation.mjs";

/** @typedef {import("./observation.mjs").Entity} Entity */

/**
 * @typedef {object} Material
 * @property {string|null} role
 * @property {string} name normalized
 * @property {string|null} kind
 * @property {string|null} label normalized
 * @property {{role: string, name: string}[]} region
 * @property {Record<string, unknown>|null} stateBefore
 * @property {string|null} action
 */

/** @returns {Material} */
export function normalizeMaterial(material) {
  if (!material || typeof material !== "object") {
    throw new TypeError("material must be an object");
  }
  const stateBefore = material.stateBefore ?? material.state_before ?? null;
  return {
    role: typeof material.role === "string" && material.role ? material.role : null,
    name: normalizeName(material.name),
    kind: typeof material.kind === "string" && material.kind ? material.kind : null,
    label: typeof material.label === "string" && material.label
      ? normalizeName(material.label)
      : null,
    region: normalizeRegion(material.region),
    stateBefore: stateBefore && typeof stateBefore === "object" ? { ...stateBefore } : null,
    action: typeof material.action === "string" && material.action ? material.action : null,
  };
}

/** Build material from an observed entity. Used when recording, not matching. */
export function materialOf(entity, { action, includeState = true } = {}) {
  const material = {
    role: entity.role,
    name: entity.displayName ?? entity.name,
    kind: entity.kind,
  };
  if (entity.label) {
    material.label = entity.label;
  }
  if (entity.region?.length) {
    material.region = entity.region.map((ancestor) => ({ ...ancestor }));
  }
  if (action) {
    material.action = action;
  }
  if (includeState) {
    const state = {};
    for (const key of ["checked", "expanded", "selected"]) {
      if (typeof entity[key] === "boolean") {
        state[key] = entity[key];
      }
    }
    if (Object.keys(state).length > 0) {
      material.stateBefore = state;
    }
  }
  return material;
}

/**
 * The recorded region path must appear in order inside the observed path.
 * Extra wrappers are tolerated; a missing or renamed ancestor is a drift.
 */
export function regionMatches(observed, expected) {
  if (!expected || expected.length === 0) {
    return true;
  }
  let index = 0;
  for (const ancestor of observed ?? []) {
    const wanted = expected[index];
    if (!wanted) {
      break;
    }
    const roleMatches = ancestor.role === wanted.role;
    const nameMatches = !wanted.name || ancestor.name === wanted.name;
    if (roleMatches && nameMatches) {
      index += 1;
    }
  }
  return index === expected.length;
}

/**
 * A role, name, or kind mismatch is not a candidate at all. Label, region, and
 * state mismatches are drift: they lower the score and are reported, so the
 * resolver can heal explicitly instead of silently accepting.
 */
export function scoreEntity(entity, material) {
  if (material.role && entity.role !== material.role) {
    return null;
  }
  if (material.name && entity.name !== material.name) {
    return null;
  }
  if (material.kind && entity.kind !== material.kind) {
    return null;
  }
  if (!material.role && !material.name) {
    return null;
  }
  let score = 100;
  const drift = [];
  if (material.label) {
    if (entity.label === material.label) {
      score += 10;
    } else {
      score -= 15;
      drift.push("label");
    }
  }
  if (material.region.length > 0) {
    if (regionMatches(entity.region, material.region)) {
      score += 10;
    } else {
      score -= 25;
      drift.push("region");
    }
  }
  if (material.stateBefore) {
    for (const [key, expected] of Object.entries(material.stateBefore)) {
      if (entity[key] !== expected) {
        score -= 30;
        drift.push(`state:${key}`);
      }
    }
  }
  return { entity, score, drift };
}
