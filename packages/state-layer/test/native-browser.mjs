// Requires a built state-harness and Chromium. Run from the repository root.
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { randomBytes } from "node:crypto";
import { once } from "node:events";
import { mkdtempSync, rmSync } from "node:fs";
import { createServer } from "node:http";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { createInterface } from "node:readline";
import test from "node:test";

test("native replay matches a fresh session and stops before a changed button", async (t) => {
  const dir = mkdtempSync(join(tmpdir(), "native-record-"));
  t.after(() => rmSync(dir, { recursive: true }));
  let name = "Go";
  let clicks = 0;
  const server = createServer((req, res) => {
    if (req.url === "/click") clicks++;
    res.setHeader("Content-Type", "text/html");
    res.end(`<title>Start</title><input aria-label="Name">
      <button onclick="document.title=123;fetch('/click')">${name}</button>`);
  });
  server.listen(0, "127.0.0.1");
  await once(server, "listening");
  t.after(() => server.close());
  const url = `http://127.0.0.1:${server.address().port}/`;
  const env = {
    ...process.env, STATE_TRACE_KEY: randomBytes(32).toString("hex"),
    STATE_TRACE_INPUTS: JSON.stringify([url, "Example"]),
  };
  function run(mode) {
    const child = spawn(process.execPath, [
      "packages/state-layer/native.mjs", mode, join(dir, "calls.jsonl"),
    ], { env, stdio: ["pipe", "pipe", "inherit"] });
    const lines = createInterface({ input: child.stdout })[Symbol.asyncIterator]();
    return { child, lines, exit: once(child, "close") };
  }
  const { child, lines, exit } = run("record");
  t.after(() => child.stdin.end());
  async function call(name, args) {
    child.stdin.write(JSON.stringify({
      jsonrpc: "2.0", id: 1, method: "tools/call", params: { name, arguments: args },
    }) + "\n");
    const { result } = JSON.parse((await lines.next()).value);
    assert.equal(result.isError, false);
    return JSON.parse(result.content[0].text);
  }
  const page = await call("state_navigate", { url });
  const fill = await call("state_act", {
    state_id: page.state_id, action_id: page.actions.find(a => a.kind === "fill").id,
    value: "Example",
  });
  const click = await call("state_act", {
    state_id: fill.next.state_id, action_id: fill.next.actions.find(a => a.kind === "click").id,
  });
  assert.equal(click.next.title, "123");
  await call("state_observe", { refresh: false });
  await call("state_snapshot", {});
  child.stdin.end();
  assert.equal((await exit)[0], 0);
  assert.equal(clicks, 1);
  for (const changed of [false, true]) {
    if (changed) name = "Different";
    const replay = run("replay");
    const report = JSON.parse((await replay.lines.next()).value);
    assert.deepEqual(report, {
      status: changed ? "replay_mismatch" : "calls_matched",
      total: 5, matched: changed ? 0 : 5, llm_calls: 0,
    });
    assert.equal((await replay.exit)[0], changed ? 1 : 0);
    assert.equal(clicks, 2);
  }
});
