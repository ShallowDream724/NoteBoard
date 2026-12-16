/* global window */
import assert from 'node:assert/strict';
import fs from 'node:fs/promises';
import { createRequire } from 'node:module';
import { build, preview } from 'vite';
import { getDocument, OPS } from 'pdfjs-dist/legacy/build/pdf.mjs';

const { chromium } = createRequire(import.meta.url)(process.env.PLAYWRIGHT_MODULE || 'playwright');
const outDir = '.tmp/container-pagination-dist';
await build({ configFile: false, worker: { format: 'es' }, build: { outDir, emptyOutDir: true, rollupOptions: { input: 'test/browser/containerPagination.html' } }, logLevel: 'error' });
const server = await preview({ configFile: false, build: { outDir }, preview: { host: '127.0.0.1', port: 0 }, logLevel: 'error' });
const browser = await chromium.launch({ channel: process.env.BROWSER_CHANNEL || 'msedge', headless: true, args: ['--no-proxy-server'] });
try {
  const page = await browser.newPage(); const errors = [];
  page.on('pageerror', error => errors.push(error.message));
  await page.goto(`http://127.0.0.1:${server.httpServer.address().port}/test/browser/containerPagination.html`);
  await page.waitForFunction(() => window.containerPaginationQA);
  const cases = [['note', false], ['disclosure', false], ['code', false], ['quote', false], ['math', false], ['image', false], ['nestedImage', false], ['grid', true], ['note', true], ['disclosure', true], ['code', true], ['table', true],
    ['table', false], ['codeEdge', true], ['numbered', false], ['numbered', true], ['orphans', true], ['widows', false]];
  const results = [];
  for (const [kind, long] of cases) {
    const geometry = await page.evaluate(({ kind, long }) => window.containerPaginationQA.render(kind, long), { kind, long });
    assert.deepEqual(geometry.report.issues, [], `${kind} layout must be valid`);
    const data = await page.pdf({ format: 'A4', margin: { top: '12mm', bottom: '12mm', left: '12mm', right: '12mm' }, printBackground: true });
    const name = `${kind}-${long ? 'long' : 'short'}`;
    await fs.writeFile(`.tmp/container-pagination-${name}.pdf`, data);
    const task = getDocument({ data: new Uint8Array(data), useSystemFonts: true }); const pdf = await task.promise;
    const pages = [];
    for (let index = 1; index <= pdf.numPages; index++) {
      const printed = await pdf.getPage(index); const operators = await printed.getOperatorList();
      const items = (await printed.getTextContent()).items;
      const text = items.map(item => item.str || '').join('').replace(/\s/g, '');
      if (kind === 'numbered' && text.includes('ListHeading')) {
        const marker = items.find(item => item.str?.trim().startsWith('98.'));
        const heading = items.find(item => item.str?.includes('ListHeading'));
        assert(marker && heading && Math.abs(marker.transform[5] - heading.transform[5]) < 2, 'Number and heading must share a baseline');
        assert(Math.abs(marker.transform[0] - heading.transform[0]) < .2, 'Number must use the heading size');
      }
      pages.push({ index, text, images: operators.fnArray.filter(op => [OPS.paintImageXObject, OPS.paintInlineImageXObject].includes(op)).length });
    }
    const containing = token => pages.filter(page => page.text.includes(token)).map(page => page.index);
    if (kind === 'image' || kind === 'nestedImage') { const imagePages = pages.filter(page => page.images).map(page => page.index); assert.deepEqual(containing('ImageCaptionEnd'), imagePages); assert.deepEqual(imagePages, [2]); }
    else if (kind === 'math') { assert.deepEqual(containing('MathStart'), [2]); assert.deepEqual(containing('MathEnd'), [2]); }
    else if (kind === 'grid') for (let index = 0; index < 8; index++) { const matches = pages.filter(page => page.text.includes(`GridCaption${index}End`)); assert.equal(matches.length, 1); assert(matches[0].images > 0); }
    else {
      for (const line of geometry.lines) assert.equal(containing(line).length, 1, `${name}: ${line} lost or duplicated`);
      if (kind === 'code' || kind === 'codeEdge') assert.deepEqual(containing('Python'), containing('CodeStart'), 'Code label must follow its first line');
      if (kind === 'numbered') assert.deepEqual(containing('ListHeading'), containing(geometry.lines[0]), 'Heading must follow its first paragraph');
      if (kind === 'widows') {
        assert.deepEqual(containing(geometry.lines[2]), [1]);
        assert.deepEqual(containing(geometry.lines[3]), [2]);
      } else if (kind === 'codeEdge' || kind === 'orphans') assert.deepEqual(containing(geometry.lines[0]), [2], name);
      else if (long) {
        assert.deepEqual(containing(geometry.lines[0]), [1], `${name} must use remaining first-page space`);
        assert(containing(geometry.lines.at(-1))[0] > 1);
        if (kind === 'table') assert.deepEqual(containing('TableStart'), pages.filter(page => page.text.includes('tableLine')).map(page => page.index));
      }
      else {
        assert.deepEqual(containing(geometry.lines[0]), [2]);
        const title = { note: 'NoteStart', disclosure: 'DisclosureStart', code: 'CodeStart', quote: 'QuoteStart', table: 'TableStart', numbered: 'ListHeading' }[kind];
        assert.deepEqual(containing(title), [2]);
      }
    }
    assert.equal(containing('DocumentEnd').length, 1);
    results.push({ name, geometry, pages }); await task.destroy();
  }
  assert.deepEqual(await page.evaluate(() => window.containerPaginationQA.callout()), [
    'rgb(154, 103, 0)', 'rgb(154, 103, 0)', 'rgb(30, 41, 59)', 'rgb(124, 58, 237)',
    'rgb(234, 179, 8)', 'rgb(234, 179, 8)', 'rgb(248, 250, 252)',
  ], 'Callout title ink must stay scoped and a dark fill needs readable independent body ink');
  const list = await page.evaluate(() => window.containerPaginationQA.listHeadings());
  assert.equal(list.ordinal, list.heading); assert.equal(list.bullet, list.heading);
  assert.notEqual(list.body, list.heading); assert.equal(list.checked, 'line-through');
  assert(list.offset < 1, 'Checkbox and heading must be centered on the same line');
  assert.equal(list.emptyTitle, 0);
  const example = [
    '# 春分前后的候鸟记录',
    '3 月 18 日至 22 日，我们每天清晨走过同一段河岸。日出后约半小时，**东侧浅滩**的鸟群最活跃。记录只涵盖从观测点清楚可见的个体。',
    '## 沿河观察',
    '1. 从旧桥下游出发，沿芦苇荡步行至河湾。\n2. 在每个观测点停留十分钟，记下鸟种、数量和飞行方向。\n3. 对照两位观察者的记录，核实跨区移动的鸟群。',
    '> 清晨的风从上游吹来，第一群白鹭沿着水面飞向浅滩。',
    '## 五日汇总',
    '| 观测点 | 白鹭 | 苍鹭 | 主要活动 |\n| --- | ---: | ---: | --- |\n| 旧桥 | 12 | 6 | 桥墩下休息 |\n| 芦苇荡 | 27 | 14 | 在浅水中觅食 |\n| 东侧浅滩 | 48 | 9 | 结群起飞 |\n| 河湾 | 19 | 11 | 沿岸缓行 |',
    '### 计算日均观察数',
    '把各观测点的白鹭记录相加，除以实际观测天数 `days`。五天共记录 106 只次，日均为 21.2 只次。',
    '```py\n# 每个数字对应一个观测点\ndef daily_count(counts, days):\n    return sum(counts) / days\n\nprint("白鹭", daily_count([12, 27, 48, 19], 5))\n```',
    '- [x] 核对观测记录与现场照片\n- [ ] 下次补记水位和风向',
  ].join('\n\n');
  const sample = await page.evaluate(markdown => window.containerPaginationQA.report(markdown), example);
  assert.deepEqual(sample.report.issues, []);
  assert.deepEqual(sample.mismatches, [], 'Print code colors must match the editor palette');
  await page.pdf({ path: '.tmp/container-pagination-report.pdf', format: 'A4', margin: { top: '12mm', bottom: '12mm', left: '12mm', right: '12mm' }, printBackground: true });
  await page.locator('#document').screenshot({ path: '.tmp/container-pagination-report.png' });
  const reader = await browser.newPage();
  await reader.setContent(await page.evaluate(() => window.containerPaginationQA.standalone()));
  await reader.locator('[data-code-collapse]').click();
  assert(await reader.locator('pre').isHidden());
  const copy = await reader.pdf({ format: 'A4', printBackground: true });
  const task = getDocument({ data: new Uint8Array(copy), useSystemFonts: true });
  const sheet = await (await task.promise).getPage(1);
  const printed = (await sheet.getTextContent()).items.map(item => item.str || '').join('').replace(/\s/g, '');
  assert.equal(printed, 'TypeScriptconstexample=42', 'Reader print must expand code and omit controls');
  assert(await reader.locator('pre').isHidden(), 'Reading state must survive print');
  await task.destroy(); await reader.close();
  assert.deepEqual(errors, []);
  await fs.writeFile('.tmp/container-pagination-results.json', JSON.stringify({ results, errors }, null, 2));
  console.log(JSON.stringify({ passed: true, cases: results.length, report: '.tmp/container-pagination-results.json' }));
} finally { await browser.close(); await new Promise(resolve => server.httpServer.close(resolve)); }
