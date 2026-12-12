// Replay engines. Exact mode repeats raw calls; semantic mode re-resolves
// targets, re-reads values, verifies effects, and never retries a dispatch.
//
// A transport supplies `call`, `goto`, `observe`, `act`, and `tabs`:
//   call(tool, args, {tab}) -> raw result
//   goto({tab, url})        -> observation
//   observe({tab})          -> observation
//   act({tab, entityId, action, value}) -> {status: "ok"|"unknown"|"failed"}
//   tabs({action, tab, url})-> tabs result
// Observations are normalized by the engine; a backend may return raw objects.

import { isDeepStrictEqual } from "node:util";

import { verifyEffect } from "./effect.mjs";
import {
  normalizeObservation,
  observationStatus,
} from "./observation.mjs";
import { resolveValue } from "./provenance.mjs";
import { resolve } from "./resolver.mjs";
import { intentsOf, readTrace } from "./trace.mjs";

export async function replayExact({ trace, transport, compareResult, secrets = {} }) {
  const started = Date.now();
  const events = normalizeTrace(trace);
  const steps = [];
  let status = "complete";

  for (const event of events) {
    if (event.type === "call") {
      try {
        const actual = await transport.call(event.tool, event.args ?? {}, {
          tab: event.tab,
        });
        const matched = compareResult
          ? compareResult(event, actual)
          : isDeepStrictEqual(actual, event.result);
        steps.push({
          seq: event.seq,
          tool: event.tool,
          status: matched ? "ok" : "replay_mismatch",
          expected: event.result,
          actual,
        });
        if (!matched && status === "complete") {
          status = "mismatch";
        }
      } catch (error) {
        steps.push({
          seq: event.seq,
          tool: event.tool,
          status: "transport_error",
          detail: error.message,
        });
        status = "failed";
      }
      continue;
    }
    if (event.type === "intent" && event.effect) {
      try {
        const observation = normalizeObservation(
          await transport.observe({ tab: event.tab }),
        );
        const effect = verifyEffect(event.effect, observation, { secrets });
        steps.push({ step: event.step, status: effect.status, effect });
        if (effect.status === "violated") {
          status = "failed";
        } else if (effect.status === "inconclusive" && status === "complete") {
          status = "incomplete";
        }
      } catch (error) {
        steps.push({ step: event.step, status: "transport_error", detail: error.message });
        status = "failed";
      }
    }
  }

  return {
    mode: "exact",
    status,
    steps,
    wallMs: Date.now() - started,
  };
}

export async function replaySemantic({
  trace,
  transport,
  readFact,
  evalExpr,
  secrets = {},
  policy = {},
}) {
  const started = Date.now();
  const events = normalizeTrace(trace);
  const intents = intentsOf(events);
  const healRatio = policy.healRatio ?? 0.2;
  const maxHeals =
    policy.maxHeals ?? Math.max(1, Math.floor(intents.length * healRatio));
  const waitAttempts = policy.waitAttempts ?? 10;
  const waitMs = policy.waitMs ?? 10;

  const observations = new Map();
  const results = [];
  const heals = [];
  const drifts = [];
  let healCount = 0;
  let status = "complete";
  let stopped = false;

  const observe = async (tab, { fresh = false } = {}) => {
    if (!fresh && observations.has(tab)) {
      return observations.get(tab);
    }
    const observation = normalizeObservation(await transport.observe({ tab }));
    observations.set(tab, observation);
    return observation;
  };

  const stop = (entry) => {
    if (status === "complete" || status === "incomplete") {
      status = entry.status;
    }
    stopped = true;
    results.push(entry);
  };

  for (const intent of intents) {
    if (stopped) {
      results.push({
        step: intent.step,
        kind: intent.kind,
        status: "not_attempted",
      });
      continue;
    }
    const result = {
      step: intent.step,
      kind: intent.kind,
      status: "complete",
      heals: [],
      drift: null,
      detail: null,
    };
    try {
      if (intent.kind === "goto") {
        const observation = normalizeObservation(
          await transport.goto({ tab: intent.tab, url: intent.url }),
        );
        observations.set(intent.tab, observation);
        result.url = observation.url;
        result.documentEpoch = observation.documentEpoch;
      } else if (intent.kind === "read") {
        if (typeof readFact !== "function") {
          throw new Error("readFact is not configured");
        }
        result.value = await readFact(intent.fact, { entity: intent.entity });
      } else if (intent.kind === "act") {
        const observation = await observe(intent.tab);
        const resolution = resolve(observation, intent.material ?? intent.target);
        result.resolution = {
          status: resolution.status,
          narrowedBy: resolution.narrowedBy,
          candidates: resolution.candidates.map((candidate) => ({
            entityId: candidate.entityId,
            name: candidate.name,
            region: candidate.region,
            score: candidate.score,
            drift: candidate.drift,
          })),
        };
        if (resolution.status !== "ok") {
          result.status =
            resolution.status === "ambiguous"
              ? "target_ambiguous"
              : resolution.status === "not_found"
                ? "target_not_found"
                : "unobserved";
          result.detail =
            resolution.status === "ambiguous"
              ? "multiple candidates; refusing to guess"
              : resolution.status === "not_found"
                ? "no candidate matches the material context"
                : `observation is ${resolution.status}`;
          stop(result);
          continue;
        }
        if (intent.document_epoch !== undefined && intent.document_epoch !== observation.documentEpoch) {
          result.epochDrift = {
            from: intent.document_epoch,
            to: observation.documentEpoch,
          };
        }
        if (resolution.heals.length > 0) {
          healCount += 1;
          result.heals = resolution.heals;
          heals.push({ step: intent.step, heals: resolution.heals });
          if (healCount > maxHeals) {
            result.status = "heal_budget_exceeded";
            result.detail = `heal budget ${maxHeals} exceeded`;
            stop(result);
            continue;
          }
        }

        let value;
        if (intent.value_source) {
          const resolvedValue = await resolveValue(intent.value_source, {
            readFact,
            evalExpr,
            secrets,
          });
          if (!resolvedValue.ok) {
            result.status = "blocked";
            result.detail = resolvedValue.detail;
            stop(result);
            continue;
          }
          value = resolvedValue.value;
          if (resolvedValue.drift) {
            result.drift = resolvedValue.drift;
            drifts.push({ step: intent.step, ...resolvedValue.drift });
          }
        }

        const action =
          intent.target?.action ?? intent.material?.action;
        if (!action) {
          result.status = "target_not_found";
          result.detail = "intent has no action";
          stop(result);
          continue;
        }
        const dispatch = await transport.act({
          tab: intent.tab,
          entityId: resolution.best.entityId,
          action,
          value,
        });
        result.dispatch = dispatch;
        if (!dispatch || dispatch.status === "unknown") {
          result.status = "dispatch_unknown";
          result.detail = "response lost after dispatch; not retrying";
          status = "unknown";
          stopped = true;
          results.push(result);
          continue;
        }
        if (dispatch.status !== "ok") {
          result.status = "dispatch_failed";
          result.detail = dispatch.detail ?? "dispatch was rejected";
          stop(result);
          continue;
        }

        const after = await observe(intent.tab, { fresh: true });
        const effectSpec = intent.effect;
        if (effectSpec) {
          const effect = verifyEffect(effectSpec, after, { secrets });
          result.effect = effect;
          if (effect.status === "satisfied") {
            result.status = "complete";
          } else if (effect.status === "inconclusive") {
            result.status = "inconclusive";
            if (status === "complete") {
              status = "incomplete";
            }
          } else {
            result.status = "effect_violated";
            result.detail = effect.detail;
            stop(result);
            continue;
          }
        }
      } else if (intent.kind === "verify") {
        const observation = await observe(intent.tab, { fresh: true });
        const effect = verifyEffect(intent.effect, observation, { secrets });
        result.effect = effect;
        if (effect.status === "satisfied") {
          result.status = "complete";
        } else if (effect.status === "inconclusive") {
          result.status = "inconclusive";
          if (status === "complete") {
            status = "incomplete";
          }
        } else {
          result.status = "effect_violated";
          result.detail = effect.detail;
          stop(result);
          continue;
        }
      } else if (intent.kind === "wait") {
        let satisfied = false;
        for (let attempt = 0; attempt < waitAttempts; attempt += 1) {
          const observation = await observe(intent.tab, { fresh: true });
          const effect = verifyEffect(intent.effect, observation, { secrets });
          result.effect = effect;
          if (effect.status === "satisfied") {
            satisfied = true;
            break;
          }
          if (effect.status === "violated") {
            break;
          }
          if (waitMs > 0) {
            await new Promise((resolvePromise) => setTimeout(resolvePromise, waitMs));
          }
        }
        if (!satisfied) {
          result.status = "inconclusive";
          result.detail = "wait condition did not settle";
          if (status === "complete") {
            status = "incomplete";
          }
        }
      } else if (intent.kind === "tab") {
        result.tabs = await transport.tabs({
          action: intent.action ?? "list",
          tab: intent.tab,
          url: intent.url,
        });
      } else {
        result.status = "unsupported";
        result.detail = `unsupported intent kind ${intent.kind}`;
      }
    } catch (error) {
      result.status = "transport_error";
      result.detail = error.message;
      stop(result);
      continue;
    }
    results.push(result);
  }

  const completed = results.filter((entry) => entry.status === "complete").length;
  return {
    mode: "semantic",
    status,
    completed,
    total: intents.length,
    steps: results,
    heals,
    drifts,
    wallMs: Date.now() - started,
  };
}

function normalizeTrace(trace) {
  return typeof trace === "string" ? readTrace(trace) : trace;
}

/** Guard for callers that want to refuse an unobserved tab before acting. */
export function requireObserved(observation) {
  const status = observationStatus(observation);
  if (status !== "observed") {
    throw new Error(`tab is ${status}`);
  }
}
