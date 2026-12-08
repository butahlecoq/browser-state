export const WORK_VERSION = 'observed-work-v2';
export const WORK_LIMIT = 8192;

export function initialWork(frame, connection = 'connection-1') {
  return { version: WORK_VERSION, connection, frame, loader: null, generation: 0,
    revision: 0, parser: 'pending', gap: null, armedBeforeNavigation: true,
    entries: {}, animations: [], discovery: false, observedThrough: 0 };
}

export function normalizeWork(message) {
  const p = message.params || {};
  switch (message.method) {
    case 'Page.frameNavigated':
      return p.frame.parentId ? { kind: 'gap', reason: 'child-frame' }
        : { kind: 'commit', frame: p.frame.id, loader: p.frame.loaderId };
    case 'Page.navigatedWithinDocument': return { kind: 'route', frame: p.frameId };
    case 'Page.frameAttached':
    case 'Page.frameDetached':
    case 'Target.attachedToTarget':
    case 'Target.detachedFromTarget': return { kind: 'gap', reason: 'target-or-frame-coverage' };
    case 'Page.lifecycleEvent':
      return p.name === 'DOMContentLoaded'
        ? { kind: 'parser', frame: p.frameId, loader: p.loaderId } : null;
    case 'Network.requestWillBeSent':
      return { kind: 'start', id: p.requestId, frame: p.frameId, loader: p.loaderId,
        resource: p.type || 'Unknown', redirect: !!p.redirectResponse };
    case 'Network.loadingFinished': return { kind: 'terminal', id: p.requestId, reason: 'finished' };
    case 'Network.loadingFailed': return { kind: 'terminal', id: p.requestId,
      reason: p.canceled ? 'canceled' : 'failed' };
    case 'Network.webSocketCreated':
    case 'Network.webTransportCreated':
      return { kind: 'channel', id: p.requestId || p.transportId, resource: message.method };
    case 'Network.webSocketClosed':
    case 'Network.webTransportClosed':
      return { kind: 'terminal', id: p.requestId || p.transportId, reason: 'channel-closed' };
    case 'Animation.animationStarted': return { kind: 'animation-discovery' };
    case 'Animation.animationCanceled': return { kind: 'animation-discovery' };
    default: return null;
  }
}

export function reduceWork(previous, event, received) {
  const state = structuredClone(previous);
  const gap = reason => { state.gap ||= reason; };
  if (!Number.isSafeInteger(received) || received < state.observedThrough) gap('work-clock-order');
  state.observedThrough = received;
  if (!event) return state;
  if (event.kind === 'animations' && !state.discovery && !event.gap &&
      JSON.stringify(event.active) === JSON.stringify(state.animations)) return state;
  if (state.revision === Number.MAX_SAFE_INTEGER) { gap('revision-overflow'); return state; }
  state.revision++;
  switch (event.kind) {
    case 'gap': gap(event.reason); break;
    case 'commit':
      if (!event.frame || !event.loader) { gap('ambiguous-document'); break; }
      if (state.generation === Number.MAX_SAFE_INTEGER) { gap('generation-overflow'); break; }
      if (state.loader && state.loader !== event.loader) {
        gap('replacement-document-coverage');
      }
      state.frame = event.frame;
      state.loader = event.loader;
      state.generation++;
      for (const entry of Object.values(state.entries)) {
        if (entry.frame !== state.frame || entry.loader !== state.loader) gap('ambiguous-owner');
      }
      break;
    case 'route':
      if (event.frame !== state.frame) gap('route-owner');
      break;
    case 'parser':
      if (event.frame === state.frame && event.loader === state.loader) state.parser = 'complete';
      else gap('parser-owner');
      break;
    case 'start': {
      if (![event.id, event.frame, event.loader, event.resource].every(v => typeof v === 'string' && v.length) ||
          typeof event.redirect !== 'boolean') { gap('missing-request-owner'); break; }
      if (state.loader && (event.frame !== state.frame || event.loader !== state.loader)) gap('request-owner');
      const old = Object.hasOwn(state.entries, event.id) ? state.entries[event.id] : null;
      if (!!old !== event.redirect) gap('invalid-redirect-or-duplicate');
      if (!old && Object.keys(state.entries).length >= WORK_LIMIT) { gap('ledger-cap'); break; }
      if (old?.hop === Number.MAX_SAFE_INTEGER) { gap('hop-overflow'); break; }
      Object.defineProperty(state.entries, event.id, { value: {
        id: event.id, frame: event.frame, loader: event.loader,
        resource: event.resource, hop: old ? old.hop + 1 : 0 },
      enumerable: true, configurable: true, writable: true });
      break;
    }
    case 'channel':
      if (typeof event.id !== 'string' || !event.id || Object.hasOwn(state.entries, event.id)) { gap('ambiguous-channel'); break; }
      if (Object.keys(state.entries).length >= WORK_LIMIT) { gap('ledger-cap'); break; }
      state.entries[event.id] = { id: event.id, frame: null, loader: null,
        resource: event.resource, hop: 0 };
      gap('channel-owner-unavailable');
      break;
    case 'terminal':
      if (typeof event.id !== 'string' || !Object.hasOwn(state.entries, event.id)) gap('unknown-terminal');
      else delete state.entries[event.id];
      break;
    case 'animation-discovery': state.discovery = true; break;
    case 'animations':
      if (event.gap) gap(event.gap);
      state.animations = event.active;
      state.discovery = false;
      break;
    default: gap('unknown-work-event');
  }
  return state;
}

export function workSnapshot(state) {
  return { version: WORK_VERSION, connection: state.connection,
    owner: `${state.frame}/${state.loader}`, generation: state.generation,
    revision: state.revision, parser: state.parser,
    coverage: state.gap ? 'gap' : 'continuous', gap: state.gap,
    armedBeforeNavigation: state.armedBeforeNavigation, observedThrough: state.observedThrough,
    outstanding: [...Object.values(state.entries), ...state.animations.map(id => ({
      id, resource: 'visibility-animation',
    })), ...(state.discovery ? [{ id: 'animation-discovery', resource: 'unclassified-animation' }] : [])],
    futureWork: 'unknown' };
}

export function validWork(work) {
  return work?.version === WORK_VERSION && work.coverage === 'continuous' &&
    work.armedBeforeNavigation === true && work.parser === 'complete' &&
    typeof work.owner === 'string' && !work.owner.endsWith('/null') &&
    typeof work.connection === 'string' &&
    ['generation', 'revision', 'observedThrough'].every(k => Number.isSafeInteger(work[k]) && work[k] >= 0) &&
    Array.isArray(work.outstanding);
}

export const sameWork = (a, b) => validWork(a) && validWork(b) &&
  ['connection', 'owner', 'generation', 'revision'].every(k => a[k] === b[k]);

export const animationSource = `(() => {
  const ids = new WeakMap(); let sequence = 0;
  globalThis.__readinessWorkAnimations = () => {
    if (typeof document.getAnimations !== 'function') return {gap: 'native-animation-api-unavailable', active: []};
    const active = [];
    try {
      for (const animation of document.getAnimations()) {
        if (animation.playState === 'finished' || animation.playState === 'idle') continue;
        if (!animation.effect || typeof animation.effect.getKeyframes !== 'function') {
          return {gap: 'native-keyframes-unavailable', active: []};
        }
        const frames = animation.effect.getKeyframes();
        if (frames.some(frame => ['opacity', 'visibility', 'display', 'contentVisibility', 'content-visibility']
          .some(property => Object.hasOwn(frame, property)))) {
          if (!ids.has(animation)) ids.set(animation, 'animation-' + ++sequence);
          active.push(ids.get(animation));
        }
      }
      return {active: active.sort(), gap: null};
    } catch { return {gap: 'native-keyframes-unavailable', active: []}; }
  };
  return true;
})()`;
