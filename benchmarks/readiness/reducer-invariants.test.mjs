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

test('closing fence bounds candidate-to-capture and capture-to-closing gaps', () => {
  // captureStart must follow the candidate within maxGap (3), and the closing
  // sample must follow the capture end within maxGap. Capture length itself is
  // unbounded, so a slow capture still settles.
  const cand = () => step(step(initial(2000, { quiet: 2, maxGap: 3 }), sample(1, 1)).state,
    sample(2, 4)).state;
  const good = { ...sample(3, 6), kind: 'fence', captureStart: 6, captureEnd: 6, matchesCapture: true };
  assert.equal(step(cand(), good).decision.outcome, 'settled');
  const long = { ...sample(3, 901), kind: 'fence', captureStart: 6, captureEnd: 900,
    start: 901, end: 910, now: 910, matchesCapture: true };
  assert.equal(step(cand(), long).decision.outcome, 'settled');
  for (const input of [
    // Candidate to capture too stale.
    { ...sample(3, 20), kind: 'fence', captureStart: 20, captureEnd: 20, matchesCapture: true },
    // Capture to closing too stale.
    { ...sample(3, 20), kind: 'fence', captureStart: 6, captureEnd: 6, start: 20, end: 20, now: 20, matchesCapture: true },
  ]) {
    const rejected = step(cand(), input);
    assert.equal(rejected.decision.outcome, 'pending');
    assert.equal(rejected.decision.reason, 'capture-fence-rejected');
    assert.equal(rejected.state.window, null);
  }
});
