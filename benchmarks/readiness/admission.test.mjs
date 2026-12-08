import test from 'node:test';
import assert from 'node:assert/strict';
import { mkdtemp, readFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import vm from 'node:vm';
import { preflight, admit } from './runner.mjs';
import { expression, judge } from './oracle.mjs';

const task = { id: 'test', source: 'https://example.test/', fields: {
  answer: { selector: 'main', pattern: '(correct)' },
}, expected: { answer: 'correct' } };
const directory = () => mkdtemp(join(tmpdir(), 'browser-state-readiness-admission-regression-'));
const read = async path => JSON.parse(await readFile(path, 'utf8'));

function connection(failAt, poison = false) {
  return {
    calls: [],
    async call(method) {
      this.calls.push(method);
      if (this.failure) throw new Error(this.failure);
      if (method === failAt) {
        if (poison) this.failure = 'command-deadline';
        throw new Error(poison ? this.failure : 'evaluation-failed');
      }
      if (method === 'Target.createBrowserContext') return { browserContextId: 'owned' };
      if (method === 'Target.createTarget') return { targetId: 'owned-target' };
      if (method === 'Target.attachToTarget') return { sessionId: 'owned-session' };
      if (method === 'Runtime.evaluate') return { result: { value: {
        location: task.source, bodyPresent: true, values: { answer: 'correct' },
      } } };
      return {};
    },
  };
}

test('failed context creation persists a transport-invalid attempted row', async () => {
  const out = await directory(), cdp = connection('Target.createBrowserContext', true);
  const row = await preflight(cdp, task, out);
  assert.equal(row.classification, 'transport-invalid');
  assert.equal(row.admitted, false);
  assert.deepEqual(await read(join(out, 'result.json')), row);
  assert.deepEqual(await read(join(out, 'outcomes.json')), []);
});

test('poison aborts the batch and persists its partial summary', async () => {
  const out = await directory(), cdp = connection('Runtime.evaluate', true);
  const summary = await admit(cdp, [task, { ...task, id: 'not-attempted' }], out);
  assert.equal(summary.failed, true);
  assert.equal(summary.aborted, 'command-deadline');
  assert.equal(summary.rows.length, 1);
  assert.equal(summary.rows[0].classification, 'transport-invalid');
  assert.equal(cdp.calls.filter(name => name === 'Target.createBrowserContext').length, 1);
  assert.deepEqual(await read(join(out, 'curated/summary.json')), summary);
});

test('evaluation and cleanup errors persist collector-invalid rows', async () => {
  for (const method of ['Runtime.evaluate', 'Target.disposeBrowserContext']) {
    const out = await directory();
    const row = await preflight(connection(method), task, out);
    assert.equal(row.classification, 'collector-invalid');
    assert.equal(row.admitted, false);
    assert.deepEqual(await read(join(out, 'result.json')), row);
  }
});

test('source-invalid admission is failed even without a transport error', async () => {
  const out = await directory(), cdp = connection();
  cdp.call = async method => {
    cdp.calls.push(method);
    if (method === 'Page.navigate') return { errorText: 'net::ERR_NAME_NOT_RESOLVED' };
    return { browserContextId: 'owned', targetId: 'target', sessionId: 'session' };
  };
  const summary = await admit(cdp, [task], out);
  assert.equal(summary.failed, true);
  assert.equal(summary.rows.length, 2);
  assert.ok(summary.rows.every(row => row.classification === 'source-invalid' && !row.admitted));
  assert.deepEqual(await read(join(out, 'curated/summary.json')), summary);
});

test('healthy admissions retain both successful attempts', async () => {
  const out = await directory();
  const summary = await admit(connection(), [task], out);
  assert.equal(summary.failed, false);
  assert.equal(summary.rows.length, 2);
  assert.ok(summary.rows.every(row => row.admitted && row.classification === 'admitted'));
});

test('ordinary missing-outcome expiry stops polling before the command deadline', async () => {
  let time = 0, evaluations = 0;
  const cdp = connection(), call = cdp.call.bind(cdp), files = new Map();
  cdp.call = async (method, ...args) => {
    if (method === 'Runtime.evaluate') {
      evaluations++;
      assert.equal(evaluations, 1, 'no second command in the final deadline sliver');
      time = 29_899_999;
      return { result: { value: { location: task.source, bodyPresent: true, values: { answer: null } } } };
    }
    return call(method, ...args);
  };
  const run = vm.runInNewContext(`(${preflight.toString()})`, {
    now: () => time, sleep: async ms => { time += ms * 1000; },
    expression, judge, join, save: async (path, value) => files.set(path, value),
  });
  const row = await run(cdp, task, 'artifacts');
  assert.equal(row.classification, 'source-invalid');
  assert.equal(row.reason, 'missing-or-incorrect-outcome');
  assert.equal(cdp.failure, undefined);
  assert.equal(files.get(join('artifacts', 'result.json')), row);
});
