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

function historyDigest(key, session, body) {
  const history = body.expectation?.history;
  if (history === undefined) return undefined;
  return createHmac("sha256", key)
    .update(JSON.stringify(["dependencies", session, history])).digest("hex");
}

function inventory(key, session, meta, prior) {
  if (!meta || meta.blocked) return null;
  if (meta.reuse) {
    return prior && prior.state === meta.state && prior.observation === meta.observation &&
      prior.tab === meta.tab ? prior : null;
  }
  const hash = (value) => createHmac("sha256", key)
    .update(JSON.stringify(["material", session, value])).digest("hex");
  return {
    url: hash(meta.url), title: hash(meta.title), state: meta.state, observation: meta.observation, epoch: meta.epoch,
    domOnly: meta.dom_only, tab: meta.tab,
    actions: meta.actions.map(({ id, entity, name, label, region, heading, dom_fill, ...rest }) => ({
      id, entity, domFill: dom_fill, link: rest.tag === "A" && rest.role === "link" && !!rest.href,
      identity: normalize(name) && hash([normalize(name), normalize(label), rest]),
      context: hash([region, heading]),
      // Private inventory only. Reuse the joint digest for a missing heading.
      regionKey: hash([region, null]),
      redundantHeading: Array.isArray(region) && typeof heading === "string" &&
        !!heading.trim() && heading === region[1],
    })),
  };
}

// Freeze the admissible contexts at recording. Only omit a repeated heading
// if the region alone distinguished this action in the complete inventory.
function witness(view, action) {
  const { identity, context, regionKey, redundantHeading } = action;
  const target = { identity, context };
  if (redundantHeading && !view.actions.some(other => other !== action &&
    other.identity === identity && other.regionKey === regionKey)) {
    target.withoutHeading = regionKey;
  }
  return target;
}

function unique(view, target, tool) {
  requireMatch(view && target?.identity && target.context, "incomplete_material");
  const candidates = view.actions.filter(a => a.identity === target.identity);
  requireMatch(candidates.length, "target_not_found");
  const matches = candidates.filter(a => a.context === target.context ||
    a.context === target.withoutHeading);
  requireMatch(matches.length, "target_context_changed");
  requireMatch(matches.length === 1, "target_ambiguous");
  requireMatch(!view.domOnly || (tool === "state_interact" ? matches[0].link : matches[0].domFill),
    "requires_full_inventory");
  return matches[0];
}

// These calls consult the ledger only. They are never a source of implicit
// value provenance. An explicit predicate always remains executable.
const exploration = new Set(["state_read", "state_find", "state_entities", "state_expand"]);
export function exploratory(tool, args) {
  return exploration.has(tool) && !("expect" in args) &&
    !("base_observation_id" in args) && !("applied_observation_id" in args);
}

function checkScope(view, tool, args) {
  if (!view?.domOnly) return;
  requireMatch(tool === "state_screenshot" || tool === "state_observe" ||
    tool === "state_snapshot" || tool === "state_plan" || exploratory(tool, args) ||
    (tool === "state_interact" && args.operation === "hover") ||
    (tool === "state_act" && (!("expect" in args) ||
      (args.expect?.op === "equals" && args.expect.field === "value")) && !("value_from" in args) &&
      (args.operation ?? "fill") === "fill"), "requires_full_inventory");
}

function references(args, bind) {
  for (const field of ["action_id", "value_from", "destination_id", "controlled_by", "document_of"]) {
    if (field in args) args[field] = bind("id", args[field]);
  }
  if ("entity_id" in args) args.entity_id = bind("entity", args.entity_id);
  if (args.entity_ids) args.entity_ids = args.entity_ids.map(id => bind("entity", id));
  function predicate(expr) {
    if ("entity" in expr) expr.entity = bind("entity", expr.entity);
    if (expr.op === "same_value") expr.other = bind("entity", expr.other);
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

function batchEvidence(body, args) {
  requireMatch(body.items?.length && body.items.length === args.items?.length &&
    !body.capture_error, "batch_incomplete");
  return body.items.map((item, index) => {
    requireMatch(item.action_id === args.items[index].action_id && item.attempted &&
      item.dispatch === "acknowledged" && !item.error, "batch_incomplete");
    if (item.verified && item.effect === "satisfied") return null;
    const pair = item.evidence?.checked_transition;
    requireMatch(item.effect === "inconclusive" && item.evidence?.gap === "no_postcondition" &&
      pair?.length === 2 && typeof pair[0] === "boolean" && pair[1] === !pair[0],
      "batch_incomplete");
    return pair;
  });
}

function check(body, tool, args) {
  if (tool === "state_read" && "result" in body) requireMatch(body.result === "True", "expectation_failed");
  if (tool === "state_wait") requireMatch(["satisfied", "scope_stable", "already_settled", "settled"].includes(body.status), "wait_failed");
  if (tool === "state_act_batch") return batchEvidence(body, args);
  if (tool === "state_act" && args?.expect) requireMatch(body.expectation, "expectation_missing");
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
    const meta = response.result?._meta;
    if (!exploratory(tool, args) || response.result?.isError === false) {
      previous = inventory(key, session, meta, before);
    }
    try {
      requireMatch(supported.has(tool), "unsupported_tool");
      requireMatch(!("child_label" in args), "unbound_child");
      requireMatch(response.result?.isError === false, "tool_error");
      requireMatch(previous, meta?.blocked ?? "incomplete_observation");
      const body = payload(response);
      const batch = check(body, tool, args);
      requireMatch(!("region" in args || "cursor" in args), "unbound_scope");
      const targets = {};
      if (tool !== "state_navigate") {
        requireMatch(before && (args.state_id === undefined || before.state === args.state_id), "stale_pin");
        checkScope(before, tool, args);
        references(structuredClone(args), (field, id) => {
          const actions = before.actions.filter(a => a[field] === id);
          requireMatch(actions.length === 1, "non_unique_reference");
          const target = witness(before, actions[0]);
          requireMatch(unique(before, target, tool).id === actions[0].id, "wrong_target");
          targets[`${field}:${id}`] = target;
          return id;
        });
      }
      return {
        targets, batch, url: previous.url, epoch: previous.epoch, observation: previous.observation,
        history: historyDigest(key, session, body),
        transferred: transferredValue(key, session, args, body),
        effect: body.effect, status: body.status,
        title: body.evidence?.title_changed ? previous.title : undefined,
        title_changed: body.evidence?.title_changed, url_changed: body.evidence?.url_changed,
      };
    } catch (error) {
      return { blocked: /^[a-z_]+$/.test(error.message) ? error.message : "invalid_material" };
    }
  };
}

export function semanticPlayer(key, calls) {
  for (const { intent, args, tool, blocked } of calls) {
    requireMatch(!blocked, blocked);
    requireMatch(!("child_label" in args), "unbound_child");
    requireMatch(intent && supported.has(tool) && !("base_observation_id" in args) &&
      !("applied_observation_id" in args), "unsupported semantic recording");
  }
  let current;
  let rebound = 0;
  const valueDrift = [];
  const regionDrift = [];
  const unverified = [];
  let bound;
  return {
    args(call) {
      const args = structuredClone(call.args);
      if (call.tool !== "state_navigate") checkScope(current, call.tool, args);
      if ("state_id" in args) args.state_id = current.state;
      references(args, (field, id) => {
        const target = call.intent.targets[`${field}:${id}`];
        const action = unique(current, target, call.tool);
        if (action.context !== target.context && !regionDrift.includes(call.seq)) regionDrift.push(call.seq);
        if (action[field] !== id) rebound++;
        return action[field];
      });
      bound = args;
      return args;
    },
    accept(call, response) {
      requireMatch(response.result?.isError === false, "tool_error");
      const body = payload(response);
      const batch = check(body, call.tool, bound);
      requireMatch(historyDigest(key, call.session, body) === call.intent.history,
        "dependency_history_mismatch");
      if (batch) {
        requireMatch(JSON.stringify(batch) === JSON.stringify(call.intent.batch), "batch_transition_mismatch");
        if (batch.some(Boolean)) unverified.push(call.seq);
      }
      if (body.effect === "inconclusive" && !body.expectation) unverified.push(call.seq);
      if (call.intent.transferred !== transferredValue(key, call.session, call.args, body)) {
        valueDrift.push(call.seq);
      }
      current = inventory(key, call.session, response.result._meta, current);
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
