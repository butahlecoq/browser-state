import { readFile } from 'node:fs/promises';
import { join } from 'node:path';
import assert from 'node:assert/strict';
import { checkTrace } from './check-trace.mjs';

let count = 0;
for (const directory of process.argv.slice(2)) {
  const summary = JSON.parse(await readFile(join(directory, 'curated/summary.json')));
  assert.ok(summary.rows.length > 0);
  for (const row of summary.rows) {
    const expected = row.task === 'late' ? 'false-ready' : row.task === 'churn' ? 'deadline'
      : ['unavailable', 'shadow'].includes(row.task) ? 'unavailable' : 'capture-unverified';
    assert.equal(row.classification, expected, `${row.task}/${row.method}`);
    if (row.outcome) {
      assert.equal(row.captureCorrect, null);
      assert.equal(row.stableHorizonVerified, false);
    }
    const raw = join(directory, 'raw', `${row.task}-${row.method}`);
    const outcomes = JSON.parse(await readFile(join(raw, 'outcomes.json')));
    if (row.task === 'late') {
      assert.equal(outcomes[0].correct, false, 'a fast incorrect observation cannot win');
      assert.equal(outcomes.at(-1).correct, true, 'timer really delivered the required fact');
    }
    if (row.method === 'survey' || row.method === 'snapshot') {
      const trace = JSON.parse(await readFile(join(raw, 'transitions.json')));
      checkTrace(trace);
      if (row.classification === 'capture-unverified') {
        assert.equal(trace.final.outcome, 'settled');
        const witness = trace.transitions.at(-1).decision.witness;
        assert.ok(witness.quiet >= 200_000);
        assert.ok(witness.count >= 2);
      }
      if (row.task === 'property' || row.task === 'hidden') {
        const materials = new Set(trace.transitions.filter(t => t.input.kind === 'sample')
          .map(t => t.input.material));
        assert.ok(materials.size >= 2, 'native property or CSS hidden-state change was sampled');
        if (row.method === 'survey') {
          assert.ok(trace.transitions.filter(t => t.input.kind === 'sample')
            .every(t => t.input.activity === 0), 'change did not rely on DOM mutation activity');
        }
      }
      if (row.task === 'busy') {
        assert.ok(trace.transitions.some(t => t.decision.reason === 'positive-busy'));
      }
      if (row.task === 'route') {
        const keys = new Set(trace.transitions.filter(t => t.input.kind === 'sample').map(t => t.input.key));
        assert.ok(keys.size >= 2 || trace.transitions.some(t =>
          t.input.reason === 'ambiguous-route-acquisition'), 'route reset observed');
      }
      if (row.task === 'replacement' && row.method === 'survey') {
        assert.ok(trace.transitions.some(t => t.input.activity > 0), 'identical replacement invalidated');
      }
      if (row.classification === 'capture-unverified') {
        const capture = JSON.parse(await readFile(join(raw, 'capture.json')));
        assert.equal(capture.correspondence, true);
        if (row.task === 'property') {
          assert.ok(capture.post.native.some(([, properties]) => properties.checked === true));
          assert.ok(capture.post.native.some(([, properties]) => properties.selected === true));
        }
        if (row.task === 'stable') {
          assert.ok(capture.post.native.some(([, properties]) => properties.disabled === true));
        }
      }
    }
    count++;
  }
}
assert.ok(count > 0);
console.log(`Verified ${count} fixture trials. Live endpoint matches remain capture-unverified. Late-timer false-ready results are rejected, not promoted.`);
