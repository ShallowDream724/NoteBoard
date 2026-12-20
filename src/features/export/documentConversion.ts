import { convertFileSrc } from '@tauri-apps/api/core';
import type { ExportDocument, ExportInputFormat, ExportSnapshot } from './model';
import type { RichExportSummary } from './richProjection';
import type { JSONContent } from '@tiptap/core';
import type { DiagramRequest } from './diagramRendering';
import { validateDocumentImageAsset } from '../../core/documentImageSource';
import type { NativeCopyDestination } from './nativeDocumentCopy';

interface ConversionOptions {
  signal?: AbortSignal;
  inputFormat?: ExportInputFormat;
  imageSources?: Array<[string, string]>;
  nativeCopy?: NativeCopyDestination;
  omitAnnotations?: boolean;
}

/** One conversion per disposable worker; closing the dialog immediately releases its heap. */
function convert<T>(markdown: string | JSONContent, title: string, directory: string,
  format: 'html' | 'standalone-html' | 'pandoc' | 'md' | 'noteboard' | 'summary',
  { signal, ...options }: ConversionOptions): Promise<T> {
  signal?.throwIfAborted();
  return new Promise((resolve, reject) => {
    const worker = new Worker(new URL('./documentWorker.ts', import.meta.url), { type: 'module' });
    const rendering = new AbortController();
    let closed = false;
    const close = () => {
      if (closed) return false;
      closed = true; rendering.abort(); worker.terminate(); signal?.removeEventListener('abort', abort);
      worker.onmessage = null; worker.onerror = null; worker.onmessageerror = null;
      return true;
    };
    const fail = (error: unknown) => { if (close()) reject(error); };
    const abort = () => fail(signal?.reason ?? new DOMException('Aborted', 'AbortError'));
    signal?.addEventListener('abort', abort, { once: true });
    worker.onmessage = ({ data }: MessageEvent<{ type: 'assets'; paths: string[]; references?: string[] } | { type: 'diagrams'; requests: DiagramRequest[] } | { type: 'result'; result: T } | { type: 'error'; error: string }>) => {
      if (closed) return;
      if (data.type === 'assets') {
        if (data.paths.some((path, index) => !validateDocumentImageAsset(path, data.references?.[index] ?? path, directory))) {
          fail(new Error('网络共享图片未获准自动加载')); return;
        }
        if (format === 'standalone-html') {
          void import('./portableHtmlAssets').then(({ portableHtmlAssetUrls }) => portableHtmlAssetUrls(data.paths, rendering.signal, { references: data.references, directory }))
            .then(urls => { if (!closed) worker.postMessage({ type: 'asset-urls', urls }); }).catch(fail);
        } else {
          try {
            // A new preview must reload assets written in place since the last preview.
            const assetVersion = crypto.randomUUID();
            const urls = data.paths.map(path => `${convertFileSrc(path)}?preview=${assetVersion}`);
            worker.postMessage({ type: 'asset-urls', urls });
          } catch (error) { fail(error); }
        }
      } else if (data.type === 'diagrams') {
        void import('./renderDiagrams').then(({ renderExportDiagrams }) => renderExportDiagrams(data.requests, rendering.signal))
          .then(results => { if (!closed) worker.postMessage({ type: 'diagram-results', results }); }).catch(fail);
      } else if (data.type === 'error') fail(new Error(data.error));
      else if (data.type === 'result' && close()) resolve(data.result);
    };
    worker.onerror = event => fail(new Error(event.message || '文档转换失败'));
    worker.onmessageerror = () => fail(new Error('无法读取转换结果'));
    try { worker.postMessage({ type: 'convert', markdown, title, directory, format, ...options }); } catch (error) { fail(error); }
  });
}

export async function prepareDocument(content: string | JSONContent, title: string, directory: string, signal?: AbortSignal, inputFormat?: ExportInputFormat, omitAnnotations?: boolean): Promise<ExportDocument> {
  const result = await convert<Pick<ExportDocument, 'html' | 'items' | 'markdown' | 'richSummary'>>(
    content, title, directory, 'html', { signal, inputFormat, omitAnnotations });
  return { ...result, title, baseDirectory: directory };
}
export function preparePandoc(markdown: string | JSONContent, signal?: AbortSignal, inputFormat?: ExportInputFormat, directory = '', omitAnnotations?: boolean) {
  return convert<string>(markdown, '', directory, 'pandoc', { signal, inputFormat, omitAnnotations });
}
export function prepareSummary(snapshot: ExportSnapshot, signal: AbortSignal) {
  return convert<RichExportSummary>(snapshot.source, '', '', 'summary',
    { signal, inputFormat: snapshot.inputFormat, omitAnnotations: snapshot.omitAnnotations });
}
export function prepareTextExport(content: string | JSONContent, format: 'md' | 'noteboard', directory: string, signal?: AbortSignal, inputFormat?: ExportInputFormat, imageSources?: Array<[string, string]>, nativeCopy?: NativeCopyDestination, omitAnnotations?: boolean) {
  return convert<string>(content, '', directory, format, { signal, inputFormat, imageSources, nativeCopy, omitAnnotations });
}
export function prepareHtmlExport(content: string | JSONContent, title: string, directory: string, signal?: AbortSignal, inputFormat?: ExportInputFormat, omitAnnotations?: boolean) {
  return convert<string>(content, title, directory, 'standalone-html', { signal, inputFormat, omitAnnotations });
}
