import test from 'node:test';
import assert from 'node:assert/strict';
import { mkdtemp, readFile, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { CDP, ownedBrowser } from './cdp.mjs';
import { expression } from './oracle.mjs';

test('oracle extracts rendered text, including boxless roots, without hidden bait', async () => {
  const directory = await mkdtemp(join(tmpdir(), 'browser-state-readiness-oracle-regression-'));
  const browser = await ownedBrowser(directory);
  const cdp = new CDP(browser.socket);
  try {
    const { targetId } = await cdp.call('Target.createTarget', { url: 'about:blank' });
    const { sessionId } = await cdp.call('Target.attachToTarget', { targetId, flatten: true });
    const html = `<main style="display:contents">
      Visible <span style="display:contents">Retry-After</span>
      <p style="display:none">HIDDEN-BAIT</p>
      <p style="visibility:hidden">VISIBILITY-BAIT</p>
      <p style="opacity:0"><span>OPACITY-BAIT</span></p>
      <div style="content-visibility:hidden">CONTENT-BAIT</div>
      <template>TEMPLATE-BAIT</template>
      <script type="application/json">SCRIPT-BAIT</script>
      <input id="native" value="old">
      <section id="boxed"><span>Boxed</span><span style="opacity:0">BOXED-BAIT</span></section>
      <section id="selected">1 <a style="display:contents">Selected</a></section>
      <div style="opacity:0"><input id="hidden-native" value="native-bait"></div>
      <div style="display:none"><section id="hidden-root" style="display:contents">ROOT-BAIT</section></div>
    </main>`;
    await cdp.call('Runtime.evaluate', { expression: `document.open(); document.write(${JSON.stringify(html)}); document.close();
      document.querySelector('#native').value = 'native-value';
      globalThis.detached = document.createElement('p'); detached.textContent = 'DISCONNECTED-BAIT';
      const query = document.querySelectorAll.bind(document);
      document.querySelectorAll = selector => selector === '#detached' ? [detached] : query(selector);` }, sessionId);
    const fields = {
      visible: { selector: 'main', pattern: '(Retry-After)' },
      boxed: { selector: '#boxed', pattern: '^(Boxed)$' },
      native: { selector: '#native', attribute: 'value', pattern: '^(native-value)$' },
      selected: { selector: '#selected', pattern: '^(1)\\s', value_selector: 'a' },
      hiddenNative: { selector: '#hidden-native', attribute: 'value', pattern: '(native-bait)' },
      hiddenRoot: { selector: '#hidden-root', pattern: '(ROOT-BAIT)' },
    };
    for (const word of ['HIDDEN', 'VISIBILITY', 'OPACITY', 'CONTENT', 'TEMPLATE', 'SCRIPT', 'DISCONNECTED', 'BOXED']) {
      fields[word] = { selector: 'main', pattern: `(${word}-BAIT)` };
    }
    fields.DISCONNECTED.selector = '#detached';
    const response = await cdp.call('Runtime.evaluate', { expression: expression(fields), returnByValue: true }, sessionId);
    const values = response.result.value.values;
    await writeFile(join(directory, 'outcome.json'), JSON.stringify(response.result.value, null, 2));
    console.log(JSON.stringify({ artifact: directory, values }));
    assert.deepEqual(values, {
      visible: 'Retry-After', boxed: 'Boxed', native: 'native-value', selected: 'Selected',
      hiddenNative: null, hiddenRoot: null,
      HIDDEN: null, VISIBILITY: null, OPACITY: null, CONTENT: null, TEMPLATE: null,
      SCRIPT: null, DISCONNECTED: null, BOXED: null,
    });
    const suite = JSON.parse(await readFile(new URL('../tasks/live-feedback-v1.json', import.meta.url)));
    const specimens = [
      '<dt id="tomllib.load"><span>tomllib.</span><span>load</span>(fp)</dt><dt id="tomllib.loads">tomllib.loads(s)</dt><dt id="tomllib.TOMLDecodeError">tomllib.TOMLDecodeError</dt>',
      '<main style="display:contents"><h1>429 Too Many Requests</h1><p>Use <code>Retry-After</code>.</p></main>',
      '<a href="https://ftp.ensembl.org/pub/release-101/gff3/delphinapterus_leucas/Delphinapterus_leucas.ASM228892v3.101.gff3.gz">primary file</a>',
      '<table><tr><td><code>bit_and</code> (value)</td></tr><tr><td>bit_or (value)</td></tr><tr><td>bit_xor (value)</td></tr></table>',
      '<section id="method.push"><h4>fn push(&amp;mut self)</h4></section><section id="method.pop"><h4>fn pop(&amp;mut self)</h4></section><section id="method.len"><h4>fn len(&amp;self)</h4></section>',
      '<table class="wikitable"><tbody><tr><td>1</td><td><a>Mount Everest</a></td></tr><tr><td>2</td><td><a>K2</a></td></tr><tr><td>3</td><td><a>Kangchenjunga</a></td></tr></tbody></table>',
    ];
    for (const [index, task] of suite.tasks.entries()) {
      await cdp.call('Runtime.evaluate', { expression: `document.open(); document.write(${JSON.stringify(specimens[index])}); document.close();` }, sessionId);
      const actual = await cdp.call('Runtime.evaluate', { expression: expression(task.fields), returnByValue: true }, sessionId);
      console.log(JSON.stringify({ specimen: task.id, values: actual.result.value.values }));
      assert.deepEqual(actual.result.value.values, task.expected);
    }
  } finally {
    cdp.poison('owned-shutdown');
    await browser.cleanup();
  }
});
