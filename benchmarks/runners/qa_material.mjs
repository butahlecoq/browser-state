// Read-only diagnostic. Inspect projected fill identity collisions; do not
// synthesize action responses or treat an unambiguous label as playback.
import { spawn } from "node:child_process";
import { once } from "node:events";
import { readFileSync } from "node:fs";
import { createInterface } from "node:readline";

const [suite, binary = "target/debug/state-harness"] = process.argv.slice(2);
const env = Object.fromEntries(Object.entries(process.env)
  .filter(([name]) => !name.startsWith("BROWSER_STATE_") && !name.startsWith("STATE_TRACE_")));

async function observe(url) {
  const child = spawn(binary, ["--trace-material"], { env, stdio: ["pipe", "pipe", "inherit"] });
  const done = once(child, "close");
  const lines = createInterface({ input: child.stdout })[Symbol.asyncIterator]();
  const timer = setTimeout(() => child.kill(), 60000);
  try {
    child.stdin.write(JSON.stringify({
      jsonrpc: "2.0", id: 1, method: "tools/call",
      params: { name: "state_navigate", arguments: { url, compact: true } },
    }) + "\n");
    const reply = JSON.parse((await lines.next()).value);
    if (reply.result?.isError !== false) return { blocked: "navigation_error" };
    const meta = reply.result._meta;
    if (!meta?.actions) return { blocked: meta?.blocked ?? "no_inventory" };
    if (meta.url !== url) return { blocked: "redirect" };
    return meta;
  } finally {
    child.stdin.end();
    const [exit] = await done;
    clearTimeout(timer);
    if (exit !== 0) throw new Error("browser process failed");
  }
}

function census(actions) {
  // Exact equality of all material including context is a sufficient
  // condition for ambiguity, not a complete implementation of the resolver.
  const keys = actions.filter(a => a.kind === "fill").map(({ id, entity, ...material }) =>
    material.name?.trim() ? JSON.stringify(material) : null);
  return {
    actions: actions.length, fills: keys.length, unnamed: keys.filter(k => !k).length,
    indistinguishable: keys.filter(k => k && keys.indexOf(k) !== keys.lastIndexOf(k)).length,
  };
}

for (const { id, root } of JSON.parse(readFileSync(suite, "utf8")).tasks) {
  try {
    const meta = await observe(root);
    console.log(JSON.stringify({ id, ...(meta.blocked ? meta : census(meta.actions)) }));
  } catch {
    console.log(JSON.stringify({ id, blocked: "observation_failed" }));
    process.exitCode = 1;
  }
}
