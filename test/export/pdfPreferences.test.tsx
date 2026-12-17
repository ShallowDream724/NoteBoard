import { act } from 'react';
import { createRoot } from 'react-dom/client';
import { beforeEach, expect, it, vi } from 'vitest';
import type { ExportSettings } from '../../src/core/ipc/types';
import { DEFAULT_PDF, paperSize } from '../../src/features/export/model';
import { pdfFontStack, restorePdfOptions } from '../../src/features/export/pdfPreferences';
import { usePdfOptions } from '../../src/features/export/usePdfOptions';
import { DraftNumberField } from '../../src/features/export/DraftNumberField';

const saved = vi.hoisted(() => ({ export: undefined as ExportSettings | undefined, write: vi.fn() }));
vi.mock('../../src/stores/settingsStore', () => ({ useSettingsStore: { getState: () => ({ settings: { export: saved.export }, setExport: saved.write }) } }));
Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

beforeEach(() => {
  saved.export = undefined;
  saved.write.mockReset().mockImplementation(async (patch: Partial<ExportSettings>) => {
    saved.export = { pandocPath: '', ...saved.export, ...patch, pdf: { ...saved.export?.pdf, ...patch.pdf } };
  });
});

it('restores every reusable page choice with fresh document-specific state', () => {
  const preferences = {
    paper: 'Letter', landscape: true, marginMm: 22, horizontalMarginMm: 18,
    fontFamily: '宋体', fontPt: 16, lineHeight: 1.8, paragraphSpacingEm: 1.2, pageNumbers: false,
    pageNumberPosition: 'top-right', pageNumberStyle: 'total',
  };
  const result = restorePdfOptions({ ...preferences, items: { privateTable: 'wrap' }, acceptedReceipt: 'previous-receipt' });
  expect(result).toEqual({ ...preferences, items: {} });
  expect(result.items).not.toBe(DEFAULT_PDF.items);
  expect(restorePdfOptions(undefined)).toEqual(DEFAULT_PDF);
});

it('falls back for invalid values without discarding valid preferences', () => {
  expect(restorePdfOptions({ paper: 'toString', landscape: 'yes', marginMm: -1, horizontalMarginMm: 41,
    fontFamily: 'bad\nname', fontPt: Infinity, lineHeight: NaN, paragraphSpacingEm: null, pageNumbers: 1,
    pageNumberPosition: 'middle', pageNumberStyle: 'total',
  })).toEqual({ ...DEFAULT_PDF, pageNumberStyle: 'total' });
  expect(restorePdfOptions([])).toEqual(DEFAULT_PDF);
});

it.each([
  ['A3', 297, 420], ['B4', 250, 353], ['B5', 176, 250], ['JIS-B5', 182, 257], ['Letter', 215.9, 279.4],
])('restores %s sheets and rotates the page without changing the default dimensions', (paper, w, h) => {
  expect(paperSize(restorePdfOptions({ paper, landscape: true }))).toEqual([h, w]);
  expect(paperSize(restorePdfOptions({ paper }))).toEqual([w, h]);
});

it('keeps family names as one CSS string, with a reset back to the document font', () => {
  expect(pdfFontStack('A", serif, "B')).toBe('"A\\", serif, \\"B", var(--export-body-font, sans-serif)');
  expect(pdfFontStack('')).toBe('');
  expect(pdfFontStack('x'.repeat(129))).toBe('');
});

it('saves committed edits only, keeps an open session stable, and restores the latest defaults on reopening', async () => {
  saved.export = { pandocPath: 'pandoc.exe', pdf: { fontPt: 13 } };
  const host = document.createElement('div'); document.body.append(host);
  let root = createRoot(host), state!: ReturnType<typeof usePdfOptions>;
  const onError = vi.fn();
  function Harness() {
    state = usePdfOptions(onError);
    return <DraftNumberField label="正文字号" value={state.options.fontPt} min={8} max={24} step={0.5}
      onCommit={value => state.updatePage('fontPt', value)}/>;
  }
  try {
    await act(async () => root.render(<Harness/>));
    expect(state.options.fontPt).toBe(13);
    expect(saved.write).not.toHaveBeenCalled();
    const initial = state.options;
    saved.export = { pandocPath: 'new-pandoc.exe', pdf: { fontPt: 20, landscape: true, marginMm: 24 } };
    await act(async () => root.render(<Harness/>));
    expect(state.options).toBe(initial); // A foreign setting does not queue a new PDF revision.
    const input = host.querySelector('input')!;
    input.focus();
    await act(async () => {
      Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value')!.set!.call(input, '16');
      input.dispatchEvent(new Event('input', { bubbles: true }));
    });
    expect(saved.write).not.toHaveBeenCalled();
    await act(async () => input.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true })));
    expect(saved.write).toHaveBeenCalledExactlyOnceWith({ pdf: { fontPt: 16 } });
    expect(saved.export).toEqual({ pandocPath: 'new-pandoc.exe', pdf: { fontPt: 16, landscape: true, marginMm: 24 } });
    await act(async () => { state.updatePage('fontPt', 16); state.updateItem('table-1', 'wrap'); });
    expect(saved.write).toHaveBeenCalledTimes(1);
    expect(state.options.items).toEqual({ 'table-1': 'wrap' });
    await act(async () => root.unmount());
    root = createRoot(host);
    await act(async () => root.render(<Harness/>));
    expect(state.options).toMatchObject({ fontPt: 16, landscape: true, marginMm: 24, items: {} });
    expect(saved.write).toHaveBeenCalledTimes(1);
    expect(onError).not.toHaveBeenCalled();
  } finally { await act(async () => root.unmount()); host.remove(); }
});

it('reports a failed preference save while leaving the current preview editable', async () => {
  saved.write.mockRejectedValue(new Error('disk full'));
  const host = document.createElement('div'), root = createRoot(host), onError = vi.fn();
  let state!: ReturnType<typeof usePdfOptions>;
  function Harness() { state = usePdfOptions(onError); return null; }
  await act(async () => root.render(<Harness/>));
  await act(async () => state.updatePage('paper', 'Letter'));
  expect(state.options.paper).toBe('Letter');
  expect(onError).toHaveBeenCalledWith(new Error('disk full'));
  await act(async () => root.unmount());
});

it('resets page defaults atomically without erasing session overrides or the Pandoc path', async () => {
  saved.export = { pandocPath: 'custom.exe', pdf: { fontFamily: '宋体', fontPt: 14 } };
  const root = createRoot(document.createElement('div'));
  let state!: ReturnType<typeof usePdfOptions>;
  function Harness() { state = usePdfOptions(vi.fn()); return null; }
  await act(async () => root.render(<Harness/>));
  await act(async () => { state.updateItem('table-1', 'columns'); state.resetPage(); });
  expect(state.options).toEqual({ ...DEFAULT_PDF, items: { 'table-1': 'columns' } });
  expect(saved.write).toHaveBeenCalledTimes(1);
  expect(saved.export?.pdf).not.toHaveProperty('items');
  expect(saved.export).toMatchObject({ pandocPath: 'custom.exe', pdf: { fontFamily: '', fontPt: 10.5 } });
  await act(async () => root.unmount());
});
