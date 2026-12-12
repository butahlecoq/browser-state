// Value provenance. A recorded value is a source, not a frozen string; replay
// re-reads `read`/`expr` parts and reports drift instead of hiding it.

const KINDS = new Set(["literal", "read", "expr", "template", "secret"]);

export const literal = (value) => ({ kind: "literal", value: String(value) });

export const read = (fact, options = {}) => ({ kind: "read", fact, ...options });

export const expr = (code) => ({ kind: "expr", code });

export const template = (parts) => {
  if (!Array.isArray(parts) || parts.length === 0) {
    throw new TypeError("template needs at least one part");
  }
  return { kind: "template", parts };
};

export const secret = (handle) => ({ kind: "secret", handle });

/** Attach the value observed at record time, enabling drift detection. */
export const withObserved = (source, observed) => ({
  ...source,
  observed: String(observed),
});

/**
 * @param {object} source
 * @param {{readFact?: Function, evalExpr?: Function, secrets?: Record<string,string>}} [options]
 * @returns {Promise<{ok: true, value: string, kind: string, drift?: {from: string, to: string}} | {ok: false, code: "blocked"|"invalid", kind: string, detail: string}>}
 */
export async function resolveValue(source, options = {}) {
  if (!source || typeof source !== "object" || !KINDS.has(source.kind)) {
    return {
      ok: false,
      code: "invalid",
      kind: source?.kind ?? "unknown",
      detail: "value_source kind is missing or unknown",
    };
  }
  const { readFact, evalExpr, secrets = {} } = options;

  if (source.kind === "literal") {
    return { ok: true, kind: source.kind, value: String(source.value ?? "") };
  }

  if (source.kind === "secret") {
    if (typeof source.handle !== "string" || source.handle.length === 0) {
      return {
        ok: false,
        code: "invalid",
        kind: source.kind,
        detail: "secret handle is missing",
      };
    }
    if (!(source.handle in secrets)) {
      return {
        ok: false,
        code: "blocked",
        kind: source.kind,
        detail: `secret ${source.handle} is not available`,
      };
    }
    return { ok: true, kind: source.kind, value: String(secrets[source.handle]) };
  }

  if (source.kind === "read") {
    if (typeof readFact !== "function") {
      return {
        ok: false,
        code: "blocked",
        kind: source.kind,
        detail: "readFact is not configured for this replay",
      };
    }
    try {
      const value = await readFact(source.fact, { entity: source.entity });
      return done(source, value);
    } catch (error) {
      return {
        ok: false,
        code: "blocked",
        kind: source.kind,
        detail: `read ${source.fact} failed: ${error.message}`,
      };
    }
  }

  if (source.kind === "expr") {
    if (typeof evalExpr !== "function") {
      return {
        ok: false,
        code: "blocked",
        kind: source.kind,
        detail: "evalExpr is not configured for this replay",
      };
    }
    try {
      const value = await evalExpr(source.code);
      return done(source, value);
    } catch (error) {
      return {
        ok: false,
        code: "blocked",
        kind: source.kind,
        detail: `expr failed: ${error.message}`,
      };
    }
  }

  const drifts = [];
  const values = [];
  for (let index = 0; index < source.parts.length; index += 1) {
    const part = await resolveValue(source.parts[index], options);
    if (!part.ok) {
      return {
        ok: false,
        code: part.code,
        kind: source.kind,
        detail: `template part ${index}: ${part.detail}`,
      };
    }
    values.push(part.value);
    if (part.drift) {
      drifts.push(part.drift);
    }
  }
  return {
    ok: true,
    kind: source.kind,
    value: values.join(""),
    ...(drifts.length > 0 ? { drift: drifts[0], drifts } : {}),
  };
}

function done(source, value) {
  const text = value === null || value === undefined ? "" : String(value);
  if (source.observed !== undefined && text !== String(source.observed)) {
    return {
      ok: true,
      kind: source.kind,
      value: text,
      drift: { from: String(source.observed), to: text },
    };
  }
  return { ok: true, kind: source.kind, value: text };
}

/** A report-safe description; never returns a literal secret value. */
export function describeValueSource(source) {
  if (!source || typeof source !== "object") {
    return "unknown";
  }
  switch (source.kind) {
    case "literal":
      return "literal";
    case "read":
      return `read:${source.fact ?? "?"}`;
    case "expr":
      return "expr";
    case "template":
      return `template(${(source.parts ?? []).map(describeValueSource).join("+")})`;
    case "secret":
      return `secret:${source.handle ?? "?"}`;
    default:
      return "unknown";
  }
}
