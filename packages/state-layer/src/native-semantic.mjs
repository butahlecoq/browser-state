// Material is local to the proxy. The trace carries keyed comparisons, never
// page text, DOM handles, or coordinates. A missing inventory is not empty.
import { createHmac } from "node:crypto";

function normalize(text) {
  return text?.trim().replace(/\s+/gu, " ").replace(/\s*\*$/u, "").toLowerCase();
}

function requireMatch(condition, status) {
  if (!condition) throw new Error(status);
}

function transferredValue(key, session, args, body) {
  if (!("value_from" in args)) return undefined;
  requireMatch(body.effect === "satisfied" && typeof body.observed_value === "string" &&
    !body.evidence?.value_truncated, "incomplete_transfer");
  return createHmac("sha256", key)
    .update(JSON.stringify(["transfer", session, body.observed_value])).digest("hex");
}

function inventory(key, session, meta) {
  if (!meta) return null;
  const hash = (value) => createHmac("sha256", key)
    .update(JSON.stringify(["material", session, value])).digest("hex");
  return {
    url: hash(meta.url), title: hash(meta.title), state: meta.state, observation: meta.observation, epoch: meta.epoch,
    actions: meta.actions.map(({ id, entity, name, label, region, heading, ...rest }) => ({
      id, entity, identity: normalize(name) && hash([normalize(name), normalize(label), rest]),
      context: hash([region, heading]),
    })),
  };
}

function unique(view, target) {
  requireMatch(view && target?.identity, "incomplete_material");
  let matches = view.actions.filter(a => a.identity === target.identity);
  requireMatch(matches.length, "target_not_found");
  if (matches.length > 1) {
    matches = matches.filter(a => a.context === target.context);
    requireMatch(matches.length === 1, "target_ambiguous");
  }
  return matches[0];
}

function references(args, bind) {
  for (const field of ["action_id", "value_from", "destination_id"]) {
    if (field in args) args[field] = bind("id", args[field]);
  }
  if ("entity_id" in args) args.entity_id = bind("entity", args.entity_id);
  if (args.entity_ids) args.entity_ids = args.entity_ids.map(id => bind("entity", id));
  function predicate(expr) {
    if ("entity" in expr) expr.entity = bind("entity", expr.entity);
    for (const child of expr.args ?? []) predicate(child);
    if (expr.arg) predicate(expr.arg);
  }
  if (args.expect) predicate(args.expect);
  if (Array.isArray(args.items)) {
    for (const item of args.items) references(item, bind);
  }
}

const supported = new Set([
  "state_navigate", "state_act", "state_snapshot", "state_observe",
  "state_read", "state_wait", "state_scroll", "state_plan",
  "state_interact", "state_screenshot",
  "state_act_batch", "state_find", "state_entities", "state_expand",
]);

function payload(response) {
  const first = response.result.content[0];
  if (first.type === "image") {
    requireMatch(first.mimeType === "image/png" && first.data.startsWith("iVBOR"), "invalid_image");
    return {};
  }
  return JSON.parse(first.text);
}

function check(body, tool) {
  if (tool === "state_read" && "result" in body) requireMatch(body.result === "True", "expectation_failed");
  if (tool === "state_wait") requireMatch(["satisfied", "scope_stable", "already_settled", "settled"].includes(body.status), "wait_failed");
  if (tool === "state_act_batch") {
    requireMatch(body.items?.length && !body.capture_error, "batch_incomplete");
    for (const item of body.items) {
      requireMatch(item.dispatch === "acknowledged" && item.verified, "batch_incomplete");
    }
  }
  if (body.expectation) {
    requireMatch(body.expectation.result === "True" &&
      (!body.expectation.wait || body.expectation.wait.status === "satisfied"), "expectation_failed");
  }
  if (body.dispatch) {
    requireMatch(body.dispatch === "acknowledged", "dispatch_unknown");
    requireMatch(!body.capture_error && body.effect !== "violated", "effect_failed");
  }
}

export function semanticRecorder(key, session) {
  let previous;
  return (tool, args, response) => {
    const before = previous;
    previous = inventory(key, session, response.result?._meta);
    try {
      if (!supported.has(tool) || !previous || response.result.isError) return null;
      const body = payload(response);
      check(body, tool);
      if ("region" in args || "cursor" in args) return null;
      const targets = {};
      if (tool !== "state_navigate") {
        requireMatch(before && (args.state_id === undefined || before.state === args.state_id));
        references(structuredClone(args), (field, id) => {
          const actions = before.actions.filter(a => a[field] === id);
          requireMatch(actions.length === 1);
          const { identity, context } = actions[0];
          requireMatch(unique(before, actions[0]).id === actions[0].id);
          targets[`${field}:${id}`] = { identity, context };
          return id;
        });
      }
      return {
        targets, url: previous.url, epoch: previous.epoch, observation: previous.observation,
        transferred: transferredValue(key, session, args, body),
        effect: body.effect, status: body.status,
        title: body.evidence?.title_changed ? previous.title : undefined,
        title_changed: body.evidence?.title_changed, url_changed: body.evidence?.url_changed,
      };
    } catch { return null; }
  };
}

export function semanticPlayer(key, calls) {
  for (const { intent, args, tool } of calls) {
    requireMatch(intent && supported.has(tool) && !("base_observation_id" in args) &&
      !("applied_observation_id" in args), "unsupported semantic recording");
  }
  let current;
  let rebound = 0;
  const valueDrift = [];
  const regionDrift = [];
  const unverified = [];
  return {
    args(call) {
      const args = structuredClone(call.args);
      if ("state_id" in args) args.state_id = current.state;
      references(args, (field, id) => {
        const target = call.intent.targets[`${field}:${id}`];
        const action = unique(current, target);
        if (action.context !== target.context && !regionDrift.includes(call.seq)) regionDrift.push(call.seq);
        if (action[field] !== id) rebound++;
        return action[field];
      });
      return args;
    },
    accept(call, response) {
      requireMatch(response.result?.isError === false, "tool_error");
      const body = payload(response);
      check(body, call.tool);
      if (body.effect === "inconclusive" && !body.expectation) unverified.push(call.seq);
      if (call.intent.transferred !== transferredValue(key, call.session, call.args, body)) {
        valueDrift.push(call.seq);
      }
      current = inventory(key, call.session, response.result._meta);
      requireMatch(current, "incomplete_observation");
      requireMatch(current.url === call.intent.url, "url_changed");
      if (call.intent.title) requireMatch(current.title === call.intent.title, "title_changed");
      requireMatch(body.status === call.intent.status && body.effect === call.intent.effect &&
        body.evidence?.title_changed === call.intent.title_changed &&
        body.evidence?.url_changed === call.intent.url_changed, "effect_mismatch");
    },
    report() { return { rebound, value_drift: valueDrift, region_drift: regionDrift, unverified }; },
  };
}
