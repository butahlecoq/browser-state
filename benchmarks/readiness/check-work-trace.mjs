import { readFile } from 'node:fs/promises';
import { resolve, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { isDeepStrictEqual } from 'node:util';
import { initialWork, reduceWork } from './work-ledger.mjs';
import { initialObservedWork, stepObservedWork } from './work-reducer.mjs';

export function checkObservedTrace(trace, workTrace) {
  const require = (condition, reason) => { if (!condition) throw new Error(reason); };
  require(trace.version === 2 && workTrace.version === 2, 'v2-required');
  require(Array.isArray(trace.transitions) && trace.transitions.length > 0, 'missing-decisions');
  let state = initialObservedWork(trace.init.semantic.deadline, trace.init.semantic.policy);
  require(isDeepStrictEqual(state, trace.init), 'bad-initial-state');
  for (const [index, transition] of trace.transitions.entries()) {
    require(transition.index === index && transition.version === 2, 'decision-order');
    require(isDeepStrictEqual(transition.before, state), 'decision-before');
    const result = stepObservedWork(state, transition.input);
    require(isDeepStrictEqual(result.state, transition.state) &&
      isDeepStrictEqual(result.decision, transition.decision), 'decision-replay');
    state = result.state;
  }
  require(isDeepStrictEqual(trace.final, state), 'decision-final');
  require(Array.isArray(workTrace.transitions) && workTrace.transitions.length > 0, 'missing-work-transitions');
  let work = initialWork(workTrace.transitions[0].before.frame);
  for (const transition of workTrace.transitions) {
    require(transition.version === 2 && isDeepStrictEqual(work, transition.before), 'work-before');
    work = reduceWork(work, transition.event, transition.received);
    require(isDeepStrictEqual(work, transition.state), 'work-replay');
  }
  require(isDeepStrictEqual(work, workTrace.final), 'work-final');
  return { version: 2, decisions: trace.transitions.length, workEvents: workTrace.transitions.length,
    verdict: 'actual JS work normalizer/reducer replay only; not Lean or acquisition completeness' };
}

if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const directory = resolve(process.argv[2]);
  const parse = async name => JSON.parse(await readFile(join(directory, name)));
  console.log(JSON.stringify(checkObservedTrace(await parse('transitions.json'), await parse('work-transitions.json'))));
}
