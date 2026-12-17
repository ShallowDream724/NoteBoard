import { useEffect, useState } from 'react';
import type { ExportDocument, ExportSnapshot } from './model';
import type { RichExportSummary } from './richProjection';
import { prepareDocument, prepareSummary } from './documentConversion';

type Preview = typeof import('./PdfPreview').PdfPreview;
interface Prepared {
  snapshot: ExportSnapshot;
  document?: ExportDocument;
  preview?: Preview;
  summary?: RichExportSummary;
}

/** Only the immutable capture is shared by every format. Switching before PDF
 * preparation completes cancels the worker, including any diagram rendering. */
export function useExportPreparation(snapshot: ExportSnapshot | null, format: string) {
  const [prepared, setPrepared] = useState<Prepared>();
  const [error, setError] = useState('');
  const cached = prepared?.snapshot === snapshot ? prepared : undefined;
  const mode = format === 'pdf' ? 'print' : format === 'noteboard' ? 'copy' : 'summary';
  const ready = mode === 'copy' || Boolean(mode === 'print' ? cached?.document : cached?.summary);
  useEffect(() => {
    setError('');
    if (!snapshot || ready) return;
    const controller = new AbortController();
    const { signal } = controller;
    const prepare = async (): Promise<Prepared> => {
      if (mode === 'summary') return { snapshot, summary: await prepareSummary(snapshot, signal) };
      const [document, { PdfPreview }] = await Promise.all([
        prepareDocument(snapshot.source, snapshot.title, snapshot.baseDirectory, signal, snapshot.inputFormat, snapshot.omitAnnotations),
        import('./PdfPreview'),
      ]);
      return { snapshot, document, preview: PdfPreview, summary: document.richSummary };
    };
    void prepare().then(value => {
      if (!signal.aborted) setPrepared(value);
    }).catch(reason => {
      if (signal.aborted) return;
      controller.abort();
      setError(String(reason));
    });
    return () => controller.abort();
  }, [snapshot, mode, ready]);
  return { document: cached?.document ?? null, PdfPreview: cached?.preview, summary: cached?.summary,
    error, loading: !!snapshot && !ready && !error };
}
