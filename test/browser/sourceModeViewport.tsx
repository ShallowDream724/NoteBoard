import { createRoot } from 'react-dom/client';
import { TooltipProvider } from '../../src/components/Tooltip';
import { encodeNativeDocument } from '../../src/core/nativeDocument';
import { applyTheme, applyTypography } from '../../src/core/theme/applyTheme';
import { TipTapEditor } from '../../src/features/editor-md/TipTapEditor';
import { setDocumentTableReadingMode } from '../../src/features/editor-md/documentReadingView';
import { getMdSourceView, getMdTipTapEditor } from '../../src/features/editor-md/editorInstances';
import { parseNativeAuthoring } from '../../src/features/editor-md/nativeAuthoringSource';
import { useDocumentStore } from '../../src/stores/documentStore';
import { useSettingsStore } from '../../src/stores/settingsStore';
import { useWindowStore } from '../../src/stores/windowStore';
import '../../src/styles/globals.css';

const params = new URLSearchParams(location.search);
const kind = params.has('native') ? 'noteboard' : 'markdown';
const mode = params.has('lazy') ? 'source' : 'visual';
const key = 'untitled:source-mode-viewport';
const displayName = kind === 'noteboard' ? '定位验证.nb' : '定位验证.md';
const paragraphs = Array.from({ length: 120 }, (_, i) => `段落 TARGET-${String(i).padStart(3, '0')}`);
const rows = Array.from({ length: 120 }, (_, i) => `| ${i} | 文本 | 文本 | 单元格 CELL-${String(i).padStart(3, '0')} |`);
const table = ['| 行 | A | B | C |', '| --- | --- | --- | --- |', ...rows].join('\n');
const source = [
  ...paragraphs.slice(0, 60),
  kind === 'noteboard' ? `::: table\n${table}\n:::` : table,
  '::: fold "标题"\n正文 DISCLOSURE-TARGET\n:::',
  '$$\na+b+c+d\n$$',
  ...paragraphs.slice(60),
].join('\n\n');
const content = kind === 'noteboard' ? encodeNativeDocument(parseNativeAuthoring(source, '').document, { authoring: { version: 1, source } }) : source;
applyTheme('chen-guang');
applyTypography(useSettingsStore.getState().settings.typography);
useDocumentStore.getState().upsertFromPayload({ key, displayName, dirPath: '', kind, language: 'markdown', content, encoding: 'utf8', eol: 'lf', size: content.length, mtime: 0, readonly: false });
useWindowStore.getState().openTab({ key, displayName, path: null, kind, language: 'markdown', isDirty: false, isPreview: false, viewMode: mode, externalStatus: null, isDetached: false });
document.body.style.cssText = 'margin:0;height:100vh';
const root = document.getElementById('root')!;
root.style.height = '100%';
createRoot(root).render(<TooltipProvider><TipTapEditor docKey={key}/></TooltipProvider>);

Object.assign(window, { sourceViewportQA: {
  setTableScroll() { setDocumentTableReadingMode(getMdTipTapEditor(key)!, 'scroll'); },
  select(marker: string, offset: number, anchorMarker = marker) {
    const view = getMdSourceView(key)!;
    const text = view.state.doc.toString();
    const head = text.indexOf(marker), anchor = text.indexOf(anchorMarker);
    if (head < 0 || anchor < 0) throw new Error(`Missing source anchor ${marker}`);
    view.dispatch({ selection: { anchor: anchor + offset, head: head + offset }, scrollIntoView: true });
    view.focus();
  },
  position() {
    const editor = getMdTipTapEditor(key)!, view = editor.view;
    const { selection } = editor.state;
    const owner = view.dom.closest<HTMLElement>('[data-editor-scroll]')!;
    const active = document.activeElement;
    const formula = active instanceof HTMLTextAreaElement && active.matches('[aria-label="块公式源码"]') ? active : null;
    const rect = formula ? formula.getBoundingClientRect() : view.coordsAtPos(selection.head);
    const cell = view.domAtPos(selection.head).node.parentElement?.closest('td');
    const table = cell?.closest('.tableWrapper');
    const viewport = owner.getBoundingClientRect();
    return {
      distance: (rect.top + rect.bottom) / 2 - viewport.top - owner.clientHeight / 2,
      visible: rect.top >= viewport.top && rect.bottom <= viewport.bottom,
      localVisible: !table || view.dom.dataset.tableReading !== 'scroll' || (rect.top >= table.getBoundingClientRect().top && rect.bottom <= table.getBoundingClientRect().bottom),
      top: owner.scrollTop,
      max: owner.scrollHeight - owner.clientHeight,
      parentText: selection.$head.parent.textContent,
      reversed: selection.anchor > selection.head,
      focused: active === view.dom || !!formula,
      cell: !!cell,
      disclosureOpen: view.dom.querySelector('.nb-disclosure')?.getAttribute('data-open') === 'true',
      formulaCaret: formula?.selectionStart,
      bodyUnchanged: useDocumentStore.getState().getDocument(key)?.content === content,
      dirty: useDocumentStore.getState().getDocument(key)?.isDirty,
    };
  },
} });
