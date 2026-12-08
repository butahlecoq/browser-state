import { mkdir, readFile, writeFile } from 'node:fs/promises';
import { resolve, join, dirname } from 'node:path';
import { fileURLToPath } from 'node:url';
import { createHash } from 'node:crypto';
import { execFileSync } from 'node:child_process';
import { loadavg, cpus } from 'node:os';
import { CDP, ownedBrowser } from './cdp.mjs';
import { trial } from './runner.mjs';
import { WORK_CASES, WORK_SETTINGS, workTask, workFixtureServer } from './work-fixtures.mjs';

const [outArg, names = Object.keys(WORK_CASES).join(','), methods = 'work-survey'] = process.argv.slice(2);
if (!outArg) throw new Error('usage: node work-smoke.mjs NEW_DIR [comma-separated-cases] [comma-separated-methods]');
const out = resolve(outArg);
const root = dirname(fileURLToPath(import.meta.url));
const save = (path, data) => writeFile(path, JSON.stringify(data, null, 2) + '\n');
await mkdir(out, { recursive: false });
let browser, cdp, server;
const wire = [], rows = [];
try {
  const sources = {};
  for (const name of ['runner.mjs', 'collector.mjs', 'reducer.mjs', 'work-ledger.mjs',
    'work-reducer.mjs', 'work-fixtures.mjs', 'work-smoke.mjs', 'cdp.mjs', 'oracle.mjs']) {
    sources[name] = createHash('sha256').update(await readFile(join(root, name))).digest('hex');
  }
  await save(join(out, 'manifest.json'), { version: 2, purpose: 'controlled correctness smoke; not a performance comparison',
    settings: WORK_SETTINGS, cases: names.split(','), methods: methods.split(','), sources,
    commit: execFileSync('git', ['rev-parse', 'HEAD'], { encoding: 'utf8' }).trim(),
    loadavg: loadavg(), cores: cpus().length,
    captureOracle: 'unverified; independent captured-artifact oracle not merged',
    claim: 'pending known work never yields a positive observed-work candidate; no global completion claim' });
  server = await workFixtureServer();
  browser = await ownedBrowser(join(out, 'browser'));
  cdp = new CDP(browser.socket, entry => wire.push(entry));
  await save(join(out, 'browser.json'), await cdp.call('Browser.getVersion'));
  const originalCall = cdp.call.bind(cdp);
  let inject = false;
  cdp.call = async (method, params, session, deadline) => {
    if (inject && method === 'DOMSnapshot.captureSnapshot') {
      inject = false;
      await originalCall('Runtime.evaluate', { expression: `fetch('/data').then(r=>r.text())` }, session, deadline);
    }
    return originalCall(method, params, session, deadline);
  };
  for (const name of names.split(',')) {
    if (!(name in WORK_CASES)) throw new Error('unknown fixture');
    for (const method of methods.split(',')) {
      const directory = join(out, `${name}-${method}`);
      await mkdir(directory);
      inject = name === 'capture-request';
      const row = await trial(cdp, method, `${server.origin}/${name}`, workTask(server.origin, name),
        directory, WORK_SETTINGS);
      rows.push(row);
      await save(join(out, 'summary.json'), rows);
      console.log(JSON.stringify({ case: name, method, classification: row.classification,
        signalMs: row.signal / 1000, decision: row.decision?.outcome,
        pending: row.workEvidence?.outstanding.length, gap: row.workEvidence?.gap, error: row.error }));
      if (cdp.failure) throw new Error(cdp.failure);
    }
  }
} finally {
  await save(join(out, 'requests.json'), server?.requests ?? []);
  if (cdp) cdp.poison('owned-shutdown');
  if (browser) await browser.cleanup();
  if (server) await server.close();
  await writeFile(join(out, 'wire.jsonl'), wire.map(entry => JSON.stringify(entry)).join('\n') + '\n');
}
