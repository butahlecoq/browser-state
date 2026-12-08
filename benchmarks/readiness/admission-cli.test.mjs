import test from 'node:test';
import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { mkdtemp, readFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';

test('CLI retains failed admissions and exits nonzero, including a poisoned connection', async () => {
  for (const poison of [false, true]) {
    const base = await mkdtemp(join(tmpdir(), 'browser-state-readiness-admission-cli-'));
    const out = join(base, 'run');
    const preload = `import { CDP } from ${JSON.stringify(new URL('./cdp.mjs', import.meta.url).href)};
      const call = CDP.prototype.call;
      CDP.prototype.call = function(method, ...args) {
        if (method === 'Page.navigate') {
          ${poison
            ? "this.poison('injected-command-deadline'); return Promise.reject(new Error(this.failure));"
            : "return Promise.resolve({ errorText: 'injected-source-failure' });"}
        }
        return call.call(this, method, ...args);
      };`;
    const child = spawn(process.execPath, ['--import', 'data:text/javascript,' + encodeURIComponent(preload),
      new URL('./runner.mjs', import.meta.url).pathname, 'preflight', '--out', out, '--tasks', 'LF2'],
    { stdio: ['ignore', 'pipe', 'pipe'] });
    let stdout = '', stderr = '';
    child.stdout.on('data', data => stdout += data);
    child.stderr.on('data', data => stderr += data);
    const code = await new Promise((resolve, reject) => {
      child.once('error', reject);
      child.once('exit', resolve);
    });
    const summary = JSON.parse(await readFile(join(out, 'curated/summary.json'), 'utf8'));
    console.log(JSON.stringify({ artifact: out, code, stdout, stderr, rows: summary.rows.length }));
    assert.equal(code, 1);
    assert.equal(summary.failed, true);
    assert.equal(summary.rows.length, poison ? 1 : 2);
    assert.ok(summary.rows.every(row => row.classification === (poison ? 'transport-invalid' : 'source-invalid')));
    if (poison) assert.equal(summary.aborted, 'injected-command-deadline');
    for (const row of summary.rows) {
      const raw = join(out, 'raw', `${row.task}-admission-${row.attempt}`);
      assert.equal(JSON.parse(await readFile(join(raw, 'result.json'), 'utf8')).admitted, false);
      assert.deepEqual(JSON.parse(await readFile(join(raw, 'outcomes.json'), 'utf8')), []);
    }
    assert.ok((await readFile(join(out, 'raw/wire.jsonl'), 'utf8')).includes('Browser.getVersion'));
  }
});
