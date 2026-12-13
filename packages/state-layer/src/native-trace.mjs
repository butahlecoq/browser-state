// Strict native call trace. Never persist free text from tools or pages.
import { createHash, createHmac, randomUUID } from "node:crypto";
import { readFileSync } from "node:fs";
import { validateTrace } from "../../../benchmarks/readiness/check-state-trace.mjs";
import { exploratory, semanticRecorder } from "./native-semantic.mjs";

const tools = new Set([
  "state_navigate", "state_observe", "state_snapshot", "state_expand",
  "state_read", "state_find", "state_entities", "state_plan", "state_scroll",
  "state_wait", "state_act", "state_act_batch", "state_tabs",
  "state_interact", "state_screenshot",
]);

function digest(key, value) {
  return createHmac("sha256", key).update(JSON.stringify(value)).digest("hex");
}

export function binaryId(binary) {
  return createHash("sha256").update(readFileSync(binary)).digest("hex");
}

function mapStrings(value, convert) {
  if (typeof value === "string") return convert(value);
  if (Array.isArray(value)) return value.map((v) => mapStrings(v, convert));
  if (value && typeof value === "object") {
    return Object.fromEntries(Object.entries(value).map(([k, v]) =>
      [k, mapStrings(v, convert)]));
  }
  if (typeof value === "number" && (!Number.isFinite(value) ||
      (Number.isInteger(value) && !Number.isSafeInteger(value)))) {
    throw new Error("unsupported numeric argument");
  }
  return value;
}

export function fingerprint(key, session, response) {
  const result = response.result;
  if (result?.isError !== false) return digest(key, ["error", session, result]);
  if (result.content[0].type === "image") return digest(key, ["png", session, result.content[0]]);
  const body = JSON.parse(result.content[0].text, (name, value) => {
    // Monotonic time is relative to each fresh process. Keep the variant.
    if (name === "freshness" && Number.isFinite(value?.Observed?.checked_at)) {
      value.Observed.checked_at = null;
    }
    return value;
  });
  return digest(key, ["response", session, body]);
}

function admissible(tool, response) {
  if (!tools.has(tool) || response.error || response.result?.isError !== false) return false;
  if (tool === "state_screenshot") return response.result.content[0].mimeType === "image/png";
  const body = JSON.parse(response.result.content[0].text);
  if (body.capture_error || body.dispatch === "unknown") return false;
  if (tool === "state_act" || tool === "state_interact") return body.dispatch === "acknowledged";
  if (tool === "state_act_batch") {
    return body.items?.length > 0 && body.items.every((item) =>
      item.dispatch === "acknowledged" && !item.error);
  }
  return true;
}

export function recorder(key, binary, write, bindings) {
  const session = randomUUID();
  const intent = semanticRecorder(key, session);
  const start = performance.now();
  const mac = createHmac("sha256", key);
  let seq = 0;
  let safe = true;
  let count = 0;
  function append(type, fields) {
    const event = { v: 1, session, seq: ++seq, ts: new Date().toISOString(), type, ...fields };
    mac.update(JSON.stringify(event) + "\n");
    if (type === "end") event.signature = mac.digest("hex");
    write(JSON.stringify(event) + "\n");
  }
  append("session", {
    server: "state-harness", browse_version: "not-applicable", harness: "native-exact-1",
    model: "none", limits: {}, binary,
  });
  return {
    call(params, response, duration_ms) {
      count++;
      const tool = params.name;
      const ok = admissible(tool, response);
      safe &&= ok;
      const args = ok ? mapStrings(params.arguments ?? {}, (s) => {
        bindings?.add(s);
        return `«secret:${digest(key, ["input", session, s])}»`;
      }) : { redacted: true };
      if (ok && tool === "state_interact" && params.arguments.operation === "upload") {
        args.sha256 = JSON.parse(response.result.content[0].text).sha256;
      }
      const binding = intent(tool, params.arguments ?? {}, response);
      append("call", {
        exploratory: exploratory(tool, params.arguments ?? {}) &&
          !response.error && (ok || response.result?.isError === true),
        intent: binding.blocked ? null : binding, blocked: binding.blocked,
        tool: tools.has(tool) || tool === "state_eval" ? tool : "unsupported",
        args, duration_ms, result: { fingerprint: fingerprint(key, session, response) },
        error: ok ? null : "not_replayable",
      });
    },
    end(clean) {
      append("end", {
        status: !clean ? "recorder_failed" : safe && count ? "complete" : "unknown",
        steps: count, completed: 0, llm_calls: 0, wall_ms: performance.now() - start,
      });
    },
  };
}

// Verify the entire recording, including the end marker and every binding,
// before starting the browser. Never run a valid prefix of an invalid trace.
export function prepare(text, key, binary, inputs, omitted = null) {
  if (!validateTrace(text).ok) throw new Error("invalid or incomplete trace");
  const events = text.trim().split("\n").map((line) => JSON.parse(line));
  const [header, ...calls] = events;
  const end = calls.pop();
  const signature = end.signature;
  delete end.signature;
  const mac = createHmac("sha256", key);
  for (const event of events) mac.update(JSON.stringify(event) + "\n");
  if (signature !== mac.digest("hex") || header.binary !== binary ||
      header.harness !== "native-exact-1" ||
      !(end.status === "complete" || (omitted && end.status === "unknown" &&
        calls.some(c => c.error && c.exploratory))) ||
      !calls.length || calls.length !== end.steps || calls[0].tool !== "state_navigate") {
    throw new Error("untrusted, incompatible or non-replayable recording");
  }
  const values = new Map(inputs.map((s) => {
    if (typeof s !== "string") throw new Error("expected string inputs");
    return [`«secret:${digest(key, ["input", header.session, s])}»`, s];
  }));
  return calls.filter(event => {
    if (!omitted || event.type !== "call" || !event.exploratory ||
        !exploratory(event.tool, event.args)) return true;
    omitted.push({ seq: event.seq, tool: event.tool, rejected: !!event.error });
    return false;
  }).map((event) => {
    if (event.type !== "call" || event.error || !tools.has(event.tool)) {
      throw new Error(`unsupported event at seq ${event.seq}: ${event.blocked ?? "not_replayable"}`);
    }
    const raw = { ...event.args };
    const digest = event.tool === "state_interact" ? raw.sha256 : undefined;
    if (digest !== undefined) delete raw.sha256;
    const args = mapStrings(raw, (ref) => {
      if (!values.has(ref)) throw new Error(`missing input at seq ${event.seq}`);
      return values.get(ref);
    });
    if (digest !== undefined) args.sha256 = digest;
    // Delivery acknowledgments belong to the recording client. A workflow
    // consumes a full checkpoint, never an old client's relative patch.
    if (omitted && event.tool === "state_observe") {
      delete args.applied_observation_id;
      delete args.base_observation_id;
    }
    return { ...event, args };
  });
}
