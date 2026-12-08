import { createServer } from 'node:http';

const shell = (body, script = '') => `<!doctype html><meta charset="utf-8"><title>Observed work fixture</title>${body}<script>${script}</script>`;
const pending = '<p id="answer">Loading data</p>';
const useful = '<p id="answer">correct</p>';
export const WORK_CASES = Object.freeze({
  'pending-fetch': shell(pending, `fetch('/data').then(r=>r.text()).then(text=>document.querySelector('#answer').textContent=text)`),
  'async-hydration': shell(pending + '<button id="control" disabled>Continue</button><script async src="/hydrate.js"></script>'),
  'useful-long-poll': shell(useful, `fetch('/poll').then(r=>r.text())`),
  'useful-eventsource': shell(useful, `new EventSource('/events')`),
  'needed-eventsource': shell(pending, `new EventSource('/needed-events').onmessage=e=>document.querySelector('#answer').textContent=e.data`),
  'slow-image': shell(useful + '<img src="/slow.png" alt="slow image">'),
  'needed-image': shell(pending + '<img src="/slow.png" alt="slow image" onload="document.querySelector(\'#answer\').textContent=\'correct\'">'),
  'opacity-reveal': shell('<style>@keyframes reveal {from {opacity:0} to {opacity:1}} #answer {animation:reveal 1000ms steps(1,end) forwards}</style>' + useful),
  'decorative-transform': shell('<style>@keyframes spin {to {transform:rotate(360deg)}} i {display:inline-block;animation:spin 1s linear infinite}</style><i>Decoration</i>' + useful),
  'failed-fetch': shell(pending, `fetch('/failure').then(r=>r.text()).catch(()=>document.querySelector('#answer').textContent='error')`),
  'capture-request': shell(useful),
  'route-pending': shell(pending, `fetch('/data').then(r=>r.text()).then(t=>document.querySelector('#answer').textContent=t);setTimeout(()=>history.pushState({},'','#route'),150)`),
  'coverage-loss': shell(useful, `setTimeout(()=>{let f=document.createElement('iframe');f.srcdoc='<p>child</p>';document.body.append(f)},150)`),
  'future-timer': shell(pending, `setTimeout(()=>document.querySelector('#answer').textContent='correct',850)`),
});

export const WORK_SETTINGS = Object.freeze({
  quietUs: 200_000, maxGapUs: 250_000, cadenceMs: 50, deadlineMs: 2000,
  reserveUs: 100_000, auditMs: 100, delayedResponseMs: 850, imageMs: 3000,
  streamMs: 4000, viewport: [1280, 900], ledgerLimit: 8192,
});

export function workTask(origin, name) {
  const expected = name === 'failed-fetch' ? 'error' : 'correct';
  return { id: name, source: `${origin}/${name}`, fields: {
    answer: { selector: '#answer', pattern: `^(${expected})$` },
    ...(name === 'async-hydration' ? {
      control: { selector: '#control', pattern: '^(enabled)$' },
    } : {}),
  }, expected: { answer: expected, ...(name === 'async-hydration' ? { control: 'enabled' } : {}) } };
}

export async function workFixtureServer() {
  const timers = new Set(), sockets = new Set(), requests = [];
  const later = (ms, action) => {
    const timer = setTimeout(() => { timers.delete(timer); action(); }, ms);
    timers.add(timer);
  };
  const server = createServer((request, response) => {
    const path = new URL(request.url, 'http://localhost').pathname;
    requests.push({ path, received: Date.now() });
    response.setHeader('cache-control', 'no-store');
    if (path === '/data') {
      later(850, () => response.end('correct'));
    } else if (path === '/hydrate.js') {
      response.setHeader('content-type', 'text/javascript');
      later(850, () => response.end(`document.querySelector('#answer').textContent='correct';document.querySelector('#control').disabled=false;document.querySelector('#control').textContent='enabled'`));
    } else if (path === '/poll' || path.endsWith('events')) {
      response.setHeader('content-type', path === '/poll' ? 'text/plain' : 'text/event-stream');
      response.flushHeaders();
      if (path === '/needed-events') later(850, () => response.write('data: correct\n\n'));
      later(4000, () => response.end());
    } else if (path === '/slow.png') {
      response.setHeader('content-type', 'image/png');
      later(3000, () => response.end(Buffer.from('iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+jRZkAAAAASUVORK5CYII=', 'base64')));
    } else if (path === '/failure') {
      later(850, () => response.destroy());
    } else {
      const body = WORK_CASES[path.slice(1)];
      response.writeHead(body ? 200 : 404, { 'content-type': 'text/html' });
      response.end(body || 'not found');
    }
  });
  server.on('connection', socket => { sockets.add(socket); socket.on('close', () => sockets.delete(socket)); });
  await new Promise(resolve => server.listen(0, '127.0.0.1', resolve));
  return { origin: `http://127.0.0.1:${server.address().port}`, requests,
    close: async () => {
      for (const timer of timers) clearTimeout(timer);
      for (const socket of sockets) socket.destroy();
      await new Promise(resolve => server.close(resolve));
    } };
}
