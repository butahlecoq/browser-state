// Operator-only inspection of the dedicated benchmark browser. Never exposed
// to either agent. No third-party CDP dependency.
import { readFileSync } from "node:fs";

const request = JSON.parse(readFileSync(0, "utf8"));
const info = await (await fetch(`${request.endpoint}/json/version`)).json();
const socket = new WebSocket(info.webSocketDebuggerUrl);
await new Promise((resolve, reject) => {
  socket.addEventListener("open", resolve, { once: true });
  socket.addEventListener("error", reject, { once: true });
});
let next = 0;
const pending = new Map();
socket.addEventListener("message", ({ data }) => {
  const message = JSON.parse(data);
  const waiter = pending.get(message.id);
  if (!waiter) return;
  pending.delete(message.id);
  clearTimeout(waiter.timer);
  if (message.error) waiter.reject(new Error(JSON.stringify(message.error)));
  else waiter.resolve(message.result);
});
function call(method, params = {}, sessionId) {
  return new Promise((resolve, reject) => {
    const id = ++next;
    const timer = setTimeout(() => {
      pending.delete(id);
      reject(new Error(`CDP timeout: ${method}`));
    }, 20000);
    pending.set(id, { resolve, reject, timer });
    socket.send(JSON.stringify({ id, method, params, sessionId }));
  });
}
try {
  let session;
  if (request.target) {
    session = (await call("Target.attachToTarget", {
      targetId: request.target, flatten: true,
    })).sessionId;
  }
  const results = [];
  for (const command of request.commands) {
    results.push(await call(command.method, command.params || {}, session));
  }
  if (session) await call("Target.detachFromTarget", { sessionId: session });
  console.log(JSON.stringify(results));
} finally {
  socket.close();
}
