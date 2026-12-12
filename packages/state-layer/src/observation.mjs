// Normalized observation model shared by the resolver, effects, and replay.
// The transport returns raw observations; everything downstream reads this
// shape, so a backend cannot leak its own node ids into the contract.

export const COVERAGE = Object.freeze([
  "unobserved",
  "partial",
  "complete_in_scope",
  "unsupported",
]);

/**
 * Accessible names are compared after trimming, collapsing whitespace,
 * casefolding, and dropping a required-field marker (`*`).
 */
export function normalizeName(value) {
  if (typeof value !== "string") {
    return "";
  }
  return value
    .replace(/\s+/g, " ")
    .trim()
    .replace(/\s*\*+$/, "")
    .toLocaleLowerCase("en-US");
}

export function normalizeText(value) {
  if (value === null || value === undefined) {
    return "";
  }
  return String(value).replace(/\s+/g, " ").trim().toLocaleLowerCase("en-US");
}

export function normalizeRegion(region) {
  if (!Array.isArray(region)) {
    return [];
  }
  return region.slice(0, 3).map((ancestor) => ({
    role: typeof ancestor?.role === "string" ? ancestor.role : "",
    name: normalizeName(ancestor?.name),
  }));
}

/**
 * @typedef {object} Entity
 * @property {string} id
 * @property {string} role
 * @property {string} name normalized accessible name
 * @property {string} displayName original accessible name
 * @property {string} kind control kind (defaults to role)
 * @property {string|null} label normalized label
 * @property {{role: string, name: string}[]} region
 * @property {string|undefined} value
 * @property {boolean|undefined} checked
 * @property {boolean|undefined} expanded
 * @property {boolean|undefined} selected
 * @property {boolean} visible
 * @property {string[]} actions
 * @property {string|undefined} text
 */

/** @returns {Entity} */
export function normalizeEntity(entity) {
  if (!entity || typeof entity !== "object") {
    throw new TypeError("entity must be an object");
  }
  if (typeof entity.id !== "string" || entity.id.length === 0) {
    throw new TypeError("entity.id must be a non-empty string");
  }
  if (typeof entity.role !== "string" || entity.role.length === 0) {
    throw new TypeError(`entity ${entity.id} needs a role`);
  }
  return {
    id: entity.id,
    role: entity.role,
    name: normalizeName(entity.name),
    displayName: typeof entity.name === "string" ? entity.name : "",
    kind: typeof entity.kind === "string" ? entity.kind : entity.role,
    label: entity.label === undefined || entity.label === null
      ? null
      : normalizeName(entity.label),
    region: normalizeRegion(entity.region),
    value: entity.value,
    checked: entity.checked,
    expanded: entity.expanded,
    selected: entity.selected,
    visible: entity.visible !== false,
    actions: Array.isArray(entity.actions) ? [...entity.actions] : [],
    text: typeof entity.text === "string" ? entity.text : undefined,
  };
}

/**
 * @typedef {object} Observation
 * @property {string} tab
 * @property {string} url
 * @property {number} documentEpoch
 * @property {number} observationSeq
 * @property {string} coverage
 * @property {string} freshness
 * @property {string|undefined} text page-level text when the backend has it
 * @property {Entity[]} entities
 */

/** @returns {Observation} */
export function normalizeObservation(raw) {
  if (!raw || typeof raw !== "object") {
    throw new TypeError("observation must be an object");
  }
  return {
    tab: typeof raw.tab === "string" ? raw.tab : "default",
    url: typeof raw.url === "string" ? raw.url : "",
    documentEpoch: Number.isInteger(raw.documentEpoch) ? raw.documentEpoch : 0,
    observationSeq: Number.isInteger(raw.observationSeq) ? raw.observationSeq : 0,
    coverage: COVERAGE.includes(raw.coverage) ? raw.coverage : "complete_in_scope",
    freshness: ["observed", "dirty", "unknown"].includes(raw.freshness)
      ? raw.freshness
      : "observed",
    text: typeof raw.text === "string" ? raw.text : undefined,
    entities: Array.isArray(raw.entities) ? raw.entities.map(normalizeEntity) : [],
  };
}

/**
 * `unobserved` is not an empty page, and `unknown` is not `fresh`.
 * Callers use this instead of testing `entities.length`.
 */
export function observationStatus(observation) {
  if (!observation) {
    return "unobserved";
  }
  if (observation.coverage === "unobserved" || observation.coverage === "unsupported") {
    return "unobserved";
  }
  if (observation.freshness === "unknown") {
    return "unknown";
  }
  return "observed";
}

export function isCompleteInScope(observation) {
  return observation?.coverage === "complete_in_scope";
}

/** True when an entity is a visible member of the current scope. */
export function isUsable(entity) {
  return entity.visible !== false;
}
