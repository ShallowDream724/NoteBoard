import { installWorkerDocumentDom } from '../../core/workerDocumentDom';
import type { ExportDocument, ExportInputFormat } from './model';
import type { JSONContent } from '@tiptap/core';
import type { DiagramRenderer, DiagramResult } from './diagramRendering';
import type { NativeCopyDestination } from './nativeDocumentCopy';

installWorkerDocumentDom();

type Request = { type: 'convert'; markdown: string | JSONContent; title: string; directory: string; format: 'html' | 'standalone-html' | 'pandoc' | 'md' | 'noteboard' | 'summary'; inputFormat?: ExportInputFormat; imageSources?: Array<[string, string]>; nativeCopy?: NativeCopyDestination; omitAnnotations?: boolean }
  | { type: 'asset-urls'; urls: string[] } | { type: 'diagram-results'; results: DiagramResult[] };
let started = false;
let receiveAssetUrls: ((urls: string[]) => void) | undefined;
let receiveDiagrams: ((results: DiagramResult[]) => void) | undefined;
self.onmessage = async ({ data }: MessageEvent<Request>) => {
  if (data.type === 'asset-urls') { const receive = receiveAssetUrls; receiveAssetUrls = undefined; receive?.(data.urls); return; }
  if (data.type === 'diagram-results') { const receive = receiveDiagrams; receiveDiagrams = undefined; receive?.(data.results); return; }
  if (started) return;
  started = true;
  try {
    const nativeSource = typeof data.markdown === 'string' && data.inputFormat === 'noteboard' ? data.markdown : undefined;
    if (nativeSource !== undefined && data.format === 'noteboard' && data.nativeCopy) {
      const { prepareNativeDocumentCopy } = await import('./nativeDocumentCopy');
      const result = prepareNativeDocumentCopy(nativeSource, data.directory, data.nativeCopy);
      self.postMessage({ type: 'result', result });
      return;
    }
    const nativeFile = nativeSource === undefined ? undefined : (await import('../../core/nativeDocument')).decodeNativeFile(nativeSource);
    let content = nativeFile?.document ?? data.markdown;
    if (data.omitAnnotations && data.format !== 'noteboard') {
      const { withoutAnnotations } = await import('./withoutAnnotations');
      const document = typeof content === 'string'
        ? (await import('../editor-md/documentExtensions')).parseMarkdownDocument(content).toJSON()
        : content;
      content = withoutAnnotations(document);
    }
    if (data.format === 'md' || data.format === 'noteboard' || data.format === 'summary') {
      const json = typeof content !== 'string' ? content
        : (await import('../editor-md/documentExtensions')).parseMarkdownDocument(content).toJSON();
      if (data.format === 'summary') {
        const { indexRichContent } = await import('./richProjection');
        self.postMessage({ type: 'result', result: indexRichContent(json).summary });
        return;
      }
      const { rebaseDocumentReferences } = await import('../../core/documentReferences');
      rebaseDocumentReferences(json, data.directory);
      if (data.imageSources?.length) {
        const references = new Map(data.imageSources), { visitNativeDocument } = await import('../../core/nativeDocument');
        visitNativeDocument(json, node => { if (node.type === 'image' && node.attrs && typeof node.attrs.src === 'string' && references.has(node.attrs.src)) node.attrs.src = references.get(node.attrs.src); });
      }
      const result = data.format === 'md'
        ? (await import('./portableMarkdown')).portableMarkdown(json)
        : (await import('../../core/nativeDocument')).encodeNativeDocument(json, nativeFile?.metadata);
      self.postMessage({ type: 'result', result });
      return;
    }
    if (data.format === 'pandoc') {
      const { pandocSource } = await import('./pandocDocument');
      const source = typeof content === 'string' ? content
        : (await import('../editor-md/documentExtensions')).documentParser().schema.nodeFromJSON(content);
      self.postMessage({ type: 'result', result: pandocSource(source, data.directory) });
      return;
    }
    const snapshot = typeof content === 'string' ? { markdown: content, doc: null }
      : { markdown: '', doc: (await import('../editor-md/documentExtensions')).documentParser().schema.nodeFromJSON(content) };
    const [{ renderDocument }, { renderMathMarkup }] = await Promise.all([import('./renderDocument'), import('../editor-md/mathEngine')]);
    const diagrams: DiagramRenderer = requests => new Promise(resolve => { receiveDiagrams = resolve; self.postMessage({ type: 'diagrams', requests }); });
    const assetUrls = (paths: string[], references?: string[]) => new Promise<string[]>(resolve => { receiveAssetUrls = resolve; self.postMessage({ type: 'assets', paths, references }); });
    if (data.format === 'standalone-html') {
      const { standaloneHtml } = await import('./standaloneHtml');
      const result = await renderDocument(snapshot.markdown, data.title, data.directory, undefined, snapshot.doc, renderMathMarkup, assetUrls, 'html', diagrams);
      self.postMessage({ type: 'result', result: await standaloneHtml(result.html, data.title) });
      return;
    }
    const result = await renderDocument(snapshot.markdown, data.title, data.directory, undefined, snapshot.doc, renderMathMarkup,
      assetUrls, 'print', diagrams);
    const { html, items, richSummary }: ExportDocument = result;
    self.postMessage({ type: 'result', result: { html, items, richSummary, markdown: snapshot.markdown } });
  } catch (error) { self.postMessage({ type: 'error', error: error instanceof Error ? error.message : String(error) }); }
};
