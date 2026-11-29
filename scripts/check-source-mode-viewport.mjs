/* global window, requestAnimationFrame */
import assert from 'node:assert/strict';
import fs from 'node:fs/promises';
import { createRequire } from 'node:module';
import { resolve } from 'node:path';
import { URLSearchParams } from 'node:url';
import { createServer } from 'vite';
import tailwind from '@tailwindcss/vite';

const { chromium } = createRequire(import.meta.url)(process.env.PLAYWRIGHT_MODULE || 'playwright');
const directory = '.tmp/source-mode-viewport';
await fs.mkdir(directory, { recursive: true });
await fs.writeFile(`${directory}/index.html`, '<!doctype html><meta charset="utf-8"><div id="root"></div><script type="module" src="/test/browser/sourceModeViewport.tsx"></script>');
const server = await createServer({ configFile: false, plugins: [tailwind()], resolve: { alias: { '@': resolve('src') } }, esbuild: { jsx: 'automatic' },
  server: { host: '127.0.0.1', port: 0, hmr: false, watch: null }, logLevel: 'error' });
await server.listen();
const browser = await chromium.launch({ channel: 'msedge', headless: true });
const origin = `http://127.0.0.1:${server.httpServer.address().port}/${directory}/index.html`;
const frames = page => page.evaluate(() => new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(() => requestAnimationFrame(resolve)))));

async function enterVisual(page, marker, options = {}) {
  await page.locator('.cm-content:visible').waitFor();
  await frames(page);
  await page.evaluate(({ marker, anchor }) => window.sourceViewportQA.select(marker, 2, anchor), { marker, anchor: options.anchor });
  if (options.button) {
    await page.locator('.nb-document-mode-hot-zone').hover({ force: true });
    await page.getByRole('button', { name: '切换至可视化模式', exact: true }).click();
  } else await page.keyboard.press('Control+/');
  await page.locator('.nb-prose.ProseMirror:visible').waitFor();
  if (options.formula) await page.getByRole('textbox', { name: '块公式源码', exact: true }).waitFor();
  await frames(page);
  const position = await page.evaluate(() => window.sourceViewportQA.position());
  const details = `${marker} ${JSON.stringify(position)}`;
  assert(position.focused && position.visible && position.localVisible && position.bodyUnchanged && !position.dirty, details);
  if (options.first) assert.equal(position.top, 0, details);
  else if (options.last) assert.equal(position.top, position.max, details);
  else assert(Math.abs(position.distance) < 6, details);
  if (options.formula) assert.equal(position.formulaCaret, 2, details);
  else assert(position.parentText.includes(marker), details);
  if (options.cell) assert(position.cell, details);
  if (options.disclosure) assert(position.disclosureOpen, details);
  if (options.anchor) assert(position.reversed, details);
  return { marker, distance: position.distance, scroll: position.top };
}

const result = {};
try {
  for (const format of ['markdown', 'native']) {
    const params = new URLSearchParams('lazy');
    if (format === 'native') params.set('native', '');
    const viewport = format === 'native' ? { width: 500, height: 430 } : { width: 1050, height: 650 };
    const page = await browser.newPage({ viewport });
    const errors = [];
    page.on('pageerror', error => errors.push(error.message));
    try {
      await page.route('**/*', route => route.request().url().startsWith(`http://127.0.0.1:${server.httpServer.address().port}/`) ? route.continue() : route.abort());
      await page.goto(`${origin}?${params}`, { waitUntil: 'domcontentloaded' });
      const places = [await enterVisual(page, 'CELL-093', { cell: true })];
      await page.evaluate(() => window.sourceViewportQA.setTableScroll());
      for (const [marker, options] of [
        ['CELL-108', { cell: true, button: true }],
        ['TARGET-030', { anchor: 'TARGET-055' }],
        ['DISCLOSURE-TARGET', { disclosure: true }],
        ['a+b+c+d', { formula: true }],
        ['a+b+c+d', { formula: true }],
        ['TARGET-000', { first: true }],
        ['TARGET-119', { last: true }],
      ]) {
        await page.keyboard.press('Control+/');
        places.push(await enterVisual(page, marker, options));
      }
      assert.deepEqual(errors, []);
      result[format] = { viewport, places };
    } finally {
      await page.close();
    }
  }
  console.log(JSON.stringify(result));
} finally {
  await browser.close();
  await server.close();
}
