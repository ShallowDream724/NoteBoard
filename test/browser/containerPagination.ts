import type { JSONContent } from '@tiptap/core';
import { documentParser } from '../../src/features/editor-md/documentExtensions';
import { renderDocument } from '../../src/features/export/renderDocument';
import { createLayoutSession } from '../../src/features/export/layout';
import { DEFAULT_PDF } from '../../src/features/export/model';
import '../../src/features/export/document.css';

const root = document.querySelector<HTMLElement>('#document')!;
const pageHeight = (297 - 24) * 96 / 25.4;
const paragraph = (text: string): JSONContent => ({ type: 'paragraph', content: [{ type: 'text', text }] });
function picture(tall = false) {
  const canvas = document.createElement('canvas'); canvas.width = 200; canvas.height = tall ? 900 : 160;
  const context = canvas.getContext('2d')!; context.fillStyle = '#7297c4'; context.fillRect(0, 0, canvas.width, canvas.height);
  return canvas.toDataURL('image/png');
}
document.documentElement.style.cssText = '--export-font:10.5pt;--export-line:1.4;--export-width:186mm;--export-paragraph-before:0em';
Object.assign(window, { containerPaginationQA: {
  async render(kind: string, long = false) {
    const lines = Array.from({ length: kind === 'widows' ? 5 : long ? 95 : 1 }, (_, index) => `${kind}Line${String(index).padStart(3, '0')}End`);
    let node: JSONContent;
    if (kind === 'note') node = { type: 'githubAlert', attrs: { title: 'NoteStart' }, content: lines.map(paragraph) };
    else if (kind === 'disclosure') node = { type: 'disclosure', attrs: { title: 'DisclosureStart', open: false }, content: lines.map(paragraph) };
    else if (kind === 'code' || kind === 'codeEdge') node = { type: 'codeBlock', attrs: { language: 'py' }, content: [{ type: 'text', text: ['CodeStart', ...lines].join('\n') }] };
    else if (kind === 'numbered') node = { type: 'orderedList', attrs: { start: 98 }, content: lines.map((line, index) => ({
      type: 'listItem', content: index ? [paragraph(line)] : [
        { type: 'paragraph' }, { type: 'heading', attrs: { level: 2 }, content: [{ type: 'text', text: 'ListHeading' }] }, paragraph(line),
      ],
    })) };
    else if (kind === 'widows' || kind === 'orphans') node = { type: 'paragraph', content: lines.flatMap((text, index) => [
      ...(index ? [{ type: 'hardBreak' }] : []), { type: 'text', text },
    ]) };
    else if (kind === 'quote') node = { type: 'blockquote', content: [paragraph('QuoteStart'), ...lines.map(paragraph)] };
    else if (kind === 'math') node = { type: 'mathBlock', attrs: { latex: String.raw`\text{MathStart}\quad\frac{a+b}{c+d}\quad\text{MathEnd}` } };
    else if (kind === 'image' || kind === 'nestedImage') {
      node = { type: 'image', attrs: { src: picture(true), caption: 'ImageCaptionEnd' } };
      if (kind === 'nestedImage') node = { type: 'githubAlert', content: [node] };
    }
    else if (kind === 'grid') node = { type: 'imageCollection', attrs: { columns: 2 }, content: Array.from({ length: 8 }, (_, index) => ({ type: 'imageSlot', content: [{ type: 'image', attrs: { src: picture() } }, paragraph(`GridCaption${index}End`)] })) };
    else node = { type: 'table', content: [
      { type: 'tableRow', content: [
        { type: 'tableHeader', content: [paragraph('TableStart')] },
        { type: 'tableHeader', content: [paragraph('Status')] },
      ] },
      ...lines.map((line, index) => ({ type: 'tableRow', content: [
        { type: 'tableCell', attrs: { background: index === lines.length - 1 ? '#fee2e2' : null }, content: [paragraph(line)] },
        { type: 'tableCell', content: [paragraph('Recorded')] },
      ] })),
    ] };
    const doc = documentParser().schema.nodeFromJSON({ type: 'doc', content: [node, paragraph('DocumentEnd')] });
    const rendered = await renderDocument('', 'Container Pagination', '', undefined, doc);
    root.innerHTML = rendered.html;
    await Promise.all(Array.from(root.querySelectorAll('img'), image => image.decode()));
    await document.fonts.ready;
    const session = createLayoutSession(root);
    const report = await session.update(DEFAULT_PDF);
    const spacer = document.createElement('div'); spacer.textContent = 'LeadingContent';
    const box = root.querySelector('article')?.firstElementChild ?? root.firstElementChild!;
    const boxHeight = box.getBoundingClientRect().height;
    const remaining = kind === 'codeEdge' ? 46 : kind === 'orphans' ? 28 : kind === 'widows' ? boxHeight * .86
      : long ? pageHeight * .38 : boxHeight / 2 + 5;
    spacer.style.height = `${Math.max(0, pageHeight - remaining)}px`;
    root.prepend(spacer);
    return { report, lines, boxHeight, pageHeight, rules: Array.from(root.querySelectorAll<HTMLElement>('[data-export-pagination]'), element => ({ class: element.className, policy: element.dataset.exportPagination, height: element.getBoundingClientRect().height })) };
  },
  async report(markdown: string) {
    const rendered = await renderDocument(markdown, '排版检查', '');
    root.innerHTML = rendered.html;
    await document.fonts.ready;
    const report = await createLayoutSession(root).update(DEFAULT_PDF);
    const palette = getComputedStyle(root.querySelector('article')!);
    const probe = document.createElement('span'); root.append(probe);
    const mismatches = ['keyword', 'title', 'number', 'string', 'comment'].filter(role => {
      probe.style.color = palette.getPropertyValue('--hljs-' + role);
      return getComputedStyle(root.querySelector('.hljs-' + role)!).color !== getComputedStyle(probe).color;
    });
    probe.remove();
    return { report, mismatches };
  },
  async standalone() {
    const { standaloneHtml } = await import('../../src/features/export/standaloneHtml');
    const document = await renderDocument('```ts\nconst example = 42\n```', 'Code', '', undefined, undefined, undefined, undefined, 'html');
    return standaloneHtml(document.html, document.title);
  },
  async listHeadings() {
    const heading = { type: 'heading', attrs: { level: 2 }, content: [{ type: 'text', text: 'Heading' }] };
    const doc = documentParser().schema.nodeFromJSON({ type: 'doc', content: [
      { type: 'heading', attrs: { level: 1 } },
      ...['bulletList', 'orderedList', 'taskList'].map(type => ({ type, content: [
        { type: type === 'taskList' ? 'taskItem' : 'listItem', attrs: { checked: true }, content: [{ type: 'paragraph' }, heading, paragraph('Body')] },
      ] })),
    ] });
    root.innerHTML = (await renderDocument('', '', '', undefined, doc)).html;
    const size = (selector: string, pseudo?: string) => getComputedStyle(root.querySelector(selector)!, pseudo).fontSize;
    const center = (selector: string) => { const box = root.querySelector(selector)!.getBoundingClientRect(); return box.top + box.height / 2; };
    return {
      heading: size('li h2'), body: size('li p'), bullet: size('ul li', '::marker'), ordinal: size('ol li', '::before'),
      checked: getComputedStyle(root.querySelector('[data-checked] h2')!).textDecorationLine,
      offset: Math.abs(center('.export-task-check') - center('[data-checked] h2')),
      emptyTitle: root.querySelector('h1')!.getBoundingClientRect().height,
    };
  },
  async callout() {
    const doc = documentParser().schema.nodeFromJSON({ type: 'doc', content: [
      { type: 'githubAlert', attrs: { title: 'Heading', textColor: '#9a6700' }, content: [
        paragraph('Body'), { ...paragraph('Marked'), attrs: { blockTextColor: '#7c3aed' } },
        { type: 'githubAlert', attrs: { textColor: '#eab308', backgroundColor: '#101010' }, content: [paragraph('Nested')] },
      ] },
    ] });
    root.innerHTML = (await renderDocument('', '', '', undefined, doc)).html;
    return Array.from(root.querySelectorAll('.callout-icon,.alert-title,p'), item => getComputedStyle(item).color);
  },
} });
