import test from 'node:test';
import assert from 'node:assert/strict';
import { initial, step } from './reducer.mjs';

const sample = (seq, now, extra = {}) => ({
  kind: 'sample', seq, start: now, end: now, now,
  key: 'epoch:A', generation: 'collector:A',
  material: 1, activity: 1, coverage: 'complete', busy: false, ...extra,
});
const init = () => initial(20, { quiet: 2, maxGap: 3 });
const candidate = () => step(step(init(), sample(1, 1)).state, sample(2, 4)).state;
const fence = start => ({
  ...sample(3, start), kind: 'fence',
  captureStart: 5, captureEnd: start, matchesCapture: true,
});

test('every nonterminal operation rejects call time below the retained high-water mark', () => {
  for (const prior of [
    { kind: 'tick', now: 10 },
    { kind: 'loss', now: 10, reason: 'loss' },
    { kind: 'reset', now: 10, reason: 'reset' },
    sample(2, 4, { now: 10 }),
    fence(10),
    { ...fence(6), now: 10 },
  ]) {
    let state = step(candidate(), prior).state;
    for (const input of [
      sample(3, 5), { kind: 'tick', now: 6 },
      { kind: 'loss', now: 7, reason: 'loss' },
      { kind: 'reset', now: 8, reason: 'reset' }, fence(9),
    ]) {
      const result = step(state, input);
      assert.equal(result.decision.outcome, 'unavailable', `${prior.kind} -> ${input.kind}`);
      assert.equal(result.decision.reason, 'clock-order');
      assert.equal(result.state.window, null);
      state = result.state;
    }
    assert.equal(step(state, { kind: 'tick', now: 10 }).decision.outcome, 'pending');
  }
});

test('deadline is fixed and terminal even across backward or invalid subsequent calls', () => {
  const expired = step(candidate(), { kind: 'tick', now: 20 }).state;
  for (const input of [
    sample(1, 1), { kind: 'tick', now: 21 }, { kind: 'reset', now: 2 },
    { kind: 'loss', now: 3 }, fence(6), { kind: 'tick', now: NaN },
  ]) {
    const result = step(expired, input);
    assert.equal(result.decision.outcome, 'deadline');
    assert.equal(result.decision.reason, 'budget');
    assert.equal(result.state.deadline, 20);
  }
  assert.equal(step(candidate(), fence(20)).decision.outcome, 'deadline');
});

test('closing fence obeys the same inclusive freshness gap as ordinary samples', () => {
  assert.equal(step(candidate(), fence(7)).decision.outcome, 'settled');
  for (const start of [8, 16]) {
    const rejected = step(candidate(), fence(start));
    assert.equal(rejected.decision.outcome, 'pending');
    assert.equal(rejected.decision.reason, 'capture-fence-rejected');
    assert.equal(rejected.state.window, null);
    const fresh = step(rejected.state, sample(3, start + 1));
    assert.equal(fresh.decision.outcome, 'pending');
    assert.equal(fresh.state.window.count, 1);
  }
});
