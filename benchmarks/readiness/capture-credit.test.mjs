import test from 'node:test';
import assert from 'node:assert/strict';
import { mkdtemp, readFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { trial } from './runner.mjs';

test('a pending retained capture cannot earn correct-ready from later correct live reads', async () => {
  for (const auditMs of [0, 100]) {
    const directory = await mkdtemp(join(tmpdir(), 'browser-state-readiness-capture-credit-'));
    const common = [[-1, 9, '#document', '', []], [0, 1, 'P', '', []],
      [1, 3, '#text', 'pending', []]];
    const full = { generation: 'gen', activity: 0, material: 1, busy: false, gap: null,
      nodes: 3, bytes: 100, scanMs: 0, url: 'https://example.test/page', common, native: [] };
    const snapshot = { strings: ['#document', 'P', '#text', 'pending'], documents: [{
      nodes: { nodeType: [9, 1, 3], nodeName: [0, 1, 2], parentIndex: [-1, 0, 1],
        nodeValue: [-1, -1, 3], attributes: [[], [], []] },
    }] };
    let attachments = 0, oracleReads = 0;
    const cdp = {
      listeners: new Set(), stats: { commands: 0 },
      async call(method, params) {
        this.stats.commands++;
        if (method === 'Target.createBrowserContext') return { browserContextId: 'owned' };
        if (method === 'Target.createTarget') return { targetId: 'target' };
        if (method === 'Target.attachToTarget') return { sessionId: `session-${++attachments}` };
        if (method === 'Page.getFrameTree') return { frameTree: { frame: { id: 'main' } } };
        if (method === 'Page.createIsolatedWorld') return { executionContextId: 1 };
        if (method === 'Page.navigate') {
          for (const receive of this.listeners) receive({
            sessionId: 'session-1', method: 'Page.frameNavigated',
            params: { frame: { id: 'main', loaderId: 'loader' } },
          });
          return { loaderId: 'loader' };
        }
        if (method === 'DOMSnapshot.captureSnapshot') return snapshot;
        if (method === 'Accessibility.getFullAXTree') return { nodes: [] };
        if (method === 'Runtime.evaluate') {
          if (params.expression.includes('const fields =') && ++oracleReads === 1 && auditMs) {
            await new Promise(resolve => setTimeout(resolve, 800));
          }
          const value = params.expression.startsWith('globalThis.__readiness.scan(') ? full
            : params.expression.includes('const fields =') ? {
              location: full.url, bodyPresent: true, values: { answer: 'correct' },
            } : {};
          return { result: { value } };
        }
        return {};
      },
    };
    const task = { id: 'captured-pending-live-correct', source: full.url,
      fields: { answer: { selector: 'p', pattern: '^(correct)$' } }, expected: { answer: 'correct' } };
    const row = await trial(cdp, 'survey', task.source, task, directory, { deadlineMs: 1000, auditMs });
    const capture = JSON.parse(await readFile(join(directory, 'capture.json'), 'utf8'));
    console.log(JSON.stringify({ artifact: directory, classification: row.classification,
      capturedAnswer: capture.post.common[2][3], liveCorrect: row.immediateCorrect,
      auditComplete: row.auditComplete }));
    assert.equal(capture.post.common[2][3], 'pending');
    assert.equal(row.decision.outcome, 'settled');
    assert.equal(row.immediateCorrect, true);
    assert.equal(row.auditCorrect, true);
    assert.notEqual(row.classification, 'correct-ready');
    assert.equal(row.captureCorrect, null);
    assert.equal(row.stableHorizonVerified, false);
    assert.equal(row.auditComplete, row.auditMs >= auditMs);
  }
});
