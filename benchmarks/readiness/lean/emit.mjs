import { createHash } from 'node:crypto';
import { readFile, writeFile } from 'node:fs/promises';
import { pathToFileURL } from 'node:url';

const [source, output, variant] = process.argv.slice(2);
const { initial, step } = await import(pathToFileURL(source).href);
const sample = (seq, start, extra = {}) => ({
  kind: 'sample', seq, start, end: start, now: start,
  key: 'connection:target:frame:document:A', generation: 'collector:A',
  material: 1, activity: 1, coverage: 'complete', busy: false, ...extra,
});
const first = sample(1, 1);
const second = sample(2, 4);
const fence = {
  ...sample(3, 6), kind: 'fence',
  captureStart: 5, captureEnd: 5, matchesCapture: true,
};
const curated = [
  ['success', [first, second, fence]],
  ['quiet-below', [first, sample(2, 2)]],
  ['quiet-equal', [first, sample(2, 3)]],
  ['gap-equal', [first, sample(2, 4)]],
  ['gap-above', [first, sample(2, 5)]],
  ['route-reset', [first, sample(2, 4, { key: 'connection:target:frame:document:B' }), fence]],
  ['generation-reset', [first, sample(2, 4, { generation: 'collector:B' }), fence]],
  ['activity-reset', [first, sample(2, 4, { activity: 2 }), fence]],
  ['material-reset', [first, sample(2, 4, { material: 2 }), fence]],
  ['unavailable', [first, sample(2, 4, { coverage: 'unknown' }), fence]],
  ['busy', [first, sample(2, 4, { busy: true }), fence]],
  ['capture-overlap', [first, second, { ...fence, captureStart: 3 }]],
  ['capture-mismatch', [first, second, { ...fence, matchesCapture: false }]],
  ['deadline-tie', [first, second, { ...fence, now: 20 }]],
  ['loss-reset', [first, { kind: 'loss', now: 2, reason: 'loss' }, second]],
  ['explicit-reset', [first, { kind: 'reset', now: 2, reason: 'reset' }, second]],
  ['clock-backward', [first, { kind: 'tick', now: 10 }, sample(2, 4)]],
  ['deadline-revival', [{ kind: 'tick', now: 20 }, first]],
  ['stale-fence', [first, second, {
    ...fence, captureStart: 14, captureEnd: 15, start: 16, end: 16, now: 16,
  }]],
  ['sequence-reuse', [first, sample(1, 4)]],
  ['safe-integer-boundary', [
    sample(1, Number.MAX_SAFE_INTEGER - 5),
    sample(2, Number.MAX_SAFE_INTEGER - 2),
    { ...fence, captureStart: Number.MAX_SAFE_INTEGER - 1,
      captureEnd: Number.MAX_SAFE_INTEGER - 1, start: Number.MAX_SAFE_INTEGER,
      end: Number.MAX_SAFE_INTEGER, now: Number.MAX_SAFE_INTEGER },
  ], Number.MAX_SAFE_INTEGER],
  ['fence-gap-equal', [first, second, { ...fence, start: 7, end: 7, now: 7 }]],
  ['fence-gap-above', [first, second, { ...fence, start: 8, end: 8, now: 8 }]],
  ['clock-high-water', [first, { kind: 'tick', now: 10 }, sample(2, 4),
    { kind: 'tick', now: 5 }]],
];
if (variant === 'without-success') {
  // Remove every settlement regardless of the fence-gap policy: no fence may
  // match its capture, so the checker must reject a trace that settles nothing.
  for (const [, inputs] of curated) {
    for (const input of inputs) {
      if (input.kind === 'fence') input.matchesCapture = false;
    }
  }
} else if (variant !== undefined) {
  throw new Error('unknown trace variant');
}

const alphabet = [
  {}, { key: 'connection:target:frame:document:B' }, { generation: 'collector:B' },
  { busy: true }, { coverage: 'unknown' }, { kind: 'loss', reason: 'loss' },
];
const scenarios = [...curated];
for (let a = 0; a < alphabet.length; a++) {
  for (let b = 0; b < alphabet.length; b++) {
    for (let c = 0; c < alphabet.length; c++) {
      scenarios.push([`generated-${a}-${b}-${c}`, [a, b, c].map(
        (choice, index) => sample(index + 1, 1 + index * 3, alphabet[choice]),
      )]);
    }
  }
}

function normalizedSample(s) {
  return {
    seq: s.seq ?? -1, start: s.start ?? -1, end: s.end ?? -1, now: s.now,
    key: s.key ?? '', generation: s.generation ?? '',
    material: s.material ?? -1, activity: s.activity ?? -1,
    coverage: s.coverage ?? '', busy: s.busy === false ? 0 : s.busy === true ? 1 : -1,
  };
}
function normalizedInput(i) {
  return {
    ...normalizedSample(i), kind: i.kind,
    captureStart: i.captureStart ?? -1, captureEnd: i.captureEnd ?? -1,
    matchesCapture: i.matchesCapture === true,
  };
}
function normalizedWindow(w) {
  return { first: normalizedSample(w.first), last: normalizedSample(w.last), count: w.count };
}
function normalizedState(s) {
  return {
    deadline: s.deadline, quiet: s.policy.quiet, maxGap: s.policy.maxGap,
    lastNow: s.lastNow, lastEnd: s.lastEnd, lastSeq: s.lastSeq, outcome: s.outcome,
    window: s.window ? normalizedWindow(s.window) : null,
  };
}
const cases = scenarios.map(([name, inputs, deadline = 20], id) => {
  let state = initial(deadline, { quiet: 2, maxGap: 3 });
  const start = normalizedState(state);
  const rows = inputs.map(input => {
    const before = normalizedState(state);
    const result = step(state, input);
    state = result.state;
    return {
      input: normalizedInput(input), before, after: normalizedState(state),
      decision: {
        outcome: result.decision.outcome, reason: result.decision.reason,
        witness: result.decision.witness ? {
          ...normalizedWindow(result.decision.witness),
          quiet: result.decision.witness.quiet,
          closing: result.decision.witness.closing
            ? normalizedInput(result.decision.witness.closing) : null,
        } : null,
      },
    };
  });
  return { id, name, initial: start, rows };
});
const trace = {
  version: 2,
  sourceHash: createHash('sha256').update(await readFile(source)).digest('hex'),
  cases,
};
await writeFile(output, JSON.stringify(trace));
console.log(`emitted ${cases.length} cases from actual module ${source}`);
