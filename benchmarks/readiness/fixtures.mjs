import { createServer } from 'node:http';

const shell = (body, script = '') => `<!doctype html><meta charset="utf-8"><title>Readiness regression</title>${body}<script>${script}</script>`;
export const CASES = Object.freeze({
  stable: shell('<h1>Reference</h1><p id="answer">correct</p><button disabled>Unavailable permanently</button>'),
  busy: shell('<main aria-busy="true"><p id="answer">pending</p></main>',
    `setTimeout(() => { document.querySelector('#answer').textContent='correct'; document.querySelector('main').setAttribute('aria-busy','false'); }, 350)`),
  property: shell('<input id="answer" value="pending"><input id="check" type="checkbox"><select><option>first</option><option id="option">second</option></select>',
    `setTimeout(() => { document.querySelector('#answer').value='correct'; document.querySelector('#check').checked=true; document.querySelector('#option').selected=true; }, 150)`),
  hidden: shell('<style>@keyframes reveal { from { visibility:hidden } to { visibility:visible } } #answer { visibility:hidden; animation:reveal 150ms step-end forwards }</style><p id="answer">correct</p>'),
  animation: shell('<style>@keyframes spin { to { transform:rotate(360deg) } } .spin { animation:spin 1s linear infinite }</style><i class="spin">Decoration</i><p id="answer">correct</p>'),
  churn: shell('<p id="answer">pending</p>',
    `let n=0; setInterval(() => document.querySelector('p').textContent=String(++n), 30)`),
  late: shell('<p id="answer">pending</p>',
    `setTimeout(() => document.querySelector('p').textContent='correct', 1200)`),
  route: shell('<p id="answer">pending</p>',
    `setTimeout(() => { history.pushState({}, '', '?route=next'); document.querySelector('p').textContent='correct'; }, 150)`),
  unavailable: shell('<p id="answer">correct</p><iframe srcdoc="<p>child</p>"></iframe>'),
  shadow: shell('<p id="answer">correct</p><div id="host"></div>',
    `document.querySelector('#host').attachShadow({mode:'open'}).innerHTML='<p>shadow</p>'`),
  replacement: shell('<p id="answer">correct</p>',
    `setTimeout(() => { const p=document.querySelector('p'); p.replaceWith(p.cloneNode(true)); }, 150)`),
});

export async function fixtureServer() {
  const server = createServer((request, response) => {
    const name = new URL(request.url, 'http://localhost').pathname.slice(1);
    response.writeHead(name in CASES ? 200 : 404, { 'content-type': 'text/html', 'cache-control': 'no-store' });
    response.end(CASES[name] ?? 'missing fixture');
  });
  await new Promise(resolve => server.listen(0, '127.0.0.1', resolve));
  return { origin: `http://127.0.0.1:${server.address().port}`,
    close: () => new Promise(resolve => server.close(resolve)) };
}
