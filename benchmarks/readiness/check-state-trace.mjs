#!/usr/bin/env node
// Validate a state trace v1 JSONL file against docs/spec-state-layer-v1.ru.md §8.
//
// JSON Schema cannot express seq continuity, "end is last", effect references,
// or redaction. This checker is the authoritative gate; the schema documents
// the shape for external producers.

import { readFileSync } from "node:fs";
import { pathToFileURL } from "node:url";

const TYPES = new Set([
  "session",
  "call",
  "intent",
  "effect",
  "annotation",
  "end",
]);
const INTENT_KINDS = new Set([
  "goto",
  "resolve",
  "read",
  "act",
  "wait",
  "verify",
  "tab",
]);
const ACTIONS = new Set([
  "click",
  "fill",
  "select",
  "check",
  "uncheck",
  "upload",
  "hover",
]);
const EFFECT_KINDS = new Set([
  "text_present",
  "text_absent",
  "url_matches",
  "control_state",
  "value_equals",
  "count",
  "entity_present",
]);
const EFFECT_STATUSES = new Set(["satisfied", "violated", "inconclusive"]);
const END_STATUSES = new Set([
  "complete",
  "failed",
  "unknown",
  "recorder_failed",
  "aborted",
]);
const VALUE_KINDS = new Set(["literal", "read", "expr", "template", "secret"]);

// Keys that must never carry a raw value at the default `keys` redaction level.
const FORBIDDEN_KEYS = new Set([
  "cookie",
  "cookies",
  "set-cookie",
  "authorization",
  "password",
  "token",
  "access_token",
  "refresh_token",
  "secret",
  "api_key",
  "apikey",
]);

const SECRET_PLACEHOLDER = /^«secret:[^»]+»$/;

const isObject = (value) =>
  value !== null && typeof value === "object" && !Array.isArray(value);
const isNonEmptyString = (value) =>
  typeof value === "string" && value.length > 0;
const isInt = (value) => Number.isInteger(value);
const isRedacted = (value) =>
  value === null ||
  value === "" ||
  (typeof value === "string" && SECRET_PLACEHOLDER.test(value)) ||
  (isObject(value) && value.redacted === true);

export function parseTrace(text) {
  if (typeof text !== "string") {
    throw new TypeError("trace must be a string");
  }
  const lines = text.split("\n");
  const events = [];
  const errors = [];
  const push = (line, code, message) => errors.push({ line, code, message });

  lines.forEach((raw, index) => {
    const line = index + 1;
    if (raw.trim() === "") {
      return;
    }
    let value;
    try {
      value = JSON.parse(raw);
    } catch (error) {
      push(line, "parse", `invalid JSON: ${error.message}`);
      return;
    }
    if (!isObject(value)) {
      push(line, "parse", "line is not a JSON object");
      return;
    }
    events.push({ line, value });
  });

  return { events, errors };
}

export function validateTrace(text) {
  const { events, errors } = parseTrace(text);
  const push = (line, code, message) => errors.push({ line, code, message });

  if (events.length === 0) {
    push(1, "empty", "trace has no events");
    return { ok: false, errors };
  }

  const sessionLines = [];
  const endLines = [];
  const intentSteps = new Set();
  let sawEnd = false;
  let steps = 0;

  events.forEach(({ line, value }, index) => {
    const expectedSeq = index + 1;
    if (sawEnd) {
      push(line, "after_end", "event appears after the end line");
    }
    if (!("v" in value)) {
      push(line, "missing_v", "missing v");
    } else if (value.v !== 1) {
      push(line, "bad_v", `v must be 1, got ${JSON.stringify(value.v)}`);
    }
    if (!("seq" in value)) {
      push(line, "missing_seq", "missing seq");
    } else if (!isInt(value.seq)) {
      push(line, "bad_seq", "seq must be an integer");
    } else if (value.seq !== expectedSeq) {
      push(line, "seq_order", `expected seq ${expectedSeq}, got ${value.seq}`);
    }
    if (!("session" in value) || !isNonEmptyString(value.session)) {
      push(line, "bad_session", "session must be a non-empty string");
    }
    if (!("ts" in value) || typeof value.ts !== "string") {
      push(line, "bad_ts", "ts must be a string");
    } else if (Number.isNaN(Date.parse(value.ts))) {
      push(line, "bad_ts", "ts is not a parseable timestamp");
    }

    const type = value.type;
    if (!TYPES.has(type)) {
      push(line, "unknown_type", `unknown type ${JSON.stringify(type)}`);
      return;
    }
    if (index === 0 && type !== "session") {
      push(line, "first_not_session", "first event must be session");
    }
    if (type === "session") {
      sessionLines.push(line);
      for (const key of ["server", "browse_version", "harness"]) {
        if (!isNonEmptyString(value[key])) {
          push(line, `bad_session_${key}`, `session.${key} must be a non-empty string`);
        }
      }
      if (typeof value.model !== "string") {
        push(line, "bad_session_model", "session.model must be a string");
      }
      if (!isObject(value.limits)) {
        push(line, "bad_session_limits", "session.limits must be an object");
      }
      if ("start_url" in value && typeof value.start_url !== "string") {
        push(line, "bad_start_url", "start_url must be a string");
      }
    } else if (type === "call") {
      if (!isNonEmptyString(value.tool)) {
        push(line, "bad_call_tool", "call.tool must be a non-empty string");
      }
      if (!isObject(value.args)) {
        push(line, "bad_call_args", "call.args must be an object");
      }
      if (!("result" in value)) {
        push(line, "missing_call_result", "call.result is required");
      }
      if (!("error" in value)) {
        push(line, "missing_call_error", "call.error is required (null when ok)");
      } else if (
        value.error !== null &&
        typeof value.error !== "string" &&
        !isObject(value.error)
      ) {
        push(line, "bad_call_error", "call.error must be null, string, or object");
      }
      if (!isInt(value.duration_ms) && !Number.isFinite(value.duration_ms)) {
        push(line, "bad_duration", "call.duration_ms must be a number");
      } else if (value.duration_ms < 0) {
        push(line, "bad_duration", "call.duration_ms must be >= 0");
      }
    } else if (type === "intent") {
      steps += 1;
      if (!isInt(value.step) || value.step < 1) {
        push(line, "bad_step", "intent.step must be an integer >= 1");
      } else {
        intentSteps.add(value.step);
      }
      if (!INTENT_KINDS.has(value.kind)) {
        push(line, "bad_intent_kind", `unknown intent kind ${JSON.stringify(value.kind)}`);
      }
      if (!isNonEmptyString(value.tab)) {
        push(line, "bad_tab", "intent.tab must be a non-empty string");
      }
      if (!isInt(value.observation_seq) || value.observation_seq < 0) {
        push(line, "bad_observation_seq", "observation_seq must be an integer >= 0");
      }
      if (!isInt(value.document_epoch) || value.document_epoch < 0) {
        push(line, "bad_document_epoch", "document_epoch must be an integer >= 0");
      }
      if (value.kind === "act") {
        if (!isObject(value.target)) {
          push(line, "missing_target", "act requires target");
        }
        if (!isObject(value.material)) {
          push(line, "missing_material", "act requires material");
        }
      }
      if (value.kind === "read" && !isNonEmptyString(value.fact)) {
        push(line, "missing_fact", "read requires fact");
      }
      if (value.kind === "goto" && !isNonEmptyString(value.url)) {
        push(line, "missing_url", "goto requires url");
      }
      if (value.kind === "verify" && !isObject(value.effect)) {
        push(line, "missing_effect", "verify requires effect");
      }
      if ("target" in value) {
        validateTarget(value.target, line, push);
      }
      if ("value_source" in value) {
        validateValueSource(value.value_source, line, push);
      }
      if ("effect" in value) {
        validateEffectSpec(value.effect, line, push);
      }
    } else if (type === "effect") {
      if (!isInt(value.step) || value.step < 1) {
        push(line, "bad_effect_step", "effect.step must be an integer >= 1");
      } else if (!intentSteps.has(value.step)) {
        push(line, "effect_unknown_step", `effect references unknown step ${value.step}`);
      }
      if (!EFFECT_STATUSES.has(value.status)) {
        push(line, "bad_effect_status", `bad effect status ${JSON.stringify(value.status)}`);
      }
      if ("detail" in value && typeof value.detail !== "string") {
        push(line, "bad_effect_detail", "effect.detail must be a string");
      }
      if ("observed" in value && !isObject(value.observed)) {
        push(line, "bad_effect_observed", "effect.observed must be an object");
      }
    } else if (type === "annotation") {
      if (!isNonEmptyString(value.key)) {
        push(line, "bad_annotation_key", "annotation.key must be a non-empty string");
      }
      if (!("value" in value)) {
        push(line, "missing_annotation_value", "annotation.value is required");
      }
    } else if (type === "end") {
      sawEnd = true;
      endLines.push(line);
      if (!END_STATUSES.has(value.status)) {
        push(line, "bad_end_status", `bad end status ${JSON.stringify(value.status)}`);
      }
      for (const key of ["steps", "completed", "llm_calls"]) {
        if (!isInt(value[key]) || value[key] < 0) {
          push(line, `bad_end_${key}`, `end.${key} must be an integer >= 0`);
        }
      }
      if (!Number.isFinite(value.wall_ms) || value.wall_ms < 0) {
        push(line, "bad_end_wall", "end.wall_ms must be a number >= 0");
      }
      if (isInt(value.steps) && isInt(value.completed) && value.completed > value.steps) {
        push(line, "end_completed_gt_steps", "end.completed cannot exceed end.steps");
      }
    }

    scanSecrets(value, line, "$", push);
  });

  if (sessionLines.length === 0) {
    push(events[0].line, "missing_session", "trace has no session line");
  } else if (sessionLines.length > 1) {
    for (const line of sessionLines.slice(1)) {
      push(line, "duplicate_session", "trace has more than one session line");
    }
  }
  if (endLines.length === 0) {
    push(events[events.length - 1].line, "missing_end", "trace has no end line");
  } else if (endLines.length > 1) {
    for (const line of endLines.slice(1)) {
      push(line, "duplicate_end", "trace has more than one end line");
    }
  }
  const last = events[events.length - 1].value;
  if (last.type !== "end") {
    push(events[events.length - 1].line, "end_not_last", "last event must be end");
  }

  errors.sort((a, b) => a.line - b.line || a.code.localeCompare(b.code));
  return { ok: errors.length === 0, errors, events: events.length, steps };
}

function validateTarget(target, line, push) {
  if (!isObject(target)) {
    push(line, "bad_target", "target must be an object");
    return;
  }
  for (const key of ["role", "name"]) {
    if (!isNonEmptyString(target[key])) {
      push(line, `bad_target_${key}`, `target.${key} must be a non-empty string`);
    }
  }
  if (!ACTIONS.has(target.action)) {
    push(line, "bad_target_action", `bad target action ${JSON.stringify(target.action)}`);
  }
  if ("region" in target) {
    if (!Array.isArray(target.region)) {
      push(line, "bad_target_region", "target.region must be an array");
    } else if (target.region.length > 3) {
      push(line, "target_region_too_deep", "target.region must have at most 3 entries");
    } else {
      for (const ancestor of target.region) {
        if (!isObject(ancestor) || !isNonEmptyString(ancestor.role)) {
          push(line, "bad_target_region_entry", "region entries require a role");
        }
      }
    }
  }
}

function validateValueSource(source, line, push) {
  if (!isObject(source) || !VALUE_KINDS.has(source.kind)) {
    push(line, "bad_value_source", "value_source.kind is missing or unknown");
    return;
  }
  if (source.kind === "literal" && typeof source.value !== "string") {
    push(line, "bad_value_literal", "literal requires a string value");
  }
  if (source.kind === "read" && !isNonEmptyString(source.fact)) {
    push(line, "bad_value_read", "read requires fact");
  }
  if (source.kind === "expr" && !isNonEmptyString(source.code)) {
    push(line, "bad_value_expr", "expr requires code");
  }
  if (source.kind === "secret" && !isNonEmptyString(source.handle)) {
    push(line, "bad_value_secret", "secret requires handle");
  }
  if (source.kind === "template") {
    if (!Array.isArray(source.parts) || source.parts.length === 0) {
      push(line, "bad_value_template", "template requires non-empty parts");
    } else {
      source.parts.forEach((part) => validateValueSource(part, line, push));
    }
  }
}

function validateEffectSpec(effect, line, push) {
  if (!isObject(effect) || !EFFECT_KINDS.has(effect.kind)) {
    push(line, "bad_effect_spec", "effect.kind is missing or unknown");
    return;
  }
  if (effect.kind === "count" && (!isInt(effect.count) || effect.count < 0)) {
    push(line, "bad_effect_count", "count effect requires count >= 0");
  }
  if (effect.kind === "url_matches" && typeof effect.url !== "string") {
    push(line, "bad_effect_url", "url_matches requires url");
  }
  if (
    (effect.kind === "text_present" || effect.kind === "text_absent") &&
    typeof effect.text !== "string"
  ) {
    push(line, "bad_effect_text", `${effect.kind} requires text`);
  }
}

function scanSecrets(value, line, path, push) {
  if (Array.isArray(value)) {
    value.forEach((entry, index) => scanSecrets(entry, line, `${path}[${index}]`, push));
    return;
  }
  if (!isObject(value)) {
    return;
  }
  for (const [key, entry] of Object.entries(value)) {
    const normalized = key.toLowerCase();
    if (FORBIDDEN_KEYS.has(normalized) && !isRedacted(entry)) {
      push(line, "secret_key", `${path}.${key} is not redacted`);
    }
    scanSecrets(entry, line, `${path}.${key}`, push);
  }
}

function main() {
  const file = process.argv[2];
  const asJson = process.argv.includes("--json");
  if (!file) {
    console.error("usage: check-state-trace.mjs <trace.jsonl> [--json]");
    process.exit(2);
  }
  let text;
  try {
    text = readFileSync(file, "utf8");
  } catch (error) {
    console.error(`${file}: cannot read: ${error.message}`);
    process.exit(2);
  }
  const result = validateTrace(text);
  if (asJson) {
    console.log(JSON.stringify(result, null, 2));
  } else if (result.ok) {
    console.log(`ok: ${result.events} events, ${result.steps} steps`);
  } else {
    for (const error of result.errors) {
      console.error(`${file}:${error.line}: [${error.code}] ${error.message}`);
    }
  }
  process.exit(result.ok ? 0 : 1);
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  main();
}
