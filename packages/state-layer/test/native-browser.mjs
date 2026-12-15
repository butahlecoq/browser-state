// Requires a built state-harness and Chromium. Run from the repository root.
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { randomBytes } from "node:crypto";
import { once } from "node:events";
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { createServer } from "node:http";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { createInterface } from "node:readline";
import test from "node:test";

function launch(t, env, trace, mode) {
  const child = spawn(process.execPath, ["packages/state-layer/native.mjs", mode, trace],
    { env, stdio: ["pipe", "pipe", "inherit"] });
  t.after(() => child.stdin.end());
  const lines = createInterface({ input: child.stdout })[Symbol.asyncIterator]();
  async function call(name, args, rejected = false) {
    child.stdin.write(JSON.stringify({
      jsonrpc: "2.0", id: 1, method: "tools/call", params: { name, arguments: args },
    }) + "\n");
    const { result } = JSON.parse((await lines.next()).value);
    assert.ok(!("_meta" in result));
    assert.equal(result.isError, rejected, result.content[0].text);
    if (rejected) return;
    return result.content[0].type === "image" ? result.content[0] : JSON.parse(result.content[0].text);
  }
  return { child, lines, call, exit: once(child, "close") };
}

test("viewport, hover, two-point drag and digest-bound upload through native replay", async (t) => {
  const dir = mkdtempSync(join(tmpdir(), "native-interact-"));
  t.after(() => rmSync(dir, { recursive: true }));
  const file = "sample.txt";
  writeFileSync(join(dir, file), "first");
  const trace = join(dir, "calls.jsonl");
  const url = "data:text/html," + encodeURIComponent(`<title>start</title>
    <button onmouseenter="document.title='hover'" onmousedown="window.dragging=true">From</button>
    <button style="margin-left:120px" onmouseup="if(window.dragging)document.title='drag'">To</button>
    <input type=file aria-label="File" onchange="document.title=this.files[0].name">
    <select aria-label="Mode"><option value="A">A</option><option value="B">B</option></select>
    <input type=checkbox aria-label="Enabled">`);
  const env = {
    ...process.env, STATE_TRACE_KEY: randomBytes(32).toString("hex"),
    BROWSER_STATE_UPLOAD_DIR: dir,
    STATE_TRACE_VAULT: join(dir, "inputs.bin"),
  };
  const run = mode => launch(t, env, trace, mode);
  const { child, lines, call, exit } = run("record-workflow");
  child.stdin.write(JSON.stringify({ jsonrpc: "2.0", id: 2, method: "tools/list" }) + "\n");
  const names = JSON.parse((await lines.next()).value).result.tools.map(t => t.name);
  assert.ok(names.includes("state_interact") && !names.includes("state_eval") && !names.includes("state_tabs"));
  const page = await call("state_navigate", { url });
  await call("state_entities", { region: 1, query: "bad selector" }, true);
  await call("state_expand", { query: "From" });
  const fresh = await call("state_observe", { applied_observation_id: page.observation_id });
  const image = await call("state_screenshot", { state_id: fresh.state_id });
  assert.equal(image.mimeType, "image/png");
  const png = Buffer.from(image.data, "base64");
  assert.deepEqual([png.readUInt32BE(16), png.readUInt32BE(20)], [1440, 900]);
  const hover = await call("state_interact", { state_id: fresh.state_id, operation: "hover", action_id: 0 });
  assert.equal(hover.next.title, "hover");
  const drag = await call("state_interact", {
    state_id: hover.next.state_id, operation: "drag", action_id: 0, destination_id: 1,
  });
  assert.equal(drag.next.title, "drag");
  const upload = await call("state_interact", {
    state_id: drag.next.state_id, operation: "upload", action_id: 2, file,
  });
  assert.equal(upload.next.title, file);
  const batch = await call("state_act_batch", {
    state_id: upload.next.state_id, items: [{ action_id: 3, value: "B" }, { action_id: 4 }],
  });
  assert.equal(batch.items[0].verified, true);
  assert.equal(batch.items[1].effect, "inconclusive");
  assert.deepEqual(batch.items[1].evidence.checked_transition, [false, true]);
  child.stdin.end();
  assert.equal((await exit)[0], 0);
  assert.doesNotMatch(readFileSync(trace, "utf8"), /iVBOR|sample\.txt/);
  assert.ok(!readFileSync(env.STATE_TRACE_VAULT).includes(file));
  for (const changed of [false, true]) {
    if (changed) writeFileSync(join(dir, file), "changed");
    const replay = run("workflow");
    const output = await replay.lines.next();
    if (changed) assert.equal(output.done, true);
    else {
      const report = JSON.parse(output.value);
      assert.equal(report.status, "intents_matched");
      assert.equal(report.matched, 7);
      assert.deepEqual(report.unverified, [7, 8, 9, 10]);
      assert.deepEqual(report.omitted.map(o => o.rejected), [true, false]);
    }
    assert.equal((await replay.exit)[0], changed ? 1 : 0);
  }
  writeFileSync(join(dir, file), "first");
  const bytes = readFileSync(env.STATE_TRACE_VAULT);
  bytes[12] ^= 1;
  writeFileSync(env.STATE_TRACE_VAULT, bytes);
  const tampered = run("workflow");
  assert.equal((await tampered.lines.next()).done, true);
  assert.equal((await tampered.exit)[0], 1);
});

test("workflow never clicks the surviving competitor when a named region disappears", async t => {
  const dir = mkdtempSync(join(tmpdir(), "native-witness-"));
  t.after(() => rmSync(dir, { recursive: true }));
  const trace = join(dir, "calls.jsonl");
  const clicks = [];
  let regions = ["North", "South"];
  const server = createServer((req, res) => {
    if (req.url.startsWith("/event/")) {
      clicks.push(req.url.slice(7));
      return res.end();
    }
    res.setHeader("Content-Type", "text/html");
    res.end(`<title>Start</title><script>
      function log(region) {
        const x = new XMLHttpRequest();
        x.open("GET", "/event/" + region, false);
        x.send();
      }
    </script>` + regions.map(r => `<section aria-label="${r}"><h2>${r}</h2>
      <button onclick="log('${r}')">Apply</button></section>`).join(""));
  });
  server.listen(0, "127.0.0.1");
  await once(server, "listening");
  t.after(() => server.close());
  const url = `http://127.0.0.1:${server.address().port}/`;
  const env = { ...process.env, STATE_TRACE_KEY: randomBytes(32).toString("hex"),
    STATE_TRACE_INPUTS: JSON.stringify([url]) };
  const run = mode => launch(t, env, trace, mode);
  const { child, call, exit } = run("record-workflow");
  const page = await call("state_navigate", { url });
  await call("state_act", { state_id: page.state_id, action_id: page.actions[0].id });
  child.stdin.end();
  assert.equal((await exit)[0], 0);
  assert.deepEqual(clicks, ["North"]);
  for (const remaining of ["South", "North"]) {
    regions = [remaining];
    const replay = run("workflow");
    const report = JSON.parse((await replay.lines.next()).value);
    const correct = remaining === "North";
    assert.equal(report.status, correct ? "intents_matched" : "target_context_changed");
    assert.equal((await replay.exit)[0], correct ? 0 : 1);
    assert.deepEqual(clicks, correct ? ["North", "North"] : ["North"]);
  }
});

for (const semantic of [false, true]) {
test(semantic ? "semantic replay rebinds both controls, copies fresh data and rejects duplicates"
  : "native replay matches a fresh session and stops before a changed button", async (t) => {
  const dir = mkdtempSync(join(tmpdir(), "native-record-"));
  t.after(() => rmSync(dir, { recursive: true }));
  let name = "Go";
  let reordered = false;
  const clicks = [];
  const server = createServer((req, res) => {
    if (req.url.startsWith("/click?")) clicks.push(req.url.split("?")[1]);
    res.setHeader("Content-Type", "text/html");
    const source = `<input aria-label="Source" value="${reordered ? "today" : "yesterday"}">`;
    const button = `<button onclick="document.title=123;fetch('/click?'+dest.value)">${semantic ? "Go" : name}</button>`;
    res.end(`<title>Start</title>${reordered ? button + source : ""}
      <input id="dest" aria-label="Name">${reordered ? "" : source + button}
      ${semantic && name !== "Go" ? button : ""}`);
  });
  server.listen(0, "127.0.0.1");
  await once(server, "listening");
  t.after(() => server.close());
  const url = `http://127.0.0.1:${server.address().port}/`;
  const env = {
    ...process.env, STATE_TRACE_KEY: randomBytes(32).toString("hex"),
    STATE_TRACE_INPUTS: JSON.stringify([url, "Example"]),
  };
  const run = mode => launch(t, env, join(dir, "calls.jsonl"), mode);
  const { child, call, exit } = run("record");
  const page = await call("state_navigate", { url });
  const fill = await call("state_act", {
    state_id: page.state_id, action_id: page.actions.find(a => a.kind === "fill").id,
    ...(semantic ? { value_from: page.actions.find(a => a.name === "Source").id } : { value: "Example" }),
  });
  const click = await call("state_act", {
    state_id: fill.next.state_id, action_id: fill.next.actions.find(a => a.kind === "click").id,
  });
  assert.equal(click.next.title, "123");
  await call("state_observe", { refresh: false });
  await call("state_snapshot", {});
  child.stdin.end();
  assert.equal((await exit)[0], 0);
  assert.deepEqual(clicks, [semantic ? "yesterday" : "Example"]);
  reordered = semantic;
  for (const changed of [false, true]) {
    if (changed) name = "Different";
    const replay = run(semantic ? "semantic" : "replay");
    const report = JSON.parse((await replay.lines.next()).value);
    if (semantic) {
      assert.equal(report.status, changed ? "target_ambiguous" : "intents_matched", JSON.stringify(report));
      assert.ok(report.rebound > 0);
      assert.deepEqual(report.value_drift, [3]);
      if (!changed) assert.deepEqual(report.unverified, [4]);
      assert.equal(report.llm_calls, 0);
    } else assert.deepEqual(report, {
      status: changed ? "replay_mismatch" : "calls_matched",
      total: 5, matched: changed ? 0 : 5, llm_calls: 0,
    });
    assert.equal((await replay.exit)[0], changed ? 1 : 0);
    assert.deepEqual(clicks, semantic ? ["yesterday", "today"] : ["Example", "Example"]);
  }
});
}
