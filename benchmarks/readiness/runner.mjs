import { mkdir, readFile, writeFile } from 'node:fs/promises';
import { join, resolve, dirname } from 'node:path';
import { fileURLToPath } from 'node:url';
import { createHash } from 'node:crypto';
import { execFileSync } from 'node:child_process';
import { cpus, loadavg, release } from 'node:os';
import { CDP, ownedBrowser, now, sleep } from './cdp.mjs';
import { collectorSource, snapshotCommon, LIMITS } from './collector.mjs';
import { initial, step, POLICY } from './reducer.mjs';
import { CASES, fixtureServer } from './fixtures.mjs';
import { expression, judge, fixtureTask } from './oracle.mjs';
import { initialWork, normalizeWork, reduceWork, workSnapshot, sameWork, animationSource } from './work-ledger.mjs';
import { initialObservedWork, stepObservedWork } from './work-reducer.mjs';

const ROOT = dirname(fileURLToPath(import.meta.url));
const METHODS = ['dcl', 'load', 'http-idle0-500ms', 'survey', 'snapshot', 'work-survey'];
const equal = (a, b) => JSON.stringify(a) === JSON.stringify(b);
const digest = data => createHash('sha256').update(data).digest('hex');
const save = (path, value) => writeFile(path, JSON.stringify(value, null, 2) + '\n');

export class NavigationEvents {
  constructor(frame, observedWork = false) {
    this.frame = frame;
    this.epoch = 0;
    this.route = 0;
    this.loader = null;
    this.commit = null;
    this.lifecycle = [];
    this.requests = new Map();
    this.idleSince = null;
    this.gap = null;
    this.work = observedWork ? initialWork(frame) : null;
    this.workTransitions = [];
  }
  workEvent(event, received) {
    if (!this.work || !event) return;
    const before = this.work;
    this.work = reduceWork(before, event, received);
    this.workTransitions.push({ version: 2, event, received, before, state: this.work });
  }
  receive(message, received) {
    this.workEvent(normalizeWork(message), received - (this.workOrigin || 0));
    const p = message.params || {};
    if (message.method === 'Page.frameNavigated' && !p.frame.parentId) {
      this.frame = p.frame.id;
      this.loader = p.frame.loaderId;
      this.epoch++;
      this.route = 0;
      this.commit = received;
      this.idleSince = this.requests.size ? null : received;
    }
    if (message.method === 'Page.navigatedWithinDocument' && p.frameId === this.frame) this.route++;
    if (message.method === 'Page.frameAttached' ||
        message.method === 'Target.attachedToTarget') this.gap = 'child-target-or-frame-unimplemented';
    if (message.method === 'Page.lifecycleEvent') this.lifecycle.push({ ...p, received });
    if (!this.work && message.method === 'Network.requestWillBeSent' && /^https?:/.test(p.request.url)) {
      this.requests.set(p.requestId, { frame: p.frameId, loader: p.loaderId });
      this.idleSince = null;
    }
    if (!this.work && ['Network.loadingFinished', 'Network.loadingFailed'].includes(message.method)) {
      this.requests.delete(p.requestId);
      if (!this.requests.size && this.commit !== null) this.idleSince = received;
    }
  }
  key() { return `connection-1/${this.frame}/${this.epoch}/${this.route}`; }
  signal(method, expectedLoader, time) {
    if (!expectedLoader || expectedLoader !== this.loader || this.commit === null) return null;
    if (method === 'http-idle0-500ms') {
      return this.idleSince !== null && time - this.idleSince >= 500_000
        ? this.idleSince + 500_000 : null;
    }
    const name = method === 'dcl' ? 'DOMContentLoaded' : 'load';
    return this.lifecycle.find(event => event.frameId === this.frame &&
      event.loaderId === expectedLoader && event.name === name)?.received ?? null;
  }
}

function snapshotNativeCheck(snapshot, full) {
  const nodes = snapshot.documents[0].nodes, strings = snapshot.strings;
  const native = new Map(full.native.map(([index, properties]) => [index, properties]));
  for (const [field, property] of [['inputValue', 'value'], ['textValue', 'value']]) {
    const rare = nodes[field];
    for (let k = 0; k < (rare?.index?.length ?? 0); k++) {
      // The native survey records element state only; a text node has no entry,
      // so equality is not claimed for it rather than counted as a mismatch.
      if (!native.has(rare.index[k])) continue;
      const value = rare.value[k] === -1 ? '' : strings[rare.value[k]];
      if (native.get(rare.index[k])[property] !== value) {
        return { ok: false, field, index: rare.index[k], expected: value,
          actual: native.get(rare.index[k])[property] };
      }
    }
  }
  for (const [field, property] of [['inputChecked', 'checked'], ['optionSelected', 'selected']]) {
    const indexes = new Set(nodes[field]?.index ?? []);
    for (const [index, properties] of native) {
      if (typeof properties[property] === 'boolean' && properties[property] !== indexes.has(index)) {
        return { ok: false, field, index, expected: indexes.has(index), actual: properties[property] };
      }
    }
  }
  return { ok: true };
}

export async function trial(cdp, method, url, task, directory, config) {
  const observedWork = method === 'work-survey';
  const semanticSurvey = method === 'survey' || observedWork;
  const initialize = observedWork ? initialObservedWork : initial;
  const withAx = process.env.READINESS_AX === '1';
  const returnOnStable = process.env.READINESS_RETURN === 'stable';
  // Reserves scale with the configured gate so short fixture budgets are not
  // blocked by a constant meant for a multi-second live gate.
  const total = config.deadlineMs * 1000;
  const captureReserve = Math.min(1_500_000, Math.floor(total * 0.25));
  const sampleReserve = Math.min(700_000, Math.floor(total * 0.15));
  const snapshotReserve = Math.min(1_200_000, Math.floor(total * 0.30));
  let browserContextId;
  let session, oracleSession, events, t0, deadline, decision;
  const traces = [], samples = [], costs = [], artifacts = [];
  let captures = 0;
  let reducer, sequence = 0, context, contextEpoch, material = 0, previousMaterial;
  const call = (name, params = {}, sid = session, end = deadline) => cdp.call(name, params, sid, end);
  const receive = message => {
    if (message.sessionId === session) events.receive(message, now());
  };
  const reduced = input => {
    const before = reducer, result = (observedWork ? stepObservedWork : step)(reducer, input);
    traces.push({ version: observedWork ? 2 : 1, index: traces.length, input, before, ...result });
    reducer = result.state;
    return result.decision;
  };
  const evaluate = async (source, sid = session, contextId = undefined) => {
    const result = await call('Runtime.evaluate', {
      expression: source, returnByValue: true, contextId, awaitPromise: false,
      timeout: Math.max(1, Math.min(1000, (deadline - now()) / 1000)),
    }, sid);
    if (result.exceptionDetails || !('value' in result.result)) throw new Error('evaluation-unavailable');
    return result.result.value;
  };
  const setupContext = async () => {
    if (context && contextEpoch === events.epoch) return;
    const result = await call('Page.createIsolatedWorld', {
      frameId: events.frame, worldName: 'readiness-prototype', grantUniveralAccess: false,
    });
    context = result.executionContextId;
    contextEpoch = events.epoch;
    await evaluate(collectorSource(semanticSurvey), session, context);
    if (observedWork) await evaluate(animationSource, session, context);
  };
  const scan = async full => {
    await setupContext();
    const data = await evaluate(`globalThis.__readiness.scan(${full})`, session, context);
    if (observedWork) {
      const animation = await evaluate('globalThis.__readinessWorkAnimations()', session, context);
      events.workEvent({ kind: 'animations', ...animation }, now() - t0);
    }
    return data;
  };
  const capture = async () => {
    const start = now(), key = events.key();
    const pre = await scan(true);
    const snapshot = await call('DOMSnapshot.captureSnapshot', {
      computedStyles: ['display', 'visibility', 'content-visibility'],
      includeDOMRects: false, includePaintOrder: false,
    });
    // AX is not used by the readiness decision. Collecting it here is the
    // dominant capture cost on large pages, so it is opt-in and recorded.
    const ax = withAx && deadline - now() > 250_000
      ? await call('Accessibility.getFullAXTree') : null;
    // One full traversal supplies the projection and live native state; the
    // closing scan is cheap and only proves nothing changed during capture.
    const post = await scan(false);
    const end = now();
    const common = snapshotCommon(snapshot);
    const checks = {
      noGap: !pre.gap && !post.gap,
      keyStable: key === events.key(),
      material: pre.material === post.material,
      activity: pre.activity === post.activity,
      generation: pre.generation === post.generation,
      native: snapshotNativeCheck(snapshot, pre).ok,
    };
    // DOMSnapshot node indices are not guaranteed to align with the survey's
    // light-tree indices (open shadow roots, text nodes), so index-based native
    // equality is advisory evidence, not a settlement gate. Proven by an
    // optionSelected disagreement on a single-select page.
    const correspondence = checks.noGap && checks.keyStable && checks.material &&
      checks.activity && checks.generation;
    const artifact = { start: start - t0, end: end - t0, key, pre, post, snapshot, ax,
      axCollected: ax !== null, correspondence, checks,
      nativeMismatch: snapshotNativeCheck(snapshot, pre) };
    // Defer the artifact write: a multi-megabyte snapshot write inside the
    // capture interval otherwise widens the closing-fence gap.
    artifacts.push({ name: `capture-attempt-${++captures}.json`, artifact });
    costs.push({ kind: 'capture', start: start - t0, end: end - t0,
      nodes: common.length, ax: ax !== null, correspondence });
    return { start, end, key, pre, post, common, artifact, correspondence };
  };
  const sample = async () => {
    const start = now(), key = events.key();
    if (deadline - now() < sampleReserve) {
      const end = now();
      costs.push({ kind: 'sample', start: start - t0, end: end - t0, gap: 'capture-budget' });
      return { input: { kind: 'reset', now: end - t0, reason: 'sample-budget' },
        data: { gap: 'sample-budget' }, cap: null };
    }
    const workBefore = observedWork ? workSnapshot(events.work) : null;
    const tree = await call('Page.getFrameTree');
    let data, cap;
    if (tree.frameTree.childFrames?.length || events.gap) {
      data = { gap: events.gap || 'frames-unimplemented' };
    } else if (method === 'snapshot') {
      if (deadline - now() < snapshotReserve) {
        data = { gap: 'capture-budget' };
        const end = now();
        costs.push({ kind: 'sample', start: start - t0, end: end - t0, gap: data.gap });
        return { input: { kind: 'reset', now: end - t0, reason: 'capture-budget' }, data, cap: null };
      }
      cap = await capture();
      const exact = JSON.stringify(cap.common);
      if (previousMaterial !== exact) { material++; previousMaterial = exact; }
      data = { ...cap.post, material, activity: 0 };
    } else data = await scan(false);
    const end = now();
    let input = {
      kind: 'sample', now: end - t0, seq: ++sequence, start: start - t0, end: end - t0,
      key, generation: method === 'snapshot' ? `snapshot/${events.epoch}` : data.generation,
      activity: data.activity, material: data.material, busy: data.busy,
      coverage: !data.gap && key === events.key() ? 'complete' : 'unavailable',
      ...(observedWork ? { work: workSnapshot(events.work),
        workChangedDuringAcquisition: !sameWork(workBefore, workSnapshot(events.work)) } : {}),
    };
    if (key !== events.key()) input = { kind: 'reset', now: end - t0, reason: 'ambiguous-route-acquisition' };
    else if (cap && !cap.correspondence && !data.gap) {
      input = { kind: 'reset', now: end - t0, reason: 'capture-correspondence-race' };
    }
    costs.push({ kind: 'sample', start: start - t0, end: end - t0,
      scanMs: data.scanMs, nodes: data.nodes, gap: data.gap });
    return { input, data, cap };
  };
  const outcome = async label => {
    const start = now();
    const page = await evaluate(expression(task.fields), oracleSession);
    const result = { label, start: start - t0, end: now() - t0, page, correct: judge(task, page) };
    samples.push(result);
    return result;
  };
  let result;
  const statsBefore = { ...cdp.stats };
  try {
    ({ browserContextId } = await cdp.call('Target.createBrowserContext'));
    const { targetId } = await cdp.call('Target.createTarget', { url: 'about:blank', browserContextId });
    session = (await cdp.call('Target.attachToTarget', { targetId, flatten: true })).sessionId;
    oracleSession = (await cdp.call('Target.attachToTarget', { targetId, flatten: true })).sessionId;
    deadline = now() + 5_000_000;
    await call('Page.enable');
    await call('Runtime.enable');
    await call('Network.enable');
    await call('Network.setCacheDisabled', { cacheDisabled: true });
    await call('Network.setBypassServiceWorker', { bypass: true });
    await call('Page.setLifecycleEventsEnabled', { enabled: true });
    if (observedWork) await call('Animation.enable');
    if (observedWork) await call('Target.setAutoAttach', {
      autoAttach: true, waitForDebuggerOnStart: false, flatten: true,
    });
    await call('Emulation.setDeviceMetricsOverride', {
      width: 1280, height: 900, deviceScaleFactor: 1, mobile: false,
    });
    await call('Page.bringToFront');
    const tree = await call('Page.getFrameTree');
    events = new NavigationEvents(tree.frameTree.frame.id, observedWork);
    cdp.listeners.add(receive);
    t0 = now();
    events.workOrigin = t0;
    deadline = t0 + config.deadlineMs * 1000;
    reducer = initialize(config.deadlineMs * 1000);
    const navigation = await call('Page.navigate', { url });
    const navigationResponse = now() - t0;
    if (navigation.errorText) throw new Error(`navigation-error/${navigation.errorText}`);
    const loader = navigation.loaderId;
    let chosenCapture, signal;
    while (now() < deadline) {
      if (cdp.failure) throw new Error(cdp.failure);
      if (deadline - now() < 100_000) {
        if (observedWork && events.commit !== null) {
          try { chosenCapture = await capture(); } catch (error) {
            costs.push({ kind: 'deadline-capture-failed', error: String(error), end: now() - t0 });
          }
          decision = { outcome: reducer.materialStability && events.work &&
            workSnapshot(events.work).outstanding.length ? 'stable-but-pending' : 'unresolved',
          reason: 'capture-reserve', work: workSnapshot(events.work), applicationReadiness: 'unknown' };
          break;
        }
        await sleep(Math.ceil((deadline - now()) / 1000));
        break;
      }
      if (events.commit !== null && events.loader === loader) {
        if (events.gap) {
          decision = reduced({ kind: 'loss', now: now() - t0, reason: events.gap });
          break;
        }
        if (semanticSurvey || method === 'snapshot') {
          const current = await sample();
          decision = reduced(current.input);
          if (decision.outcome === 'unavailable') break;
          // Fast honest mode: the content is stable and the still-open work is
          // attached, so return now instead of blocking for completion.
          if (returnOnStable && decision.outcome === 'stable-but-pending') {
            if (deadline - now() >= captureReserve) {
              try { chosenCapture = await capture(); } catch { chosenCapture = null; }
            }
            signal = now() - t0;
            break;
          }
          if (decision.outcome === 'candidate') {
            const candidateWork = observedWork ? workSnapshot(events.work) : null;
            // A capture that cannot finish inside the gate deadline is a
            // nonpositive budget outcome, not a transport failure.
            if (deadline - now() < captureReserve) {
              decision = { outcome: 'unresolved', reason: 'capture-budget',
                applicationReadiness: 'unknown' };
              break;
            }
            const cap = await capture();
            const closingStart = now();
            const closing = await scan(false);
            const closingEnd = now();
            const preMatches = current.input.material === closing.material &&
              current.input.activity === (method === 'snapshot' ? 0 : closing.activity);
            const matches = semanticSurvey
              ? preMatches && current.input.material === cap.pre.material &&
                current.input.activity === cap.pre.activity &&
                current.input.generation === cap.pre.generation
              : equal(previousMaterial, JSON.stringify(cap.common)) &&
                closing.material === cap.post.material && closing.generation === cap.post.generation;
            decision = reduced({
              kind: 'fence', now: closingEnd - t0, start: closingStart - t0, end: closingEnd - t0,
              captureStart: cap.start - t0, captureEnd: cap.end - t0,
               key: events.key(), generation: semanticSurvey ? closing.generation : current.input.generation,
               material: semanticSurvey ? closing.material : current.input.material,
               activity: semanticSurvey ? closing.activity : 0,
               ...(observedWork ? { work: workSnapshot(events.work),
                 workChangedDuringAcquisition: !sameWork(candidateWork, workSnapshot(events.work)) } : {}),
              coverage: !closing.gap && !events.gap ? 'complete' : 'unavailable',
              busy: closing.busy, matchesCapture: matches && cap.correspondence &&
                cap.key === current.input.key,
            });
            if (decision.outcome === 'settled') {
              chosenCapture = cap;
              signal = closingEnd - t0;
              break;
            }
            // Fast honest mode: return the stable observation now, with the
            // still-open work debt attached, instead of blocking for completion.
            if (returnOnStable && decision.outcome === 'stable-but-pending') {
              chosenCapture = cap;
              signal = closingEnd - t0;
              break;
            }
          }
        } else {
          const at = events.signal(method, loader, now());
          if (at !== null) {
            signal = at - t0;
            if (deadline - now() < captureReserve) {
              decision = { outcome: 'unresolved', reason: 'capture-budget' };
              break;
            }
            chosenCapture = await capture();
            decision = chosenCapture.correspondence
              ? { outcome: 'signalled', reason: method }
              : { outcome: 'unavailable', reason: chosenCapture.pre.gap ||
                chosenCapture.post.gap || 'capture-correspondence-race' };
            break;
          }
        }
      }
      await sleep(Math.min(50, Math.max(0, (deadline - now()) / 1000)));
    }
    if (!decision || !['settled', 'signalled', 'unavailable', 'stable-but-pending', 'unresolved'].includes(decision.outcome)) {
      decision = reduced({ kind: 'tick', now: Math.max(config.deadlineMs * 1000, now() - t0) });
    }
    const hardStop = t0 + (config.deadlineMs + config.auditMs) * 1000;
    deadline = hardStop;
    const immediate = await outcome('consumer');
    const consumerEnd = immediate.end;
    await sleep(Math.max(0, Math.min(config.auditMs,
      (hardStop - now()) / 1000 - 100)));
    const audit = await outcome('audit');
    const positive = ['settled', 'signalled'].includes(decision.outcome);
    result = {
      method, task: task.id, decision, signal, consumerEnd,
      navigationResponse, commit: events.commit === null ? null : events.commit - t0,
      classification: positive ? (immediate.correct ? (audit.correct ? 'capture-unverified' : 'unstable-ready') : 'false-ready')
        : decision.outcome,
      immediateCorrect: immediate.correct, auditCorrect: audit.correct,
      liveAtConsumptionCorrect: immediate.correct,
      captureCorrect: null,
      ...(observedWork ? { workEvidence: workSnapshot(events.work),
        materialStability: reducer.materialStability, applicationReadiness: 'unknown',
        settlingClaim: 'observed main-document work only; not application completeness' } : {}),
      captureVerification: 'unverified; live oracle reads do not validate retained DOMSnapshot task facts',
      stableHorizonVerified: false,
      stabilityEvidence: 'two live endpoint samples only; no continuous horizon verification',
      auditMs: (audit.end - immediate.end) / 1000,
      auditComplete: audit.end - immediate.end >= config.auditMs * 1000,
      evidenceKind: semanticSurvey ? 'guarded-sampled'
        : method === 'snapshot' ? 'capture-sampled-only' : 'lifecycle-or-http-baseline',
      scope: 'main-document light-tree semantic fields; no child frames or shadow coverage',
      exclusion: ['closed roots are undetectable and excluded', 'canvas/pixels/media',
        'CSS-generated content and AX-only semantics',
        'handler readiness', 'continuous native-property history', 'future work',
        'atomic DOM/AX/native capture'],
    };
    if (chosenCapture) await save(join(directory, 'capture.json'), chosenCapture.artifact);
  } catch (error) {
    const coverage = String(error).includes('coverage-unavailable/');
    if (coverage && reducer) reduced({ kind: 'loss', now: now() - t0, reason: String(error) });
    result = { method, task: task.id, classification: coverage ? 'unavailable' : 'collector-invalid', error: String(error),
      elapsed: t0 ? now() - t0 : null, captureCorrect: null, stableHorizonVerified: false };
  } finally {
    cdp.listeners.delete(receive);
    for (const { name, artifact } of artifacts) {
      await save(join(directory, name), artifact);
    }
    await save(join(directory, 'transitions.json'), { version: observedWork ? 2 : 1, init: reducer
      ? initialize(config.deadlineMs * 1000) : null, transitions: traces, final: reducer ?? null });
    if (observedWork) await save(join(directory, 'work-transitions.json'), {
      version: 2, transitions: events?.workTransitions ?? [], final: events?.work ?? null });
    await save(join(directory, 'outcomes.json'), samples);
    await save(join(directory, 'costs.json'), costs);
    if (!cdp.failure && browserContextId) await cdp.call('Target.disposeBrowserContext', { browserContextId });
  }
  result.transport = Object.fromEntries(Object.keys(statsBefore).map(
    key => [key, cdp.stats[key] - statsBefore[key]]));
  await save(join(directory, 'result.json'), result);
  return result;
}

async function main() {
  const [mode = 'help', ...args] = process.argv.slice(2);
  if (mode === 'help') {
    console.log('node benchmarks/readiness/runner.mjs smoke --out NEW_DIR [--method all|survey|snapshot|dcl|load|http-idle0-500ms] [--cases stable,busy,...]\nnode benchmarks/readiness/runner.mjs preflight --out NEW_DIR [--tasks LF1,LF2,...]');
    return;
  }
  const options = {};
  for (let i = 0; i < args.length; i += 2) {
    if (!args[i].startsWith('--') || args[i + 1] === undefined) throw new Error('expected --key value');
    options[args[i].slice(2)] = args[i + 1];
  }
  if (Object.keys(options).some(key => !['out', 'method', 'cases', 'tasks'].includes(key))) throw new Error('unknown option');
  if (!['smoke', 'preflight'].includes(mode) || !options.out) throw new Error('mode and --out required');
  const out = resolve(options.out);
  await mkdir(out, { recursive: false });
  const raw = join(out, 'raw'), curated = join(out, 'curated');
  await mkdir(raw);
  await mkdir(curated);
  let server, browser, cdp;
  const wire = [];
  try {
    browser = await ownedBrowser(raw);
    cdp = new CDP(browser.socket, entry => wire.push(entry));
    const version = await cdp.call('Browser.getVersion');
    const sources = {};
    for (const name of ['runner.mjs', 'collector.mjs', 'reducer.mjs', 'cdp.mjs', 'oracle.mjs', 'fixtures.mjs',
      'work-ledger.mjs', 'work-reducer.mjs']) {
      sources[name] = digest(await readFile(join(ROOT, name)));
    }
    await save(join(out, 'manifest.json'), {
      version: 1, mode, options, commit: execFileSync('git', ['rev-parse', 'HEAD'], { encoding: 'utf8' }).trim(),
      dirty: !!execFileSync('git', ['status', '--porcelain'], { encoding: 'utf8' }).trim(),
      sources, browser: version, binary: browser.binary, browserPid: browser.pid,
      node: process.version, os: release(), cores: cpus().length, loadavg: loadavg(),
      viewport: [1280, 900], policy: POLICY, limits: LIMITS,
      clocks: 'host monotonic integer microseconds; CDP timestamps retained, not subtracted',
      reset: 'owned warm Chromium, fresh incognito context each trial, cache disabled, service worker bypass',
      observerEffects: 'Only survey installs MutationObserver. Snapshot and final captures run supplemental native/hidden surveys. Oracle reads at consumer and horizon, not continuous t-star estimation. AX enabled equally at each capture. Headless foreground.',
      unimplemented: ['clock calibration', 'CPU/RSS profiling', 'screenshots', 'recursive frame/OOPIF collection',
        'open shadow collection', 'Rust capture integration', 'Lean verification', 'full live measurement matrix'],
    });
    const rows = [];
    if (mode === 'smoke') {
      server = await fixtureServer();
      const methods = options.method && options.method !== 'all' ? [options.method] : METHODS;
      const cases = (options.cases || 'stable').split(',');
      if (methods.some(method => !METHODS.includes(method)) || cases.some(name => !(name in CASES))) throw new Error('unknown method/case');
      for (const name of cases) for (const method of methods) {
        const directory = join(raw, `${name}-${method}`);
        await mkdir(directory);
        const row = await trial(cdp, method, `${server.origin}/${name}`, fixtureTask(server.origin, name),
          directory, { deadlineMs: 2000, auditMs: 1400 });
        rows.push(row);
        console.log(JSON.stringify({ case: name, method, classification: row.classification, error: row.error }));
      }
    } else {
      const manifest = JSON.parse(await readFile(join(ROOT, 'live-manifest.json')));
      const suite = JSON.parse(await readFile(resolve(ROOT, manifest.source_manifest)));
      const ids = (options.tasks || manifest.tasks.join(',')).split(',');
      if (ids.some(id => !manifest.tasks.includes(id))) throw new Error('unknown live task');
      const summary = await admit(cdp, suite.tasks.filter(task => ids.includes(task.id)), out);
      if (summary.failed) process.exitCode = 1;
      return;
    }
    await save(join(curated, 'summary.json'), {
      verdict: 'inconclusive; functional prototype only, no speed or live-reliability claim',
      rows: rows.map(({ decision, ...row }) => ({ ...row, outcome: decision?.outcome })),
    });
  } finally {
    if (cdp) cdp.poison('owned-shutdown');
    if (browser) await browser.cleanup();
    if (server) await server.close();
    const text = wire.map(value => JSON.stringify(value)).join('\n') + '\n';
    await writeFile(join(raw, 'wire.jsonl'), text);
    await save(join(out, 'raw-sha256.json'), { 'wire.jsonl': digest(text) });
  }
}

export async function admit(cdp, tasks, out) {
  const summary = {
    verdict: 'inconclusive; source admission only, no speed or live-reliability claim',
    rows: [], failed: false, aborted: null,
  };
  await mkdir(join(out, 'raw'), { recursive: true });
  await mkdir(join(out, 'curated'), { recursive: true });
  const persist = () => save(join(out, 'curated/summary.json'), summary);
  await persist();
  tasks: for (const task of tasks) {
    for (let attempt = 0; attempt < 2; attempt++) {
      const directory = join(out, 'raw', `${task.id}-admission-${attempt}`);
      await mkdir(directory);
      const row = { ...await preflight(cdp, task, directory), attempt };
      summary.rows.push(row);
      summary.failed ||= !row.admitted || !!cdp.failure;
      summary.aborted = cdp.failure ?? null;
      await persist();
      console.log(JSON.stringify(row));
      if (cdp.failure) break tasks;
    }
  }
  return summary;
}

export async function preflight(cdp, task, directory) {
  const deadline = now() + 30_000_000;
  const observations = [];
  let result, browserContextId;
  const invalid = error => ({
    task: task.id, admitted: false,
    classification: cdp.failure ? 'transport-invalid' : 'collector-invalid', reason: String(error),
  });
  try {
    ({ browserContextId } = await cdp.call('Target.createBrowserContext', {}, undefined, deadline));
    const { targetId } = await cdp.call('Target.createTarget', { browserContextId, url: 'about:blank' }, undefined, deadline);
    const { sessionId } = await cdp.call('Target.attachToTarget', { targetId, flatten: true }, undefined, deadline);
    const navigation = await cdp.call('Page.navigate', { url: task.source }, sessionId, deadline);
    if (navigation.errorText) result = { task: task.id, admitted: false,
      classification: 'source-invalid', reason: 'navigation-error/' + navigation.errorText };
    while (!result && deadline - now() > 100_000) {
      const response = await cdp.call('Runtime.evaluate', {
        expression: expression(task.fields), returnByValue: true,
        timeout: Math.max(1, Math.min(1000, (deadline - now()) / 1000 - 50)),
      }, sessionId, deadline);
      if (response.exceptionDetails || !response.result || !('value' in response.result)) {
        observations.push({ received: now(), exception: response.exceptionDetails ?? 'missing-value' });
        throw new Error('oracle-evaluation-unavailable');
      }
      const page = response.result.value;
      observations.push({ received: now(), page });
      if (judge(task, page)) {
        result = { task: task.id, admitted: true, classification: 'admitted' };
        break;
      }
      await sleep(Math.min(100, Math.max(0, (deadline - now()) / 1000 - 100)));
    }
    result ??= { task: task.id, admitted: false, classification: 'source-invalid',
      reason: 'missing-or-incorrect-outcome' };
  } catch (error) {
    result = invalid(error);
  } finally {
    await save(join(directory, 'outcomes.json'), observations);
    if (!cdp.failure && browserContextId) {
      try {
        await cdp.call('Target.disposeBrowserContext', { browserContextId });
      } catch (error) {
        result = { ...invalid(error), priorResult: result };
      }
    }
  }
  await save(join(directory, 'result.json'), result);
  return result;
}

if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  main().catch(error => { console.error(error); process.exitCode = 1; });
}
