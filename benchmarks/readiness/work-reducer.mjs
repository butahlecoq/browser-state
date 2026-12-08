import { initial, step, POLICY } from './reducer.mjs';
import { validWork, sameWork } from './work-ledger.mjs';

export function initialObservedWork(deadline, policy = POLICY) {
  return { semantic: initial(deadline, policy), work: null, candidateWork: null,
    outcome: 'pending', materialStability: null };
}

export function stepObservedWork(previous, input) {
  const state = structuredClone(previous);
  let semantic = state.semantic;
  if (input.kind === 'sample' || input.kind === 'fence') {
    if (!validWork(input.work)) {
      const result = step(semantic, { kind: 'loss', now: input.now, reason: 'work-coverage-unavailable' });
      state.semantic = result.state;
      state.outcome = result.decision.outcome;
      state.candidateWork = null;
      return { state, decision: result.decision };
    }
    if (!sameWork(state.work, input.work) || input.workChangedDuringAcquisition) {
      semantic = { ...semantic, window: null, outcome: 'pending' };
      state.candidateWork = null;
    }
    state.work = input.work;
  }
  const blocked = input.work?.outstanding.length > 0;
  const fenceAllowed = input.kind !== 'fence' ||
    (sameWork(previous.candidateWork, input.work) && !blocked && !input.workChangedDuringAcquisition);
  const result = step(semantic, input.kind === 'fence' && !fenceAllowed
    ? { ...input, matchesCapture: false } : input);
  state.semantic = result.state;
  state.outcome = result.decision.outcome;
  if (!result.state.window || result.state.window.count < 2) state.materialStability = null;
  let decision = result.decision;
  if (decision.outcome === 'candidate') {
    state.materialStability = decision.witness;
    if (blocked) {
      state.outcome = 'stable-but-pending';
      decision = { ...decision, outcome: state.outcome, reason: 'observed-work-pending' };
      state.candidateWork = null;
    } else state.candidateWork = input.work;
  }
  if (decision.outcome === 'settled') {
    decision = { ...decision, work: input.work, applicationReadiness: 'unknown' };
  }
  return { state, decision };
}
