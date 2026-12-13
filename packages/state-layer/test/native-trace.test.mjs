import assert from "node:assert/strict";
import { randomBytes } from "node:crypto";
import test from "node:test";
import { prepare, recorder } from "../src/native-trace.mjs";
import { semanticPlayer } from "../src/native-semantic.mjs";

const key = randomBytes(32);
const url = "https://example.test/?token=private";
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
