#!/usr/bin/env node
import { spawn } from "node:child_process";
import { once } from "node:events";
import { closeSync, createReadStream, lstatSync, openSync, readFileSync, writeFileSync } from "node:fs";
import { createHash } from "node:crypto";
import { basename, join, resolve } from "node:path";
import { createInterface } from "node:readline";
import { binaryId, fingerprint, prepare, recorder } from "./src/native-trace.mjs";
import { semanticPlayer } from "./src/native-semantic.mjs";
import { openBindings, sealBindings } from "./src/native-bindings.mjs";

const [mode, file, path = "target/debug/state-harness"] = process.argv.slice(2);
const binary = resolve(path);
const { STATE_TRACE_KEY: hex, STATE_TRACE_INPUTS: inputs, STATE_TRACE_VAULT: vault, ...env } = process.env;

function launch() {
  const child = spawn(binary, ["--trace-material"], { stdio: ["pipe", "pipe", "inherit"], env });
  const done = once(child, "close").then(([code]) => code === 0, () => false);
  child.stdin.on("error", () => child.kill());
  const lines = createInterface({ input: child.stdout });
  return { child, lines, done };
}

async function record(key, id) {
  const fd = openSync(file, "wx", 0o600);
  const vaultFd = vault ? openSync(vault, "wx", 0o600) : undefined;
  const bindings = vault ? new Set() : undefined;
  const digest = vault ? createHash("sha256") : undefined;
  const trace = recorder(key, id, line => {
    writeFileSync(fd, line);
    digest?.update(line);
  }, bindings);
  const { child, lines, done } = launch();
  const pending = new Map();
  const catalogs = new Set();
  let gap = false;
  let closed = false;
  const input = createInterface({ input: process.stdin });
  input.on("line", (line) => {
    try {
      const request = JSON.parse(line);
      if (mode === "record-workflow" && request.method === "tools/list") catalogs.add(request.id);
      if (request.method === "tools/call") {
        if (request.id == null || pending.has(request.id)) gap = true;
        pending.set(request.id, { params: request.params, start: performance.now() });
      }
    } catch { gap = true; }
    if (!child.stdin.write(line + "\n")) input.pause();
  });
  child.stdin.on("drain", () => input.resume());
  input.on("close", () => {
    closed = true;
    child.stdin.end();
  });
  for await (const line of lines) {
    const response = JSON.parse(line);
    if (catalogs.delete(response.id) && response.result?.tools) {
      response.result.tools = response.result.tools.filter(t =>
        !["state_tabs", "state_eval"].includes(t.name));
    }
    try {
      const entry = pending.get(response.id);
      if (entry) {
        pending.delete(response.id);
        if (!gap) trace.call(entry.params, response, performance.now() - entry.start);
      }
    } catch { gap = true; }
    if (response.result) delete response.result._meta;
    if (!process.stdout.write(JSON.stringify(response) + "\n")) await once(process.stdout, "drain");
  }
  if (!closed) {
    gap = true;
    input.close();
    process.stdin.pause();
  }
  const clean = await done;
  trace.end(clean && !gap && !pending.size);
  closeSync(fd);
  if (!clean || gap || pending.size) throw new Error("recording interrupted");
  if (vaultFd !== undefined) {
    try { writeFileSync(vaultFd, sealBindings(key, digest.digest(), bindings)); }
    finally { closeSync(vaultFd); }
  }
}

async function replay(key, id) {
  const omitted = mode === "workflow" ? [] : null;
  const bytes = readFileSync(file);
  const strings = vault
    ? openBindings(key, createHash("sha256").update(bytes).digest(), readFileSync(vault))
    : JSON.parse(inputs ?? "[]");
  const calls = prepare(bytes.toString("utf8"), key, id, strings, omitted);
  const player = mode !== "replay" ? semanticPlayer(key, calls) : null;
  if (!player && calls.some(call => "value_from" in call.args)) {
    throw new Error("dynamic input requires semantic replay");
  }
  // Fail before earlier writes, and check again in Rust immediately before dispatch.
  for (const { tool, args } of calls) {
    if (tool !== "state_interact" || args.operation !== "upload") continue;
    const root = env.BROWSER_STATE_UPLOAD_DIR;
    if (!root || basename(args.file) !== args.file) throw new Error("missing upload binding");
    const file = join(root, args.file);
    if (!lstatSync(file, { throwIfNoEntry: false })?.isFile()) throw new Error("missing upload");
    const hash = createHash("sha256");
    for await (const chunk of createReadStream(file)) hash.update(chunk);
    if (hash.digest("hex") !== args.sha256) throw new Error("upload digest mismatch");
  }
  const { child, lines, done } = launch();
  const output = lines[Symbol.asyncIterator]();
  async function send(method, params, id) {
    child.stdin.write(JSON.stringify({ jsonrpc: "2.0", method, params, id }) + "\n");
    if (id === undefined) return;
    const timer = setTimeout(() => child.kill(), 60000);
    try {
      const line = await output.next();
      if (line.done) throw new Error("response lost");
      const response = JSON.parse(line.value);
      if (response.id !== id || response.error) throw new Error("unexpected response");
      return response;
    } finally { clearTimeout(timer); }
  }
  let matched = 0;
  let status = "dispatch_unknown";
  try {
    await send("initialize", {
      protocolVersion: "2025-03-26", capabilities: {},
      clientInfo: { name: "native-exact", version: "1" },
    }, 1);
    await send("notifications/initialized", {});
    for (const call of calls) {
      const response = await send("tools/call", {
        name: call.tool, arguments: player ? player.args(call) : call.args,
      }, call.seq);
      if (player) player.accept(call, response);
      else if (fingerprint(key, call.session, response) !== call.result.fingerprint) {
        status = "replay_mismatch";
        break;
      }
      matched++;
    }
    if (matched === calls.length) status = player ? "intents_matched" : "calls_matched";
  } catch (error) {
    if (player && /^[a-z_]+$/.test(error.message)) status = error.message;
  } finally {
    child.stdin.end();
    if (!(await done)) status = "dispatch_unknown";
    console.log(JSON.stringify({ status, matched, total: calls.length, omitted: omitted ?? undefined,
      llm_calls: 0, ...player?.report() }));
    if (!["calls_matched", "intents_matched"].includes(status)) process.exitCode = 1;
  }
}

try {
  if (!["record", "record-workflow", "replay", "semantic", "workflow"].includes(mode) || !file) {
    throw new Error("usage: native.mjs record|record-workflow|replay|semantic|workflow trace.jsonl [state-harness]");
  }
  if (!/^[a-f0-9]{64}$/i.test(hex ?? "")) throw new Error("need 32-byte STATE_TRACE_KEY (hex)");
  if (vault !== undefined && (!vault || inputs !== undefined)) {
    throw new Error("choose STATE_TRACE_VAULT or STATE_TRACE_INPUTS");
  }
  if ("BROWSER_STATE_CDP_URL" in env || "BROWSER_STATE_PROFILE" in env) {
    throw new Error("native exact requires a fresh managed browser");
  }
  await (mode.startsWith("record") ? record : replay)(Buffer.from(hex, "hex"), binaryId(binary));
} catch (error) {
  console.error(error instanceof SyntaxError ? "invalid trace or input JSON" : error.message);
  process.exitCode = 1;
}
