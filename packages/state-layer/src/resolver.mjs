// Resolve a recorded material context against a current observation.
// One candidate is a binding; zero is not_found; more than one is ambiguous and
// must stop the caller. This module never picks a "first match".

import { normalizeMaterial, scoreEntity } from "./material.mjs";
import { normalizeObservation, observationStatus } from "./observation.mjs";

const DEFAULT_MAX_CANDIDATES = 8;

/**
 * @param {object} observation raw or normalized
 * @param {object} material
 * @param {{maxCandidates?: number}} [options]
 */
export function resolve(observation, material, options = {}) {
  const maxCandidates = options.maxCandidates ?? DEFAULT_MAX_CANDIDATES;
  const obs = normalizeObservation(observation);
  const norm = normalizeMaterial(material);
  const status = observationStatus(obs);
  const base = {
    material: norm,
    status,
    observation: {
      tab: obs.tab,
      url: obs.url,
      documentEpoch: obs.documentEpoch,
      observationSeq: obs.observationSeq,
      coverage: obs.coverage,
      freshness: obs.freshness,
    },
    best: null,
    candidates: [],
    heals: [],
    narrowedBy: [],
  };
  if (status !== "observed") {
    return base;
  }

  const scored = obs.entities
    .map((entity) => scoreEntity(entity, norm))
    .filter((candidate) => candidate !== null)
    .sort(
      (left, right) =>
        right.score - left.score || left.entity.id.localeCompare(right.entity.id),
    );

  if (scored.length === 0) {
    return { ...base, status: "not_found" };
  }

  let pool = scored;
  const narrowedBy = [];
  if (pool.length > 1 && norm.label) {
    const subset = pool.filter((candidate) => !candidate.drift.includes("label"));
    if (subset.length > 0 && subset.length < pool.length) {
      pool = subset;
      narrowedBy.push("label");
    }
  }
  if (pool.length > 1 && norm.region.length > 0) {
    const subset = pool.filter((candidate) => !candidate.drift.includes("region"));
    if (subset.length > 0 && subset.length < pool.length) {
      pool = subset;
      narrowedBy.push("region");
    }
  }
  if (pool.length > 1 && norm.stateBefore) {
    const keys = Object.keys(norm.stateBefore).map((key) => `state:${key}`);
    const subset = pool.filter(
      (candidate) => !candidate.drift.some((entry) => keys.includes(entry)),
    );
    if (subset.length > 0 && subset.length < pool.length) {
      pool = subset;
      narrowedBy.push("state");
    }
  }

  if (pool.length === 1) {
    const winner = pool[0];
    return {
      ...base,
      status: "ok",
      best: toCandidate(winner),
      candidates: [toCandidate(winner)],
      heals: healsOf(winner.drift),
      narrowedBy,
    };
  }

  return {
    ...base,
    status: "ambiguous",
    candidates: pool.slice(0, maxCandidates).map(toCandidate),
    narrowedBy,
  };
}

function toCandidate(scored) {
  const { entity } = scored;
  return {
    entityId: entity.id,
    role: entity.role,
    name: entity.displayName,
    kind: entity.kind,
    label: entity.label,
    region: entity.region,
    value: entity.value,
    checked: entity.checked,
    score: scored.score,
    drift: [...scored.drift],
    entity,
  };
}

function healsOf(drift) {
  return drift.map((entry) => {
    if (entry === "label") {
      return { strategy: "label", detail: "label differs from the record" };
    }
    if (entry === "region") {
      return { strategy: "region", detail: "region path differs from the record" };
    }
    return { strategy: "state", detail: `${entry} differs from the record` };
  });
}
