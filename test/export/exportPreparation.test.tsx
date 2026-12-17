import { act } from 'react';
import { createRoot } from 'react-dom/client';
import { expect, it, vi } from 'vitest';
import { useExportPreparation } from '../../src/features/export/useExportPreparation';

const conversion = vi.hoisted(() => ({ prepareDocument: vi.fn(), prepareSummary: vi.fn() }));
vi.mock('../../src/features/export/documentConversion', () => conversion);
vi.mock('../../src/features/export/PdfPreview', () => ({ PdfPreview: () => null }));
Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

it('drops stale PDF preparation, shares one summary across text formats and reuses completed print HTML', async () => {
  const root = createRoot(document.createElement('div'));
  const snapshot = { title: '草稿.md', baseDirectory: '', source: 'unsaved', inputFormat: 'markdown' as const };
  let current!: ReturnType<typeof useExportPreparation>;
  function Harness({ format }: { format: string }) { current = useExportPreparation(snapshot, format); return null; }
  let finish!: (value: unknown) => void;
  conversion.prepareDocument.mockImplementationOnce(() => new Promise(resolve => { finish = resolve; }));
  conversion.prepareSummary.mockResolvedValue({ grids: 1 });
  await act(async () => root.render(<Harness format="pdf"/>));
  const first = conversion.prepareDocument.mock.calls[0];
  expect(first[0]).toBe('unsaved');
  expect(current.loading).toBe(true);
  await act(async () => root.render(<Harness format="md"/>));
  expect(first[3].aborted).toBe(true);
  await act(async () => finish({ html: 'stale', richSummary: { grids: 0 } }));
  await act(async () => root.render(<Harness format="docx"/>));
  expect(current.document).toBeNull();
  expect(current.summary).toEqual({ grids: 1 });
  expect(conversion.prepareSummary).toHaveBeenCalledTimes(1);
  conversion.prepareDocument.mockResolvedValue({ html: 'fresh', richSummary: { grids: 1 } });
  await act(async () => root.render(<Harness format="pdf"/>));
  await vi.waitFor(() => expect(current.document?.html).toBe('fresh'));
  await act(async () => root.render(<Harness format="html5"/>));
  await act(async () => root.render(<Harness format="pdf"/>));
  expect(conversion.prepareDocument).toHaveBeenCalledTimes(2);
  expect(conversion.prepareSummary).toHaveBeenCalledTimes(1);
  await act(async () => root.unmount());
});

it('invalidates the print preview and summary when the annotation preference changes', async () => {
  const root = createRoot(document.createElement('div'));
  const capture = { title: '草稿.nb', baseDirectory: '', source: 'unsaved', inputFormat: 'noteboard' as const };
  const withoutNotes = { ...capture, omitAnnotations: true };
  let current!: ReturnType<typeof useExportPreparation>;
  let finish!: (value: unknown) => void;
  function Harness({ omit }: { omit: boolean }) { current = useExportPreparation(omit ? withoutNotes : capture, 'pdf'); return null; }
  conversion.prepareDocument
    .mockResolvedValueOnce({ html: 'with notes', richSummary: { annotations: 2 } })
    .mockImplementationOnce(() => new Promise(resolve => { finish = resolve; }));
  await act(async () => root.render(<Harness omit={false}/>));
  expect(current.document?.html).toBe('with notes');
  expect(current.summary?.annotations).toBe(2);
  await act(async () => root.render(<Harness omit/>));
  expect(conversion.prepareDocument.mock.lastCall?.[5]).toBe(true);
  expect(current.document).toBeNull();
  expect(current.summary).toBeUndefined();
  await act(async () => finish({ html: 'without notes', richSummary: { annotations: 0 } }));
  expect(current.document?.html).toBe('without notes');
  expect(current.summary?.annotations).toBe(0);
  await act(async () => root.unmount());
});
