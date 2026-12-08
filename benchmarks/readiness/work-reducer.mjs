import { initial, step, POLICY } from './reducer.mjs';
import { sameWork, WORK_VERSION } from './work-ledger.mjs';

// Tracking is usable when it was armed before navigation, has a known owner and
// continuous coverage. Parser completion is a progressing state, not a defect.
function tracked(work) {
  return work?.version === WORK_VERSION && work.coverage === 'continuous' &&
    work.armedBeforeNavigation === true &&
    typeof work.owner === 'string' && !work.owner.endsWith('/null');
}

export function initialObservedWork(deadline, policy = POLICY) {
  return { semantic: initial(deadline, policy), work: null, candidateWork: null,
    outcome: 'pending', materialStability: null };
}

export function stepObservedWork(previous, input) {
  const state = structuredClone(previous);
  let semantic = state.semantic;
  if (input.kind === 'sample' || input.kind === 'fence') {
    if (!tracked(input.work)) {
      const result = step(semantic, { kind: 'loss', now: input.now, reason: 'work-coverage-unavailable' });
      state.semantic = result.state;
      state.outcome = result.decision.outcome;
      state.candidateWork = null;
      return { state, decision: result.decision };
    }
    if (input.work.parser !== 'complete') {
      // Waiting for parsing honours the fixed deadline and keeps the previous
      // quiet credit cleared; it never becomes a positive sample.
      const result = step(semantic, { kind: 'tick', now: input.now });
      state.semantic = result.state;
      state.outcome = result.decision.outcome;
      state.work = input.work;
      state.candidateWork = null;
      state.materialStability = null;
      return { state, decision: result.decision.outcome === 'pending'
        ? { ...result.decision, reason: 'parser-pending' } : result.decision };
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
