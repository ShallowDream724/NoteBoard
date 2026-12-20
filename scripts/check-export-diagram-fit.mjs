/* global window */
import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
import { createRequire } from 'node:module';
import { build, preview } from 'vite';
import { getDocument } from 'pdfjs-dist/legacy/build/pdf.mjs';

const { chromium } = createRequire(import.meta.url)(process.env.PLAYWRIGHT_MODULE || 'playwright');
const outDir = '.tmp/export-diagram-fit-dist';
await build({ configFile: false, worker: { format: 'es' }, build: { outDir, emptyOutDir: true, rollupOptions: { input: 'test/browser/exportDiagramFit.html' } }, logLevel: 'error' });
const server = await preview({ configFile: false, build: { outDir }, preview: { host: '127.0.0.1', port: 0 }, logLevel: 'error' });
const browser = await chromium.launch({ channel: process.env.BROWSER_CHANNEL || 'msedge', headless: true });
try {
  const page = await browser.newPage();
  await page.goto(`http://127.0.0.1:${server.httpServer.address().port}/test/browser/exportDiagramFit.html`);
  await page.waitForFunction(() => window.exportDiagramFitQA);
  for (const [direction, count, spacer, landscape, warn, recommend] of [
    ['LR', 5, 1000, false, false, false],
    ['LR', 24, 0, false, true, true],
    ['LR', 24, 0, true, true, false],
    ['TD', 30, 930, false, true, false],
    ['TD', 30, 0, true, true, false],
  ]) {
    const labels = await page.evaluate(args => window.exportDiagramFitQA.render(...args), [direction, count, spacer]);
    const { report, fits } = await page.evaluate(landscape => window.exportDiagramFitQA.layout(landscape), landscape);
    assert(fits && !report.adjustable.length);
    assert.equal(report.issues.length, Number(warn));
    if (warn) {
      const [issue] = report.issues;
      assert.equal(issue.id, 'diagram-1');
      assert.equal(issue.blocking, false);
      assert.equal(issue.message.includes('改用横向'), recommend);
    }
    const data = await page.pdf({ format: 'A4', landscape, margin: { top: '12mm', bottom: '12mm', left: '12mm', right: '12mm' } });
    const task = getDocument({ data: new Uint8Array(data) });
    try {
      const document = await task.promise;
      let diagramPage = null;
      for (let index = 1; index <= document.numPages; index++) {
        const printed = await document.getPage(index);
        const text = (await printed.getTextContent()).items.filter(item => 'str' in item && /^NODE\d+$/.test(item.str));
        if (!text.length) continue;
        assert.equal(diagramPage, null, 'The diagram must not split between pages');
        diagramPage = index;
        assert.deepEqual(new Set(text.map(item => item.str)), new Set(labels));
        const smallest = Math.min(...text.map(item => item.height));
        assert.equal(smallest < 8, warn);
        if (warn) assert(Math.abs(smallest - Number(report.issues[0].message.match(/[\d.]+(?= pt)/)[0])) < .4);
        const locations = (await printed.getAnnotations()).filter(annotation => annotation.url?.endsWith('/diagram-1'));
        assert.equal(locations.length, Number(warn));
        console.log(`${direction} · ${count} labels · ${landscape ? 'landscape' : 'portrait'} · page ${index} · ${smallest.toFixed(2)} pt`);
      }
      assert(diagramPage && (!spacer || diagramPage > 1));
    } finally {
      await task.destroy();
    }
  }
  const example = await readFile('examples/welcome-source.txt', 'utf8');
  const code = example.match(/```mermaid\r?\n([\s\S]*?)\r?\n```/)[1];
  await page.evaluate(source => window.exportDiagramFitQA.render('', 0, 950, source), code);
  const { fits } = await page.evaluate(() => window.exportDiagramFitQA.layout(false));
  assert(fits);
  const names = await page.locator('svg g.node').allTextContents();
  assert(names.length > 0);
  const sample = await page.pdf({ format: 'A4', margin: { top: '12mm', bottom: '12mm', left: '12mm', right: '12mm' } });
  const task = getDocument({ data: new Uint8Array(sample) });
  try {
    const pdf = await task.promise;
    assert.equal(pdf.numPages, 2);
    const printed = await (await pdf.getPage(2)).getTextContent();
    const words = printed.items.map(item => item.str ?? '').join('').replace(/\s/g, '');
    for (const name of names) assert(words.includes(name.replace(/\s/g, '')), `Missing diagram node: ${name}`);
    console.log(`Welcome diagram · ${names.length} nodes on page 2`);
  } finally {
    await task.destroy();
  }
} finally {
  await browser.close();
  await new Promise(resolve => server.httpServer.close(resolve));
}
