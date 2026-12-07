// Dedicated-browser viewport guard. Pause new page targets only long enough to
// apply identical device metrics; resume workers/frames without altering them.
import { readFileSync, writeFileSync } from "node:fs";
const args = JSON.parse(readFileSync(0, "utf8"));
const info = await (await fetch(`${args.endpoint}/json/version`)).json();
const socket = new WebSocket(info.webSocketDebuggerUrl);
await new Promise((resolve, reject) => {
  socket.addEventListener("open", resolve, {once: true});
  socket.addEventListener("error", reject, {once: true});
});
let next = 0;
const pending = new Map();
function call(method, params = {}, sessionId) {
  return new Promise((resolve, reject) => {
    const id = ++next;
    const timer = setTimeout(() => { pending.delete(id); reject(new Error(method)); }, 15000);
    pending.set(id, {resolve, reject, timer});
    socket.send(JSON.stringify({id, method, params, sessionId}));
  });
}
socket.addEventListener("message", async ({data}) => {
  const message = JSON.parse(data);
  const waiter = pending.get(message.id);
  if (waiter) {
    pending.delete(message.id);
    clearTimeout(waiter.timer);
    if (message.error) waiter.reject(new Error(JSON.stringify(message.error)));
    else waiter.resolve(message.result);
    return;
  }
  if (message.method !== "Target.attachedToTarget") return;
  const {sessionId, targetInfo} = message.params;
  try {
    if (targetInfo.type === "page") {
      await call("Emulation.setDeviceMetricsOverride", {
        width: 1440, height: 900, deviceScaleFactor: 1, mobile: false,
      }, sessionId);
    }
  } catch (error) {
    console.error(String(error));
  } finally {
    await call("Runtime.runIfWaitingForDebugger", {}, sessionId).catch(error => console.error(String(error)));
  }
});
await call("Target.setAutoAttach", {autoAttach: true, waitForDebuggerOnStart: true, flatten: true});
writeFileSync(args.ready, "ready\n");
console.log("ready");
process.on("SIGTERM", async () => {
  await call("Target.setAutoAttach", {autoAttach: false, waitForDebuggerOnStart: false, flatten: true}).catch(() => {});
  socket.close();
  process.exit(0);
});
