// Trace v1 writer and reader. The writer emits exactly the JSONL shape that
// benchmarks/readiness/check-state-trace.mjs validates: snake_case fields,
// continuous seq, one session line, one end line.

export const TRACE_VERSION = 1;

export function createTraceWriter(options) {
  const {
    server,
    browseVersion,
    harness,
    model,
    limits = {},
    startUrl,
    session = "s1",
    now = () => new Date().toISOString(),
  } = options ?? {};

  let seq = 0;
  let ended = false;
  const lines = [];

  const push = (type, extra) => {
    if (ended) {
      throw new Error("trace is already ended");
    }
    seq += 1;
    const line = { v: TRACE_VERSION, seq, ts: now(), type, session, ...extra };
    lines.push(line);
    return line;
  };

  push("session", {
    server: server ?? "browse",
    browse_version: browseVersion ?? "unknown",
    harness: harness ?? "unknown",
    model: model ?? "unknown",
    limits,
    ...(startUrl ? { start_url: startUrl } : {}),
  });

  return {
    get length() {
      return lines.length;
    },
    call({ tool, args = {}, result = null, error = null, durationMs = 0, tab }) {
      if (typeof tool !== "string" || tool.length === 0) {
        throw new TypeError("call.tool is required");
      }
      return push("call", {
        ...(tab ? { tab } : {}),
        tool,
        args,
        result,
        error,
        duration_ms: durationMs,
      });
    },
    intent({
      step,
      kind,
      tab,
      observationSeq = 0,
      documentEpoch = 0,
      target,
      material,
      valueSource,
      effect,
      url,
      entity,
      fact,
    }) {
      if (!Number.isInteger(step) || step < 1) {
        throw new TypeError("intent.step must be an integer >= 1");
      }
      const extra = {
        step,
        kind,
        tab,
        observation_seq: observationSeq,
        document_epoch: documentEpoch,
      };
      if (target) {
        extra.target = serializeTarget(target);
      }
      if (material) {
        extra.material = serializeMaterial(material);
      }
      if (valueSource) {
        extra.value_source = valueSource;
      }
      if (effect) {
        extra.effect = effect;
      }
      if (url) {
        extra.url = url;
      }
      if (entity) {
        extra.entity = entity;
      }
      if (fact) {
        extra.fact = fact;
      }
      return push("intent", extra);
    },
    effect({ step, status, detail, observed }) {
      return push("effect", {
        step,
        status,
        ...(detail ? { detail } : {}),
        ...(observed ? { observed } : {}),
      });
    },
    annotation(key, value) {
      return push("annotation", { key, value });
    },
    end({ status, steps, completed, llmCalls = 0, wallMs = 0 }) {
      const line = push("end", {
        status,
        steps,
        completed,
        llm_calls: llmCalls,
        wall_ms: wallMs,
      });
      ended = true;
      return line;
    },
    events() {
      return lines.map((line) => structuredClone(line));
    },
    toString() {
      return `${lines.map((line) => JSON.stringify(line)).join("\n")}\n`;
    },
  };
}

export function readTrace(text) {
  if (typeof text !== "string") {
    throw new TypeError("trace must be a string");
  }
  const events = [];
  text.split("\n").forEach((raw, index) => {
    if (raw.trim() === "") {
      return;
    }
    try {
      events.push(JSON.parse(raw));
    } catch (error) {
      throw new Error(`trace line ${index + 1}: ${error.message}`);
    }
  });
  return events;
}

export function intentsOf(events) {
  return events
    .filter((event) => event.type === "intent")
    .sort((left, right) => left.step - right.step);
}

export function effectsOf(events) {
  const map = new Map();
  for (const event of events) {
    if (event.type === "effect") {
      map.set(event.step, event);
    }
  }
  return map;
}

export function sessionOf(events) {
  return events.find((event) => event.type === "session") ?? null;
}

function serializeTarget(target) {
  const out = {
    role: target.role,
    name: target.name,
    kind: target.kind,
    action: target.action,
  };
  if (target.label) {
    out.label = target.label;
  }
  if (target.region?.length) {
    out.region = target.region;
  }
  return out;
}

function serializeMaterial(material) {
  const out = {};
  for (const key of ["role", "name", "kind", "label", "region", "action"]) {
    if (material[key] !== undefined && material[key] !== null) {
      out[key] = material[key];
    }
  }
  const state = material.stateBefore ?? material.state_before;
  if (state) {
    out.state_before = state;
  }
  return out;
}
