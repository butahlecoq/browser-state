import { spawn } from 'node:child_process';
import { mkdtemp, readFile, rm, mkdir, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { performance } from 'node:perf_hooks';
import { LIMITS } from './collector.mjs';

export const now = () => Math.round(performance.now() * 1000);
export const sleep = ms => new Promise(resolve => setTimeout(resolve, ms));

export class CDP {
  constructor(socket, record = () => {}) {
    this.socket = socket;
    this.record = record;
    this.pending = new Map();
    this.listeners = new Set();
    this.sequence = 0;
    this.stats = { commands: 0, sent: 0, received: 0, events: 0 };
    this.eventBytes = 0;
    socket.addEventListener('message', event => {
      if ([...this.pending.values()].some(pending => now() >= pending.deadline)) {
        return this.poison('command-deadline');
      }
      const text = String(event.data), bytes = Buffer.byteLength(text);
      if (bytes > LIMITS.messageBytes) return this.poison('message-budget');
      this.stats.received += bytes;
      if (this.stats.received > 128_000_000) return this.poison('connection-byte-budget');
      let message;
      try { message = JSON.parse(text); } catch { return this.poison('malformed-wire'); }
      this.record({ received: now(), message });
      if (message.id) {
        const pending = this.pending.get(message.id);
        if (!pending) return this.poison('unexpected-response');
        this.pending.delete(message.id);
        clearTimeout(pending.timer);
        if (message.error) pending.reject(new Error(JSON.stringify(message.error)));
        else pending.resolve(message.result);
      } else {
        this.stats.events++;
        this.eventBytes += bytes;
        if (this.stats.events > LIMITS.events || this.eventBytes > LIMITS.eventBytes) {
          return this.poison('event-budget');
        }
        for (const listener of this.listeners) listener(message);
      }
    });
    socket.addEventListener('close', () => this.poison('connection-closed'));
    socket.addEventListener('error', () => this.poison('connection-error'));
  }
  poison(reason) {
    if (this.failure) return;
    this.failure = reason;
    for (const pending of this.pending.values()) {
      clearTimeout(pending.timer);
      pending.reject(new Error(reason));
    }
    this.pending.clear();
    this.socket.close();
  }
  call(method, params = {}, sessionId, deadline = now() + 2_000_000) {
    if (this.failure || now() >= deadline) return Promise.reject(new Error(this.failure || 'command-deadline'));
    const id = ++this.sequence;
    return new Promise((resolve, reject) => {
      const timer = setTimeout(() => this.poison('command-deadline'), Math.max(1, (deadline - now()) / 1000));
      this.pending.set(id, { resolve, reject, timer, deadline });
      const text = JSON.stringify({ id, method, params, ...(sessionId ? { sessionId } : {}) });
      this.stats.commands++;
      this.stats.sent += Buffer.byteLength(text);
      this.record({ sent: now(), command: { id, method, params, sessionId } });
      this.socket.send(text);
    });
  }
}

export async function ownedBrowser(rawDirectory) {
  await mkdir(rawDirectory, { recursive: true });
  const profile = await mkdtemp(join(tmpdir(), 'browser-state-readiness-readiness-'));
  const binary = process.env.CHROMIUM || '/usr/bin/chromium';
  const child = spawn(binary, [
    '--headless=new', '--remote-debugging-port=0', `--user-data-dir=${profile}`,
    '--no-first-run', '--no-default-browser-check', '--disable-background-networking',
    '--disable-dev-shm-usage', '--disable-extensions', '--lang=en-US', 'about:blank',
  ], { stdio: ['ignore', 'ignore', 'pipe'] });
  let stderr = '';
  child.stderr.on('data', data => { if (stderr.length < 1_000_000) stderr += data; });
  let exitError;
  child.on('error', error => { exitError = error; });
  let cleaning;
  const cleanup = () => cleaning ??= (async () => {
    process.off('SIGINT', interrupt);
    process.off('SIGTERM', terminate);
    if (child.exitCode === null) {
      child.kill('SIGTERM');
      await Promise.race([new Promise(resolve => child.once('exit', resolve)), sleep(1500)]);
      if (child.exitCode === null) child.kill('SIGKILL');
      await Promise.race([new Promise(resolve => child.once('exit', resolve)), sleep(1000)]);
    }
    await writeFile(join(rawDirectory, 'chromium-stderr.txt'), stderr);
    await rm(profile, { recursive: true, force: true });
  })();
  const interrupt = () => { cleanup().finally(() => process.exit(130)); };
  const terminate = () => { cleanup().finally(() => process.exit(143)); };
  process.once('SIGINT', interrupt);
  process.once('SIGTERM', terminate);
  try {
    const deadline = now() + 10_000_000;
    let port, path;
    while (now() < deadline) {
      if (exitError) throw exitError;
      if (child.exitCode !== null) throw new Error(`Chromium exited ${child.exitCode}`);
      try {
        [port, path] = (await readFile(join(profile, 'DevToolsActivePort'), 'utf8')).trim().split('\n');
        break;
      } catch { await sleep(20); }
    }
    if (!port) throw new Error('browser-start-deadline');
    const socket = new WebSocket(`ws://127.0.0.1:${port}${path}`);
    await Promise.race([
      new Promise((resolve, reject) => {
        socket.addEventListener('open', resolve, { once: true });
        socket.addEventListener('error', reject, { once: true });
      }),
      sleep(3000).then(() => { throw new Error('websocket-open-deadline'); }),
    ]);
    return { socket, cleanup, binary, pid: child.pid };
  } catch (error) {
    await cleanup();
    throw error;
  }
}
