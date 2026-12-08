import { createInterface } from 'node:readline';
import { pathToFileURL } from 'node:url';

// Quiet interval and maximum sample gap are experiment parameters; the live
// comparison records whichever values it ran with.
export const POLICY = Object.freeze({
  quiet: Number(process.env.READINESS_QUIET_US || 200_000),
  maxGap: Number(process.env.READINESS_MAX_GAP_US || 250_000),
});
const evidence = input => input.coverage === 'complete' && typeof input.busy === 'boolean' &&
  ['key', 'generation'].every(key => typeof input[key] === 'string' && input[key].length > 0) &&
  ['material', 'activity'].every(key => Number.isSafeInteger(input[key]) && input[key] >= 0);

export function initial(deadline, policy = POLICY) {
  if (!Number.isSafeInteger(deadline) || deadline <= 0 ||
      !Number.isSafeInteger(policy.quiet) || policy.quiet <= 0 ||
      !Number.isSafeInteger(policy.maxGap) || policy.maxGap <= 0) {
    throw new Error('invalid reducer policy');
  }
  return { deadline, policy, lastNow: -1, lastEnd: -1, lastSeq: 0, window: null, outcome: 'pending' };
}

export function step(previous, input) {
  const state = structuredClone(previous);
  const finish = (outcome, reason, witness = null) => {
    state.outcome = outcome;
    return { state, decision: { outcome, reason, witness } };
  };
  if (state.outcome === 'deadline') return finish('deadline', 'budget');
  if (!Number.isSafeInteger(input.now) || input.now < state.lastNow) {
    state.window = null;
    return finish('unavailable', 'clock-order');
  }
  state.lastNow = input.now;
  if (input.now >= state.deadline) return finish('deadline', 'budget');
  if (input.kind === 'loss') {
    state.window = null;
    return finish('unavailable', input.reason);
  }
  if (input.kind === 'reset') {
    state.window = null;
    state.lastEnd = input.now;
    return finish('pending', input.reason);
  }
  if (input.kind === 'tick') return finish('pending', 'fresh-sample-required');
  if (input.kind === 'fence') {
    const w = state.window;
    const same = w && input.key === w.last.key && input.material === w.last.material &&
      input.activity === w.last.activity && input.generation === w.last.generation;
    if (previous.outcome !== 'candidate' || !same || !evidence(input) ||
        input.busy !== false || input.matchesCapture !== true ||
        !Number.isSafeInteger(input.captureStart) || !Number.isSafeInteger(input.captureEnd) ||
        !Number.isSafeInteger(input.start) || !Number.isSafeInteger(input.end) ||
        input.captureStart < w.last.end || input.captureEnd < input.captureStart ||
        input.start < input.captureEnd || input.end < input.start || input.now < input.end ||
        input.captureStart - w.last.end > state.policy.maxGap ||
        input.start - input.captureEnd > state.policy.maxGap) {
      state.window = null;
      return finish('pending', 'capture-fence-rejected');
    }
    return finish('settled', 'capture-bound', {
      first: w.first, last: w.last, count: w.count, closing: input,
      quiet: w.last.start - w.first.end,
    });
  }
  if (input.kind !== 'sample' || !Number.isSafeInteger(input.seq) ||
      input.seq <= state.lastSeq || !Number.isSafeInteger(input.start) ||
      !Number.isSafeInteger(input.end) || input.start <= state.lastEnd ||
      input.end < input.start || input.now < input.end) {
    state.window = null;
    return finish('unavailable', 'sample-order');
  }
  state.lastSeq = input.seq;
  state.lastEnd = input.end;
  if (!evidence(input)) {
    state.window = null;
    return finish('unavailable', 'required-evidence-missing');
  }
  if (input.busy) {
    state.window = null;
    return finish('pending', 'positive-busy');
  }
  const w = state.window;
  const equal = w && ['key', 'generation', 'material', 'activity'].every(
    k => input[k] === w.last[k]) && input.start - w.last.end <= state.policy.maxGap;
  state.window = equal
    ? { first: w.first, last: input, count: w.count + 1 }
    : { first: input, last: input, count: 1 };
  const next = state.window;
  if (next.count >= 2 && input.start - next.first.end >= state.policy.quiet) {
    return finish('candidate', 'sampled-quiet', {
      first: next.first, last: next.last, count: next.count,
      quiet: input.start - next.first.end,
    });
  }
  return finish('pending', equal ? 'interval-short' : 'new-window');
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  let state;
  for await (const line of createInterface({ input: process.stdin })) {
    const input = JSON.parse(line);
    if (input.kind === 'init') {
      state = initial(input.deadline, input.policy);
      console.log(JSON.stringify({ version: 1, state }));
    } else {
      if (!state) throw new Error('init required');
      const before = state;
      const result = step(state, input);
      state = result.state;
      console.log(JSON.stringify({ version: 1, input, before, ...result }));
    }
  }
}
