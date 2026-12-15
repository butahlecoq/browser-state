import assert from "node:assert/strict";
import { randomBytes } from "node:crypto";
import test from "node:test";
import { prepare, recorder } from "../src/native-trace.mjs";
import { semanticPlayer } from "../src/native-semantic.mjs";
import { openBindings, sealBindings } from "../src/native-bindings.mjs";

const key = randomBytes(32);
const url = "https://example.test/?token=private";

test("vault fails closed for key, trace or ciphertext mismatch and excludes eval", () => {
  const bindings = new Set();
  let text = "";
  const trace = recorder(key, "build", line => { text += line; }, bindings);
  trace.call({ name: "state_navigate", arguments: { url } }, response({}), 1);
  trace.call({ name: "state_eval", arguments: { expression: "document.cookie='private'" } },
    response({ value: "private" }), 1);
  trace.end(true);
  const digest = randomBytes(32);
  const bytes = sealBindings(key, digest, bindings);
  assert.deepEqual(openBindings(key, digest, bytes), [url]);
  assert.ok(!text.includes("private") && !bytes.includes("private"));
  assert.throws(() => openBindings(randomBytes(32), digest, bytes), /invalid input vault/);
  assert.throws(() => openBindings(key, randomBytes(32), bytes), /invalid input vault/);
  assert.throws(() => openBindings(key, digest, bytes.subarray(0, -1)), /invalid input vault/);
});

test("workflow omits only signed ledger exploration, not predicates, errors on writes or gaps", () => {
  function sample(name, args, clean = true) {
    let text = "";
    const trace = recorder(key, "build", line => { text += line; });
    const page = response({});
    page.result._meta = { url, state: 1, actions: [] };
    trace.call({ name: "state_navigate", arguments: { url } }, page, 10);
    trace.call({ name, arguments: args }, { result: { isError: true } }, 1);
    trace.call({ name: "state_snapshot" }, page, 1);
    trace.end(clean);
    return text;
  }
  const text = sample("state_entities", { region: 2, query: "private" });
  assert.throws(() => prepare(text, key, "build", [url]));
  const omitted = [];
  const calls = prepare(text, key, "build", [url], omitted);
  assert.deepEqual(omitted, [{ seq: 3, tool: "state_entities", rejected: true }]);
  assert.deepEqual(calls.map(c => c.seq), [2, 4]);
  semanticPlayer(key, calls);
  for (const bad of [sample("state_read", { expect: {} }), sample("state_act", {}),
    sample("state_eval", {}), sample("state_find", {}, false),
    text.replace("state_entities", "state_find")]) {
    assert.throws(() => prepare(bad, key, "build", [url], []));
  }
});
const response = (body) => ({
  result: { isError: false, content: [{ type: "text", text: JSON.stringify(body) }] },
});

function record(dispatch = "acknowledged", clean = true) {
  let text = "";
  const trace = recorder(key, "build", (line) => { text += line; });
  trace.call({ name: "state_navigate", arguments: { url } },
    response({ title: "private", state_id: 1 }), 10);
  trace.call({ name: "state_act", arguments: { state_id: 1, action_id: 2, value: "private" } },
    response({ dispatch, observed_value: "private" }), 20);
  trace.end(clean);
  return text;
}

test("AX-only gaps allow ordinary fills but not other operations or ambiguous targets", () => {
  const action = { id: 1, name: "Field", entity: 5, dom_fill: true, kind: "fill" };
  function sample(args, actions = [action]) {
    let text = "";
    const trace = recorder(key, "build", line => { text += line; });
    const page = response({});
    page.result._meta = { url, state: 1, actions, dom_only: true };
    trace.call({ name: "state_navigate", arguments: { url } }, page, 10);
    const result = response({ dispatch: "acknowledged", expectation: args.expect ? { result: "True" } : undefined });
    result.result._meta = page.result._meta;
    trace.call({ name: "state_act", arguments: { state_id: 1, action_id: 1, ...args } }, result, 1);
    trace.end(true);
    return prepare(text, key, "build", [url, "literal", "press", "equals", "value"]);
  }
  const args = { value: "literal" };
  semanticPlayer(key, sample(args));
  const predicate = { op: "equals", field: "value", entity: 5, value: "literal" };
  // The recorder must not silently erase the explicit predicate.
  const checked = sample({ ...args, expect: predicate });
  assert.ok(checked[1].intent.targets["entity:5"]);
  for (const invalid of [{ operation: "press" }, { value_from: 1 }, { expect: {} }]) {
    assert.throws(() => semanticPlayer(key, sample(invalid)), /requires_full_inventory/);
  }
  assert.throws(() => semanticPlayer(key, sample(args, [{ ...action, dom_fill: false }])),
    /requires_full_inventory/);
  assert.throws(() => semanticPlayer(key, sample(args, [action, { ...action, id: 2 }])),
    /target_ambiguous/);
});

test("strict trace resolves values only from external inputs", () => {
  const text = record();
  assert.ok(!text.includes("private"));
  const calls = prepare(text, key, "build", ["private", url]);
  assert.deepEqual(calls.map((call) => call.args), [
    { url }, { state_id: 1, action_id: 2, value: "private" },
  ]);
  assert.throws(() => prepare(text, key, "build", [url]), /missing input/);
});

test("reject gaps, unknown sends, changes of target or build before replay", () => {
  const text = record();
  const inputs = [url, "private"];
  for (const damaged of [
    record("unknown"), record("acknowledged", false),
    text.replace('"action_id":2', '"action_id":3'),
    text.split("\n").slice(0, -2).join("\n"),
  ]) assert.throws(() => prepare(damaged, key, "build", inputs));
  assert.throws(() => prepare(text, key, "other", inputs));
});

test("eval and tool errors leave a diagnostic event but block the entire recording", () => {
  let text = "";
  const trace = recorder(key, "build", (line) => { text += line; });
  trace.call({ name: "state_navigate", arguments: { url } }, response({}), 10);
  trace.call({ name: "state_eval", arguments: { expression: "private" } },
    response({ value: "private" }), 1);
  trace.call({ name: "state_act", arguments: { value: "private" } },
    { result: { isError: true, content: [{ text: "private" }] } }, 1);
  trace.end(true);
  assert.ok(!text.includes("private"));
  assert.equal(text.trim().split("\n").length, 5);
  assert.throws(() => prepare(text, key, "build", [url]), /non-replayable/);
});

test("semantic replay requires complete material and known dispatch", () => {
  const call = { tool: "state_navigate", args: {}, intent: {} };
  const player = semanticPlayer(key, [call]);
  assert.throws(() => player.accept(call, response({})), /incomplete_observation/);
  assert.throws(() => player.accept(call, response({ dispatch: "unknown" })), /dispatch_unknown/);
  assert.throws(() => player.accept(call, response({ expectation: { result: "Unknown" } })), /expectation_failed/);
  assert.throws(() => semanticPlayer(key, [call, { ...call, intent: null }]), /unsupported/);
});

test("native replay retains the recorded distinction when either namesake disappears", () => {
  const button = (id, name, heading = name) =>
    ({ id, entity: id, name: "Apply", region: ["landmark", name], heading });
  const north = button(1, "North");
  const south = button(2, "South");
  function page(actions) {
    const result = response({});
    result.result._meta = { url, state: 42, actions };
    return result;
  }
  function record(actions) {
    let text = "";
    const trace = recorder(key, "build", line => { text += line; });
    trace.call({ name: "state_navigate", arguments: { url } }, page(actions), 1);
    const clicked = response({ dispatch: "acknowledged" });
    clicked.result._meta = page(actions).result._meta;
    trace.call({ name: "state_act", arguments: { state_id: 42, action_id: 1 } }, clicked, 1);
    trace.end(true);
    assert.doesNotMatch(text, /North|South|Apply/);
    return prepare(text, key, "build", [url]);
  }
  function bind(calls, actions) {
    const player = semanticPlayer(key, calls);
    player.accept(calls[0], page(actions));
    const args = player.args(calls[1]);
    return [args.action_id, player.report().region_drift];
  }
  const calls = record([north, south]);
  const retained = button(9, "North", null);
  assert.throws(() => bind(calls, [south]), /target_context_changed/);
  assert.throws(() => bind(calls, [button(1, "South", null)]), /target_context_changed/);
  assert.deepEqual(bind(calls, [south, north]), [1, []]);
  assert.deepEqual(bind(calls, [retained]), [9, [3]]);
  assert.throws(() => bind(calls, [north, retained]), /target_ambiguous/);
  assert.throws(() => bind(calls, [button(9, "North", "Changed")]), /target_context_changed/);
  assert.throws(() => bind(record([north]), [south]), /target_context_changed/);
  const sameRegion = record([north, button(2, "North", "Other")]);
  assert.throws(() => bind(sameRegion, [retained]), /target_context_changed/);
  // Old signed intents carry only the joint context digest.
  delete calls[1].intent.targets["id:1"].withoutHeading;
  assert.deepEqual(bind(calls, [north]), [1, []]);
  assert.throws(() => bind(calls, [retained]), /target_context_changed/);
});

test("scoped replay rebinds both actions and stops on ambiguous or missing material", () => {
  const field = { id: 1, name: "Origin", role: "combobox" };
  const option = { id: 2, name: "North", role: "option" };
  function page(state, actions) {
    const result = response({});
    result.result._meta = { url, state, actions };
    return result;
  }
  const original = page(42, [field, option]);
  let text = "";
  const trace = recorder(key, "build", line => { text += line; });
  trace.call({ name: "state_navigate", arguments: { url } }, original, 1);
  const scope = { state_id: 42, controlled_by: 1 };
  trace.call({ name: "state_find", arguments: scope }, original, 1);
  const clicked = response({ dispatch: "acknowledged" });
  clicked.result._meta = original.result._meta;
  trace.call({ name: "state_act", arguments: { ...scope, action_id: 2 } }, clicked, 1);
  const waited = response({ status: "satisfied" });
  waited.result._meta = original.result._meta;
  trace.call({ name: "state_wait", arguments: { state_id: 42, document_of: 1, text: "Ready" } }, waited, 1);
  trace.end(true);
  const calls = prepare(text, key, "build", [url, "Ready"]);
  const [nav, find, act, wait] = calls;
  const player = semanticPlayer(key, calls);
  player.accept(nav, page(73, [{ ...option, id: 1 }, { ...field, id: 2 }]));
  assert.deepEqual(player.args(find), { state_id: 73, controlled_by: 2 });
  assert.deepEqual(player.args(act), { state_id: 73, controlled_by: 2, action_id: 1 });
  assert.deepEqual(player.args(wait), { state_id: 73, document_of: 2, text: "Ready" });
  player.accept(nav, page(74, [option]));
  assert.throws(() => player.args(wait), /target_not_found/);
  assert.throws(() => player.args(act), /target_not_found/);
  player.accept(nav, page(75, [field, option, { ...option, id: 3 }]));
  assert.throws(() => player.args(act), /target_ambiguous/);
});

test("same_value rebinds both entities and rejects changed sampled history", () => {
  function page(state, ids, conflicts = []) {
    const r = response({ status: "satisfied", expectation: {
      result: "True", history: { leaves: [0], conflicts, gaps: [] },
    } });
    r.result._meta = { url, state, actions: ids.map((entity, id) => ({
      id, entity, name: ["Source", "Destination"][id], role: "textbox",
    })) };
    return r;
  }
  let text = "";
  const trace = recorder(key, "build", line => { text += line; });
  trace.call({ name: "state_navigate", arguments: { url } }, page(1, [5, 6]), 1);
  trace.call({ name: "state_wait", arguments: { state_id: 1,
    expect: { op: "same_value", entity: 5, other: 6 } } }, page(2, [5, 6]), 1);
  trace.end(true);
  const calls = prepare(text, key, "build", [url, "same_value"]);
  const [nav, wait] = calls;
  const player = semanticPlayer(key, calls);
  player.accept(nav, page(3, [8, 7]));
  assert.deepEqual(player.args(wait).expect, { op: "same_value", entity: 8, other: 7 });
  assert.throws(() => player.accept(wait, page(4, [8, 7], [0])), /dependency_history_mismatch/);
  player.accept(wait, page(4, [8, 7]));
});

test("private material reuse requires the exact tab, state and observation", () => {
  const nav = { tool: "state_navigate", args: {}, intent: {} };
  const page = response({});
  page.result._meta = { url, state: 3, observation: 7, tab: 1, actions: [] };
  let text = "";
  const trace = recorder(key, "build", line => { text += line; });
  trace.call({ name: nav.tool, arguments: { url } }, page, 1);
  trace.end(true);
  const [call] = prepare(text, key, "build", [url]);
  for (const change of [{ tab: 2 }, { state: 4 }, { observation: 8 }]) {
    const player = semanticPlayer(key, [call]);
    player.accept(call, page);
    const read = { ...call, tool: "state_find" };
    const result = response({});
    result.result._meta = { reuse: true, state: 3, observation: 7, tab: 1 };
    player.accept(read, result);
    Object.assign(result.result._meta, change);
    assert.throws(() => player.accept(read, result), /incomplete_observation/);
  }
});

test("an acknowledged batch click needs the same witnessed transition, never just the same status", () => {
  const args = { items: [{ action_id: 4 }] };
  const item = { action_id: 4, attempted: true, dispatch: "acknowledged", verified: false,
    effect: "inconclusive" };
  const page = response({});
  page.result._meta = { url, state: 1, actions: [{ id: 4, name: "Enabled" }] };
  let text = "";
  const trace = recorder(key, "build", line => { text += line; });
  trace.call({ name: "state_navigate", arguments: { url } }, page, 1);
  const result = pair => response({ items: [{ ...item, evidence: {
    gap: "no_postcondition", checked_transition: pair,
  } }] });
  const original = result([false, true]);
  original.result._meta = page.result._meta;
  trace.call({ name: "state_act_batch", arguments: args }, original, 1);
  trace.end(true);
  const [nav, batch] = prepare(text, key, "build", [url]);
  const player = semanticPlayer(key, [nav, batch]);
  player.accept(nav, page);
  player.args(batch);
  assert.throws(() => player.accept(batch, result(undefined)), /batch_incomplete/);
  assert.throws(() => player.accept(batch, result([true, false])), /batch_transition_mismatch/);
});
