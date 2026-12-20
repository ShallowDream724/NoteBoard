import { DOMSerializer, type Node } from '@tiptap/pm/model';
import { resolveDocumentImageSource } from '../../core/documentImageSource';
import { parseMarkdownDocument } from '../editor-md/documentExtensions';
import { DEFAULT_HIGHLIGHT_COLOR } from '../editor-md/markdownHighlight';
import { renderMath } from '../editor-md/mathRendering';
import type { MathRendering } from '../editor-md/mathRendering';
import { codeTokensToHTML } from '../editor-md/codeTokens';
import { getCodeLanguage, normalizeLanguage } from '../../core/codeLanguages';
import type { ExportDocument, ExportItem } from './model';
import { documentTableStyle } from '../editor-md/documentPresentation';
import { matrixSource, matrixPart, type MatrixSource } from '../../core/math/structure';
import { MATH_LIMITS } from '../editor-md/mathLimits';
import { projectRichContent } from './richProjection';
import { markTableEdges } from './tableLayout';
import { sizeDiagramSvg } from '../diagram-preview/svgSizing';
import { DIAGRAM_LABELS, type DiagramRenderer, type DiagramRequest } from './diagramRendering';
import { collectionPresentation } from '../editor-md/rich-content/collectionPresentation';
import { enhanceStandaloneReadView } from './standaloneReadView';

/** The schema requires an opening paragraph even for a heading item. Drop
 * only its unstyled, empty placeholder from the disposable print/reader DOM.
 * Keep the level on the item for the marker and the pagination pass. */
function prepareListHeadings(container: HTMLElement) {
  for (const first of container.querySelectorAll('li > p:first-child:empty, li[data-type="taskItem"] > div > p:first-child:empty')) {
    const heading = first.nextElementSibling;
    if (first.attributes.length || !heading || !/^H[1-6]$/.test(heading.tagName) || !heading.childNodes.length) continue;
    const item = first.closest('li')!;
    item.dataset.exportListHeading = heading.localName;
    first.remove();
  }
}

export async function renderDocument(markdown: string, title: string, baseDirectory: string, signal?: AbortSignal, snapshot?: Node | null,
  math = renderMath, assetUrls: (paths: string[], references?: string[]) => string[] | Promise<string[]> = paths => paths,
  mode: 'print' | 'html' = 'print', diagrams?: DiagramRenderer): Promise<ExportDocument> {
  signal?.throwIfAborted();
  const original = snapshot ?? parseMarkdownDocument(markdown);
  const projection = projectRichContent(original.toJSON(), mode);
  const doc = original.type.schema.nodeFromJSON(projection.document);
  const container = document.createElement('article');
  container.dataset.tableStyle = documentTableStyle(doc);
  container.dataset.exportMode = mode;
  const base = DOMSerializer.fromSchema(doc.type.schema);
  const concealed = (node: Node) => node.attrs.concealed ? { 'data-nb-conceal': '', tabindex: '0', 'aria-label': '聚焦以显示内容' } : {};
  const annotation = (node: Node) => mode === 'html' && node.attrs.annotationId ? { 'data-annotation-id': node.attrs.annotationId, 'data-annotation-block': '' } : {};
  const emptySlot = (node: Node) => { let empty = true; node.forEach(child => { if (child.type.name === 'image' || child.content.size) empty = false; }); return empty; };
  const serializer = new DOMSerializer({ ...base.nodes,
    imageCollection: node => ['section', { ...concealed(node), ...annotation(node), class: `export-image-collection${node.attrs.layout === 'carousel' ? ' export-image-carousel' : ''}`, 'data-columns': node.attrs.columns, style: collectionPresentation(node.attrs).style, 'aria-label': node.attrs.layout === 'carousel' ? '图片轮播' : '图片拼图' }, 0],
    imageSlot: node => ['figure', { class: 'export-image-slot', ...(emptySlot(node) ? { 'data-empty': 'true', 'aria-hidden': 'true' } : {}) }, 0],
    disclosure: node => ['details', { ...concealed(node), ...annotation(node), class: 'export-disclosure', ...(node.attrs.open ? { open: '' } : {}) }, ['summary', node.attrs.title], ['div', 0]],
    annotationStore: () => mode === 'html' ? ['aside', { 'data-annotation-store': '', hidden: '' }, 0] : ['section', { class: 'export-annotations', 'aria-label': '补充说明' }, ['h2', '补充说明'], ['div', 0]],
    annotationBody: node => mode === 'html' ? ['section', { 'data-annotation-body': node.attrs.id }, 0] : ['section', { class: 'export-annotation', id: `export-note-${projection.annotationNumbers.get(node.attrs.id)}` }, ['h3', `[${projection.annotationNumbers.get(node.attrs.id)}]`], ['div', 0]],
  }, { ...base.marks,
    highlight: (mark, inline) => mark.attrs.color ? base.marks.highlight(mark, inline)
      : ['mark', { style: `background-color: ${DEFAULT_HIGHLIGHT_COLOR}; color: inherit` }, 0],
  });
  container.append(serializer.serializeFragment(doc.content));
  container.querySelectorAll('[data-document-presentation]').forEach(element => element.remove());
  prepareListHeadings(container);
  const items: ExportItem[] = [];
  let mathIndex = 0;
  // A short-lived export cache avoids repeated KaTeX work without retaining an atlas forever.
  const mathCache = new Map<string, MathRendering>();
  let mathBytes = 0;
  for (const element of container.querySelectorAll<HTMLElement>('[data-math-inline], [data-math-block]')) {
    signal?.throwIfAborted();
    const latex = element.getAttribute('latex') ?? '';
    const display = element.hasAttribute('data-math-block') || ['$$', '\\['].includes(element.getAttribute('delimiter') ?? '');
    const id = `formula-${++mathIndex}`;
    element.dataset.exportItem = id;
    element.className = display ? 'export-math display' : 'export-math inline';
    if (element.hasAttribute('data-math-block')) {
      const align = element.getAttribute('data-math-align');
      element.style.textAlign = align === 'left' || align === 'right' ? align : 'center';
    }
    element.dataset.latex = latex;
    element.removeAttribute('latex');
    let renderSource = latex;
    let matrix: MatrixSource | null = null;
    try {
      matrix = matrixSource(latex);
      if (matrix && (matrix.rows.length > 64 || matrix.columns > 64 || latex.length > MATH_LIMITS.inputCharacters)) {
        element.dataset.matrixPreview = 'true';
        renderSource = matrixPart(matrix, 0, Math.min(4, matrix.rows.length), 0, Math.min(8, matrix.columns));
      }
    } catch (error) {
      element.dataset.renderError = String(error); element.textContent = String(error);
      element.dataset.latex = ''; items.push({ id, kind: 'formula', label: `公式 ${mathIndex} · 矩阵过大` }); continue;
    }
    const key = String(display) + ':' + renderSource;
    let rendered = mathCache.get(key);
    if (!rendered) {
      rendered = await math(renderSource, display);
      const bytes = 2 * (key.length + rendered.html.length);
      if (bytes < 262144) {
        while (mathCache.size && mathBytes + bytes > 4 * 1024 * 1024) {
          const oldest = mathCache.keys().next().value!;
          mathBytes -= 2 * (oldest.length + mathCache.get(oldest)!.html.length); mathCache.delete(oldest);
        }
        mathCache.set(key, rendered); mathBytes += bytes;
      }
    }
    if (rendered.limited && matrix) {
      // Admission failure of a full/sample matrix is a request for bounded
      // continuation, not a syntax error or permission to mount huge markup.
      element.dataset.matrixPreview = 'true'; element.textContent = '矩阵需要分段排版。';
    } else if (rendered.error) { element.textContent = rendered.limited ? rendered.error : latex; element.dataset.renderError = rendered.error; }
    else element.innerHTML = rendered.html;
    items.push({ id, kind: 'formula', label: `公式 ${mathIndex} · ${latex.slice(0, 45)}` });
    if (mathIndex % 20 === 0) await new Promise(resolve => setTimeout(resolve, 0));
  }
  let tableIndex = 0;
  for (const table of container.querySelectorAll('table')) {
    const id = `table-${++tableIndex}`; table.dataset.exportItem = id;
    const children = Array.from(table.children);
    const rows = children.flatMap(child => child.tagName === 'TBODY'
      ? Array.from(child.children).filter(row => row.tagName === 'TR')
      : child.tagName === 'TR' ? [child] : []);
    // A real thead repeats on every printed page. Keep spans wholly in their
    // original row group so a header cell can never displace a body column.
    let spanningUntil = 0, headerRows = 0;
    for (const [index, row] of rows.entries()) {
      const cells = Array.from(row.children);
      if ((!cells.length && spanningUntil <= index) || cells.some(cell => cell.tagName !== 'TH')) break;
      for (const cell of cells) {
        const span = Number(cell.getAttribute('rowspan') ?? 1);
        spanningUntil = Math.max(spanningUntil, span === 0 ? rows.length : index + (span > 1 ? span : 1));
      }
      if (spanningUntil === index + 1) headerRows = index + 1;
    }
    const first = table.querySelector('tr');
    const firstRowGroup = children.find(child => child.tagName === 'TBODY' || child.tagName === 'TR');
    if (headerRows && firstRowGroup && !children.some(child => child.tagName === 'THEAD')) {
      const head = document.createElement('thead');
      table.insertBefore(head, firstRowGroup);
      for (const row of rows.slice(0, headerRows)) head.append(row);
      for (const body of children) if (body.tagName === 'TBODY' && !body.children.length) body.remove();
    }
    const directRows = Array.from(table.children).filter(row => row.tagName === 'TR');
    if (directRows.length) {
      const body = document.createElement('tbody');
      body.append(...directRows);
      table.append(body);
    }
    if (mode === 'html') {
      markTableEdges(table);
      // Keep a manually sized table intact while scrolling only that table.
      // Scrolling the whole article also shifts callout borders out of view.
      const scroll = document.createElement('div');
      scroll.className = 'export-table-scroll';
      table.replaceWith(scroll); scroll.append(table);
    }
    items.push({ id, kind: 'table', label: `表格 ${tableIndex} · ${first?.textContent?.slice(0, 40) ?? ''}` });
  }
  let codeEngine: typeof import('../editor-md/codeHighlightEngine') | undefined;
  for (const code of container.querySelectorAll<HTMLElement>('pre > code')) {
    signal?.throwIfAborted();
    const source = code.textContent ?? '';
    const sourceLanguage = [...code.classList].find(name => name.startsWith('language-'))?.slice(9) ?? '';
    const language = normalizeLanguage(sourceLanguage);
    // Conversion already owns a disposable worker. Use the pure engine here;
    // importing the editor scheduler would add a second worker and UI lifetime.
    codeEngine ??= await import('../editor-md/codeHighlightEngine');
    code.innerHTML = codeTokensToHTML(source, await codeEngine.tokenizeCode(source, language).catch(() => []));
    // Keep the label outside the literal text. The standalone reader adds its
    // controls to this same block after removing authored interactive markup.
    const pre = code.parentElement!;
    const block = document.createElement('div'); block.className = 'export-code-block';
    block.dataset.codeLanguage = language;
    const label = document.createElement('span'); label.className = 'export-code-language';
    label.textContent = getCodeLanguage(language)?.label ?? sourceLanguage;
    pre.replaceWith(block); block.append(label, pre);
  }
  const diagramElements = Array.from(container.querySelectorAll<HTMLElement>('[data-mermaid], [data-plantuml], [data-infographic]'));
  if (diagramElements.length) {
    if (!diagrams) throw new Error('无法启动图表渲染，请重新打开导出。');
    const requests: DiagramRequest[] = diagramElements.map(element => ({ kind: element.hasAttribute('data-mermaid') ? 'mermaid' : element.hasAttribute('data-plantuml') ? 'plantuml' : 'infographic', code: element.getAttribute('code') ?? element.textContent ?? '' }));
    const rendered = await diagrams(requests); signal?.throwIfAborted();
    if (rendered.length !== requests.length) throw new Error('图表渲染结果不完整，请重新导出。');
    diagramElements.forEach((element, index) => {
      const request = requests[index], result = rendered[index], id = `diagram-${index + 1}`;
      element.removeAttribute('code'); element.classList.add('export-diagram');
      element.dataset.diagramKind = request.kind; element.dataset.exportItem = id;
      if (result.error || !result.html.trim()) {
        const message = `${DIAGRAM_LABELS[request.kind]}渲染失败：${result.error || '未生成图形'}`;
        element.dataset.diagramError = message;
        const label = document.createElement('p'); label.className = 'export-diagram-error'; label.textContent = message;
        const source = document.createElement('pre'); source.textContent = request.code;
        element.replaceChildren(label, source);
      } else {
        element.innerHTML = result.html;
        const svg = element.querySelector('svg');
        if (svg) sizeDiagramSvg(svg);
      }
      items.push({ id, kind: 'diagram', label: `${DIAGRAM_LABELS[request.kind]} ${index + 1}` });
    });
  }
  const localImages: Array<{ image: HTMLImageElement; path: string; reference: string }> = [];
  for (const image of container.querySelectorAll('img')) {
    const reference = image.getAttribute('src') ?? '';
    image.removeAttribute('srcset');
    const source = resolveDocumentImageSource(reference, baseDirectory);
    if (source.kind === 'blocked') {
      const message = document.createElement('span'); message.className = 'export-image-blocked';
      message.textContent = source.message; image.replaceWith(message);
    } else if (source.kind === 'file') localImages.push({ image, path: source.path, reference });
    else if (source.url) image.setAttribute('src', source.url);
    else image.removeAttribute('src');
  }
  if (localImages.length) {
    // Keep the original element references while the host maps paths to its
    // asset scheme. Only these attributes change, before the sole serialization.
    const urls = await assetUrls(localImages.map(({ path }) => path), localImages.map(({ reference }) => reference)); signal?.throwIfAborted();
    if (urls.length !== localImages.length || urls.some(url => typeof url !== 'string')) throw new Error('图片资源地址映射不完整');
    localImages.forEach(({ image }, index) => image.setAttribute('src', urls[index]));
  }
  for (const item of container.querySelectorAll<HTMLElement>('li[data-type="taskItem"]')) {
    const input = item.querySelector('input');
    if (!input) continue;
    const checked = item.dataset.checked === 'true';
    const check = document.createElementNS('http://www.w3.org/2000/svg', 'svg');
    check.setAttribute('viewBox', '0 0 20 20'); check.setAttribute('class', 'export-task-check');
    check.setAttribute('role', 'img'); check.setAttribute('aria-label', checked ? '已完成' : '未完成');
    // LinkeDOM parses innerHTML on a standalone SVG through its HTML parser:
    // self-closing <rect/> then swallows the path. Build namespace-aware siblings
    // so the worker and browser both produce a visible tick.
    const appendShape = (name: 'rect' | 'path', attrs: Record<string, string>) => {
      const shape = document.createElementNS('http://www.w3.org/2000/svg', name);
      for (const [key, value] of Object.entries(attrs)) shape.setAttribute(key, value);
      check.append(shape);
    };
    appendShape('rect', { x: '2', y: '2', width: '16', height: '16', rx: '3', fill: checked ? 'currentColor' : 'none', stroke: 'currentColor' });
    if (checked) appendShape('path', { d: 'm5 10 3 3 7-7', fill: 'none', stroke: '#fff', 'stroke-width': '2', 'stroke-linecap': 'round', 'stroke-linejoin': 'round' });
    input.replaceWith(check);
  }
  // Export never contains editing controls or active document scripts.
  container.querySelectorAll('script,iframe,button,input,textarea,select').forEach(node => node.remove());
  // Add only the controls owned by the standalone reader, after authored controls
  // are removed. Their behavior is supplied by our fixed, framework-free runtime.
  if (mode === 'html') enhanceStandaloneReadView(container);
  return { title, markdown, baseDirectory, html: container.outerHTML, items, richSummary: projection.summary };
}
