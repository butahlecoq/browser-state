#!/usr/bin/env node
import { spawn } from "node:child_process";
import { once } from "node:events";
import { closeSync, openSync, readFileSync, writeFileSync } from "node:fs";
import { resolve } from "node:path";
import { createInterface } from "node:readline";
import { binaryId, fingerprint, prepare, recorder } from "./src/native-trace.mjs";

const [mode, file, path = "target/debug/state-harness"] = process.argv.slice(2);
const binary = resolve(path);
const { STATE_TRACE_KEY: hex, STATE_TRACE_INPUTS: inputs = "[]", ...env } = process.env;

function launch() {
  const child = spawn(binary, [], { stdio: ["pipe", "pipe", "inherit"], env });
  const done = once(child, "close").then(([code]) => code === 0, () => false);
  child.stdin.on("error", () => child.kill());
  const lines = createInterface({ input: child.stdout });
  return { child, lines, done };
}

async function record(key, id) {
  const fd = openSync(file, "wx", 0o600);
  const trace = recorder(key, id, (line) => writeFileSync(fd, line));
  const { child, lines, done } = launch();
  const pending = new Map();
  let gap = false;
  let closed = false;
  const input = createInterface({ input: process.stdin });
  input.on("line", (line) => {
    try {
      const request = JSON.parse(line);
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
    try {
      const response = JSON.parse(line);
      const entry = pending.get(response.id);
      if (entry) {
        pending.delete(response.id);
        if (!gap) trace.call(entry.params, response, performance.now() - entry.start);
      }
    } catch { gap = true; }
    if (!process.stdout.write(line + "\n")) await once(process.stdout, "drain");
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
}

async function replay(key, id) {
  const calls = prepare(readFileSync(file, "utf8"), key, id, JSON.parse(inputs));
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
        name: call.tool, arguments: call.args,
      }, call.seq);
      if (fingerprint(key, call.session, response) !== call.result.fingerprint) {
        status = "replay_mismatch";
        break;
      }
      matched++;
    }
    if (matched === calls.length) status = "calls_matched";
  } finally {
    child.stdin.end();
    if (!(await done)) status = "dispatch_unknown";
    console.log(JSON.stringify({ status, matched, total: calls.length, llm_calls: 0 }));
    if (status !== "calls_matched") process.exitCode = 1;
  }
}

try {
  if (!["record", "replay"].includes(mode) || !file) {
    throw new Error("usage: native.mjs record|replay trace.jsonl [state-harness]");
  }
  if (!/^[a-f0-9]{64}$/i.test(hex ?? "")) throw new Error("need 32-byte STATE_TRACE_KEY (hex)");
  if ("BROWSER_STATE_CDP_URL" in env || "BROWSER_STATE_PROFILE" in env) {
    throw new Error("native exact requires a fresh managed browser");
  }
  await (mode === "record" ? record : replay)(Buffer.from(hex, "hex"), binaryId(binary));
} catch (error) {
  console.error(error instanceof SyntaxError ? "invalid trace or input JSON" : error.message);
  process.exitCode = 1;
}
