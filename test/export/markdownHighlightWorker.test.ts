// @vitest-environment node
import { parseHTML } from 'linkedom';
import { afterEach, expect, it, vi } from 'vitest';

afterEach(() => { vi.unstubAllGlobals(); vi.resetModules(); });

it('prints Markdown highlights in yellow while preserving literal equals in other contexts', async () => {
  const postMessage = vi.fn<(message: { type: string; result?: { html: string } }) => void>();
  const scope = { postMessage, onmessage: undefined as undefined | ((event: { data: unknown }) => Promise<void>) };
  vi.stubGlobal('self', scope);
  for (const name of ['window', 'document', 'DOMParser']) vi.stubGlobal(name, undefined);
  await import('../../src/features/export/documentWorker');
  const markdown = [
    '正文==重点==正文',
    '==Bold **word** and `x==y`==',
    'abc==混写==def',
    '前 ===三连=== 后',
    'a==b==c',
    '上 ==跨行\n下一行== 尾',
    String.raw`\==转义==`,
    '`==代码==`',
    '$a==b==$',
    '```js\nconst s = "==围栏==";\n```',
  ].join('\n\n');
  await scope.onmessage!({ data: {
    type: 'convert', format: 'html', inputFormat: 'markdown', title: '打印', directory: '', markdown,
  } });
  const message = postMessage.mock.calls.at(-1)?.[0];
  expect(message?.type, JSON.stringify(message)).toBe('result');
  const { document } = parseHTML(message?.result?.html ?? '');
  expect(document.querySelector('article')?.getAttribute('data-export-mode')).toBe('print');
  const highlights = [...document.querySelectorAll('mark')];
  expect(highlights[0]?.textContent).toBe('重点');
  expect(highlights.slice(1, -1).map(mark => mark.textContent).join('')).toBe('Bold word and x==y');
  expect(highlights.at(-1)?.textContent).toBe('混写');
  for (const mark of highlights) expect(mark.getAttribute('style')).toContain('background-color: #fef08a');
  expect(document.querySelector('strong mark, mark strong')?.textContent).toBe('word');
  const text = document.querySelector('article')?.textContent;
  for (const literal of ['===三连===', 'a==b==c', '==跨行', '下一行==', '==转义==', '==代码==', '==围栏==']) {
    expect(text).toContain(literal);
  }
  expect(document.querySelector('[data-latex="a==b=="]')).not.toBeNull();
});
