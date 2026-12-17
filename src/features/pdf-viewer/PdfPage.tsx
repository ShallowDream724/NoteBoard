import { useEffect, useRef, useState } from 'react';
import type { CSSProperties, RefObject } from 'react';
import type { PDFDocumentProxy, PDFPageProxy } from 'pdfjs-dist';
import { TextLayer } from '../../core/pdf/pdfRuntime';
import { PdfSurface, type PdfDrawQueue } from '../../core/pdf/PdfSurface';
import { validPageSize, type PdfPageLayout, type PdfPageSize } from './pdfPageLayout';

function PageText({ page }: { page: PDFPageProxy }) {
  const text = useRef<HTMLDivElement>(null);
  useEffect(() => {
    // Percentages inherit the PDF scale. Keep the DOM and selection across zooms.
    const host = text.current!;
    let layer: TextLayer | undefined;
    try {
      layer = new TextLayer({ textContentSource: page.streamTextContent(), container: host, viewport: page.getViewport({ scale: 1 }) });
      void layer.render().catch(() => {});
    } catch { /* The rendered page is still readable. */ }
    return () => { layer?.cancel(); host.replaceChildren(); };
  }, [page]);
  return <div className="nb-pdf-text-layer" ref={text} />;
}

export function PdfPage({ pdf, number, rect, pixelRatioLimit, queue, measured, scroller }: {
  pdf: PDFDocumentProxy;
  number: number;
  rect: ReturnType<PdfPageLayout['pageRect']>;
  pixelRatioLimit: number;
  queue: PdfDrawQueue;
  measured: (page: number, size: PdfPageSize) => void;
  scroller: RefObject<HTMLDivElement | null>;
}) {
  const [page, setPage] = useState<PDFPageProxy | null>(null);
  const [failed, setFailed] = useState(false);

  useEffect(() => {
    let disposed = false;
    let current: PDFPageProxy | undefined;
    void pdf.getPage(number).then(result => {
      if (disposed) return;
      current = result;
      const { width, height } = result.getViewport({ scale: 1 });
      if (!validPageSize({ width, height })) throw new Error('页面尺寸无效。');
      measured(number, { width, height });
      setPage(result);
    }).catch(() => { if (!disposed) setFailed(true); });
    return () => {
      disposed = true;
      current?.cleanup();
    };
  }, [measured, number, pdf]);

  const style = { left: rect.left, top: rect.top, width: rect.width, height: rect.height,
    '--total-scale-factor': rect.scale * (page?.userUnit ?? 1) } as CSSProperties;

  return <div className="nb-pdf-sheet" style={style} data-page-number={number}>
    {page && <>
      <PdfSurface page={page} number={number} scale={rect.scale} pixelRatioLimit={pixelRatioLimit} queue={queue} scroller={scroller} />
      <PageText page={page} />
    </>}
    {failed && <div className="nb-pdf-page-error" role="alert">无法读取此页面。</div>}
  </div>;
}
