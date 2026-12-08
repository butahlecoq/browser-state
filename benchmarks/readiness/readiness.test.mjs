import test from 'node:test';
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { initial, step } from './reducer.mjs';
import { judge } from './oracle.mjs';
import { NavigationEvents } from './runner.mjs';
import { CDP, now } from './cdp.mjs';
import { checkTrace } from './check-trace.mjs';
import { snapshotCommon } from './collector.mjs';

const sample = (seq, start, changes = {}) => ({
  kind: 'sample', seq, start, end: start + 10, now: start + 10,
  key: 'connection-1/frame/epoch-1/route-0', generation: 'install-1',
  material: 1, activity: 0, coverage: 'complete', busy: false, ...changes,
});
const first = () => step(initial(1_000_000), sample(1, 0)).state;
const candidate = () => step(first(), sample(2, 200_010)).state;
const fence = changes => ({
  kind: 'fence', now: 210_100, start: 210_090, end: 210_100,
  captureStart: 200_021, captureEnd: 210_080,
  key: 'connection-1/frame/epoch-1/route-0', generation: 'install-1',
  material: 1, activity: 0, busy: false, coverage: 'complete',
  matchesCapture: true, ...changes,
});

test('positive conservative interval and fresh terminal sample are required', () => {
  assert.equal(step(first(), sample(2, 200_000)).decision.outcome, 'pending');
  assert.equal(step(first(), sample(2, 200_010)).decision.outcome, 'candidate');
  assert.equal(step(first(), { kind: 'tick', now: 500_000 }).decision.outcome, 'pending');
  assert.equal(step(candidate(), fence()).decision.outcome, 'settled');
});

test('DOMSnapshot minus-one strings denote empty boolean attributes, not missing coverage', () => {
  const snapshot = { strings: ['BUTTON', 'disabled'], documents: [{ nodes: {
    nodeType: [1], nodeName: [0], parentIndex: [-1], nodeValue: [-1],
    attributes: [[1, -1]],
  } }] };
  assert.deepEqual(snapshotCommon(snapshot), [[-1, 1, 'BUTTON', '', [['disabled', '']]]]);
});

test('expiry wins at equality and policy rejects zero quiet', () => {
  assert.throws(() => initial(100, { quiet: 0, maxGap: 10 }));
  assert.equal(step(candidate(), fence({ now: 1_000_000 })).decision.outcome, 'deadline');
});

test('route, epoch, material, generation, activity and acquisition gaps reset credit', () => {
  for (const changed of [
    { key: 'connection-1/frame/epoch-1/route-1' },
    { key: 'connection-1/frame/epoch-2/route-0' },
    { material: 2 }, { activity: 1 }, { generation: 'install-2' },
    { start: 300_000, end: 300_010, now: 300_010 },
  ]) {
    const result = step(first(), sample(2, 200_010, changed));
    assert.equal(result.decision.outcome, 'pending');
    assert.equal(result.state.window.count, 1);
  }
});

test('busy, missing evidence, loss, reordered and overlapping samples cannot earn quiet', () => {
  assert.equal(step(first(), sample(2, 200_010, { busy: true })).state.window, null);
  for (const changed of [{ busy: undefined }, { material: undefined }, { material: null },
    { activity: null }, { generation: '' }, { coverage: 'partial' }]) {
    assert.equal(step(first(), sample(2, 200_010, changed)).decision.outcome, 'unavailable');
  }
  assert.equal(step(first(), sample(1, 200_010)).decision.outcome, 'unavailable');
  assert.equal(step(first(), sample(2, 5)).decision.outcome, 'unavailable');
  assert.equal(step(first(), { kind: 'loss', now: 100, reason: 'overflow' }).state.window, null);
  const reset = step(first(), { kind: 'reset', now: 100, reason: 'route-acquisition' });
  assert.equal(reset.state.window, null);
  assert.equal(reset.decision.outcome, 'pending');
});

test('capture fence rejects wrong material, route, busy, absent capture and coverage', () => {
  for (const changed of [
    { key: 'old' }, { material: 9 }, { generation: 'reinstalled' },
    { busy: true }, { matchesCapture: false },
    { coverage: 'unknown' }, { captureStart: 1 }, { captureEnd: 220_000 },
    { start: undefined }, { end: null },
  ]) assert.equal(step(candidate(), fence(changed)).decision.outcome, 'pending');
  assert.notEqual(step(first(), fence()).decision.outcome, 'settled');
});

test('outcomes reject false-ready, missing evidence, wrong source/version and lifecycle bait', () => {
  const task = { source: 'https://example.org/v1', expected: { answer: 'correct' } };
  const good = { location: task.source, bodyPresent: true, values: { answer: 'correct' } };
  assert.equal(judge(task, good), true);
  for (const bad of [null, {}, { ...good, values: { answer: null } },
    { ...good, values: { answer: 'pending' }, ready: 'complete' },
    { ...good, bodyPresent: false }, { ...good, location: 'https://example.org/v2' },
    { ...good, values: {} }]) assert.equal(judge(task, bad), false);
  assert.equal(judge({ ...task, expected: { answer: null } }, { ...good, values: { answer: null } }), false);
});

test('obsolete loader and other frame events do not satisfy lifecycle baselines', () => {
  const events = new NavigationEvents('main');
  events.receive({ method: 'Page.frameNavigated', params: { frame: { id: 'main', loaderId: 'new' } } }, 10);
  for (const [frameId, loaderId] of [['main', 'old'], ['child', 'new']]) {
    events.receive({ method: 'Page.lifecycleEvent', params: { frameId, loaderId, name: 'load' } }, 20);
  }
  assert.equal(events.signal('load', 'new', 30), null);
  events.receive({ method: 'Page.lifecycleEvent',
    params: { frameId: 'main', loaderId: 'new', name: 'load' } }, 40);
  assert.equal(events.signal('load', 'new', 50), 40);
  events.receive({ method: 'Page.navigatedWithinDocument', params: { frameId: 'main' } }, 60);
  assert.equal(events.route, 1);
});

test('HTTP redirects replace an outstanding request and open streams block idle', () => {
  const events = new NavigationEvents('main');
  events.receive({ method: 'Page.frameNavigated', params: { frame: { id: 'main', loaderId: 'new' } } }, 10);
  for (let i = 0; i < 2; i++) events.receive({ method: 'Network.requestWillBeSent',
    params: { requestId: 'stream', request: { url: 'https://example.org/stream' } } }, 20 + i);
  assert.equal(events.requests.size, 1);
  assert.equal(events.signal('http-idle0-500ms', 'new', 1_000_000), null);
  events.receive({ method: 'Network.loadingFailed', params: { requestId: 'stream' } }, 100);
  assert.equal(events.signal('http-idle0-500ms', 'new', 500_099), null);
  assert.equal(events.signal('http-idle0-500ms', 'new', 500_100), 500_100);
});

class SilentSocket extends EventTarget {
  send() {}
  close() {}
}

test('absolute command expiry poisons even under continuous unrelated events', async () => {
  const socket = new SilentSocket(), cdp = new CDP(socket), start = now();
  const flood = setInterval(() => socket.dispatchEvent(new MessageEvent('message', {
    data: JSON.stringify({ method: 'Network.dataReceived', params: {} }),
  })), 1);
  try {
    await assert.rejects(cdp.call('Never.respond', {}, undefined, start + 30_000), /command-deadline/);
    assert.ok(now() - start < 500_000);
    await assert.rejects(cdp.call('Never.retry'), /command-deadline/);
  } finally { clearInterval(flood); }
});

test('a late reply cannot beat an expired timer on a blocked host event loop', async () => {
  const socket = new SilentSocket(), cdp = new CDP(socket), deadline = now() + 10_000;
  const response = cdp.call('Late.reply', {}, undefined, deadline);
  while (now() <= deadline) {}
  socket.dispatchEvent(new MessageEvent('message', { data: '{"id":1,"result":{}}' }));
  await assert.rejects(response, /command-deadline/);
});

test('real reducer CLI runs and trace checker rejects false-ready tampering and missing records', () => {
  const inputs = [{ kind: 'init', deadline: 1_000_000 }, sample(1, 0),
    sample(2, 200_010), fence()];
  const run = spawnSync(process.execPath, ['benchmarks/readiness/reducer.mjs'], {
    input: inputs.map(JSON.stringify).join('\n'), encoding: 'utf8',
  });
  assert.equal(run.status, 0, run.stderr);
  const [init, ...records] = run.stdout.trim().split('\n').map(JSON.parse);
  const transitions = records.map((record, index) => ({ index, ...record }));
  const trace = { version: 1, init: init.state, transitions, final: records.at(-1).state };
  assert.equal(checkTrace(trace).outcome, 'settled');
  const broken = structuredClone(trace);
  broken.transitions[1].input.coverage = 'unknown';
  assert.throws(() => checkTrace(broken));
  assert.throws(() => checkTrace({ ...trace, transitions: [] }));
  assert.throws(() => checkTrace({ ...trace, final: null }));
  assert.throws(() => checkTrace({ ...trace, transitions: transitions.slice(1) }));
  assert.throws(() => checkTrace({ ...trace, transitions: transitions.slice(0, -1),
    final: transitions.at(-2).state }));
});
