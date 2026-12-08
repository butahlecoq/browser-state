import test from 'node:test';
import assert from 'node:assert/strict';
import { initialWork, reduceWork, normalizeWork, workSnapshot, validWork, WORK_LIMIT } from './work-ledger.mjs';
import { initialObservedWork, stepObservedWork } from './work-reducer.mjs';

const committed = () => reduceWork(initialWork('f'), { kind: 'commit', frame: 'f', loader: 'l' }, 1);
const parsed = () => reduceWork(committed(), { kind: 'parser', frame: 'f', loader: 'l' }, 2);
const start = (id = 'r', resource = 'Fetch') => ({ kind: 'start', id, frame: 'f', loader: 'l', resource, redirect: false });
const terminal = id => ({ kind: 'terminal', id, reason: 'finished' });
const sample = (seq, time, work, extra = {}) => ({ kind: 'sample', seq,
  start: time, end: time + 10, now: time + 10, key: 'f/l/route0', generation: 'collector',
  material: 1, activity: 0, busy: false, coverage: 'complete', work: workSnapshot(work), ...extra });
const advance = (s, input) => stepObservedWork(s, input);
const candidate = (work = parsed()) => {
  const first = advance(initialObservedWork(2_000_000), sample(1, 10, work));
  return advance(first.state, sample(2, 200_020, work));
};
const fence = work => ({ kind: 'fence', now: 210_100, start: 210_090, end: 210_100,
  captureStart: 200_031, captureEnd: 210_080, key: 'f/l/route0', generation: 'collector',
  material: 1, activity: 0, busy: false, coverage: 'complete', matchesCapture: true,
  work: workSnapshot(work) });

test('empty parsed work can bind; missing or v1 work never becomes empty debt', () => {
  assert.equal(advance(candidate().state, fence(parsed())).decision.outcome, 'settled');
  for (const work of [undefined, {}, { ...workSnapshot(parsed()), version: 1 },
    workSnapshot(committed()), { ...workSnapshot(parsed()), coverage: 'gap' }]) {
    if (work?.parser === 'pending') {
      // A committed document that has not finished parsing is a waiting state,
      // not a defect: the next sample after DCL may still settle.
      const waiting = advance(initialObservedWork(2_000_000),
        { ...sample(1, 10, parsed()), work });
      assert.equal(waiting.decision.outcome, 'pending');
      assert.equal(waiting.decision.reason, 'parser-pending');
      continue;
    }
    assert.equal(advance(initialObservedWork(2_000_000), { ...sample(1, 10, parsed()), work }).decision.outcome, 'unavailable');
  }
});

test('all observed resources block, including opaque long polls, images, scripts and EventSource', () => {
  for (const type of ['Fetch', 'Script', 'Image', 'EventSource', 'Other', 'Media', 'Ping']) {
    const pending = reduceWork(parsed(), start('r', type), 3);
    assert.equal(candidate(pending).decision.outcome, 'stable-but-pending');
    const done = reduceWork(pending, terminal('r'), 300_000);
    assert.equal(advance(candidate(pending).state, sample(3, 310_000, done)).decision.outcome, 'pending');
    const fresh = advance(advance(candidate(pending).state, sample(3, 310_000, done)).state, sample(4, 510_010, done));
    assert.equal(fresh.decision.outcome, 'candidate');
  }
});

test('headers do not discharge debt; redirect conserves a lineage; failure closes but is not success', () => {
  const pending = reduceWork(parsed(), start(), 3);
  assert.equal(normalizeWork({ method: 'Network.responseReceived', params: { requestId: 'r' } }), null);
  const redirected = reduceWork(pending, { ...start(), redirect: true }, 4);
  assert.equal(workSnapshot(redirected).outstanding.length, 1);
  assert.equal(redirected.entries.r.hop, 1);
  const failed = reduceWork(redirected, { kind: 'terminal', id: 'r', reason: 'failed' }, 5);
  assert.equal(workSnapshot(failed).outstanding.length, 0);
  assert.equal(candidate(failed).decision.outcome, 'candidate');
  assert.equal(reduceWork(failed, terminal('r'), 6).gap, 'unknown-terminal');
});

test('work entirely during capture invalidates confidence despite zero closing debt', () => {
  const done = reduceWork(reduceWork(parsed(), start(), 200_040), terminal('r'), 210_000);
  assert.equal(workSnapshot(done).outstanding.length, 0);
  assert.notEqual(advance(candidate().state, fence(done)).decision.outcome, 'settled');
  assert.equal(advance(candidate().state, { ...fence(parsed()), workChangedDuringAcquisition: true }).decision.outcome, 'pending');
});

test('routes retain pending requests; replacement, ambiguous owner, gaps and overflow fail closed', () => {
  const pending = reduceWork(parsed(), start(), 3);
  const routed = reduceWork(pending, { kind: 'route', frame: 'f' }, 4);
  assert.equal(Object.keys(routed.entries).length, 1);
  assert.equal(candidate(routed).decision.outcome, 'stable-but-pending');
  for (const event of [{ kind: 'gap', reason: 'lost' },
    { ...start('other'), loader: 'different' },
    { kind: 'commit', frame: 'f', loader: 'new' },
    { kind: 'channel', id: 'ws', resource: 'WebSocket' }]) {
    assert.equal(validWork(workSnapshot(reduceWork(pending, event, 4))), false);
  }
  const full = parsed();
  for (let i = 0; i < WORK_LIMIT; i++) full.entries[i] = { id: String(i) };
  assert.equal(reduceWork(full, start('extra'), 4).gap, 'ledger-cap');
});

test('visibility animation debt blocks while decorative animation evidence adds no debt', () => {
  const active = reduceWork(parsed(), { kind: 'animations', active: ['opacity-1'] }, 3);
  assert.equal(candidate(active).decision.outcome, 'stable-but-pending');
  const ended = reduceWork(active, { kind: 'animations', active: [] }, 4);
  assert.equal(candidate(ended).decision.outcome, 'candidate');
  assert.equal(reduceWork(ended, { kind: 'animations', active: [] }, 5).revision, ended.revision);
  assert.equal(candidate(reduceWork(parsed(), { kind: 'animation-discovery' }, 3)).decision.outcome, 'stable-but-pending');
});

test('future timers are unknown and intentionally cannot prevent a candidate', () => {
  assert.equal(candidate().decision.outcome, 'candidate');
  assert.equal(workSnapshot(parsed()).futureWork, 'unknown');
});
