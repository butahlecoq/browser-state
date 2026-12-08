import { readFile } from 'node:fs/promises';
import { resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import assert from 'node:assert/strict';
import { step } from './reducer.mjs';

export function checkTrace(trace) {
  assert.equal(trace.version, 1);
  assert.ok(trace.init);
  assert.ok(trace.transitions.length > 0, 'empty trace');
  let state = trace.init;
  for (const [index, transition] of trace.transitions.entries()) {
    assert.equal(transition.index, index, 'sequence');
    assert.equal(transition.version, 1);
    assert.deepEqual(transition.before, state, 'before state');
    const expected = step(state, transition.input);
    assert.deepEqual(transition.state, expected.state, 'transition state');
    assert.deepEqual(transition.decision, expected.decision, 'decision');
    state = expected.state;
  }
  assert.deepEqual(trace.final, state, 'final record');
  assert.ok(['settled', 'deadline', 'unavailable'].includes(state.outcome), 'nonterminal trace');
  return { transitions: trace.transitions.length, outcome: state.outcome };
}

if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  console.log(JSON.stringify(checkTrace(JSON.parse(await readFile(process.argv[2])))));
}
