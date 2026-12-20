import { useEffect, useLayoutEffect, useMemo, useRef, useState, type RefObject } from 'react';
import { createPortal } from 'react-dom';
import { AlertCircle, Minus, Plus } from 'lucide-react';
import { useVirtualizer } from '@tanstack/react-virtual';
import type { PDFDocumentProxy, PDFDocumentLoadingTask, PDFPageProxy } from 'pdfjs-dist';
import { getDocument } from '../../core/pdf/pdfRuntime';
import { usePdfDeviceRatio } from '../../core/pdf/pdfRaster';
import { PdfDrawQueue, PdfSurface } from '../../core/pdf/PdfSurface';
import { MAX_PREVIEW_ZOOM, MIN_PREVIEW_ZOOM, usePreviewZoom } from './usePreviewZoom';
import { diagramPreviewIssues, type ItemLocation, type LayoutIssue, type PdfReceipt } from './model';
import { NativePdfRange } from './nativePdfRange';

function Page({ pdf, index, width, ratio, locations, selected, onSelect, issues, diagramNotices, queue, scroll }: {
  queue: PdfDrawQueue; scroll: RefObject<HTMLDivElement | null>;
  pdf: PDFDocumentProxy; index: number; width: number; ratio: number; locations: ItemLocation[]; selected?: string; onSelect?: (id: string) => void; issues?: ReadonlySet<string>;
  diagramNotices: ReadonlyMap<string, LayoutIssue>;
}) {
  const [page, setPage] = useState<PDFPageProxy | null>(null);
  useEffect(() => {
    let disposed = false, current: PDFPageProxy | undefined;
    void pdf.getPage(index + 1).then(value => {
      if (!disposed) { current = value; setPage(value); }
    }).catch(() => { if (!disposed) setPage(null); });
    return () => { disposed = true; current?.cleanup(); };
  }, [pdf, index]);
  if (!page) return null;
  const scale = width / page.getViewport({ scale: 1 }).width;
  const view = page.getViewport({ scale });
  const regions = locations.map(location => {
    const [x1, y1] = view.convertToViewportPoint(location.rect[0], location.rect[1]);
    const [x2, y2] = view.convertToViewportPoint(location.rect[2], location.rect[3]);
    return { id: location.id, left: Math.min(x1, x2), top: Math.min(y1, y2), width: Math.abs(x2 - x1), height: Math.abs(y2 - y1) };
  }).sort((a, b) => b.width * b.height - a.width * a.height);
  return <div style={{ position: 'relative', width: Math.round(width * ratio) / ratio, height: Math.round(view.height * ratio) / ratio, background: 'white', boxShadow: '0 2px 12px #0002' }}>
    <PdfSurface page={page} scale={scale} number={index + 1} pixelRatioLimit={ratio} queue={queue} scroller={scroll} />
    {regions.map((region, index) => {
      const key = `${region.id}:${index}`;
      const notice = diagramNotices.get(region.id);
      if (notice) return <details key={key} className="export-diagram-notice"
        style={{ top: region.top, right: Math.max(4, width - region.left - region.width) }}>
        <summary><AlertCircle size={14} aria-hidden="true"/>图中文字较小</summary>
        <p>{notice.message}</p>
      </details>;
      return <button key={key} className={'export-item-region' + (selected === region.id ? ' selected' : '') + (issues?.has(region.id) ? ' has-error' : '')}
        aria-label={region.id.startsWith('table') ? '调整此表格' : region.id.startsWith('diagram-') ? '查看图表提示' : '调整此公式'} title="点击调整" onClick={() => onSelect?.(region.id)}
        style={{ position: 'absolute', left: region.left, top: region.top, width: region.width, height: Math.max(18, region.height) }}/>;
    })}
  </div>;
}
const EMPTY_LOCATIONS: ItemLocation[] = [];

export function PdfPreview({ bytes, receipt, onSettled, selected, navigation, onSelect, issues, tools }: {
  tools?: HTMLElement | null;
  bytes?: Uint8Array; receipt?: PdfReceipt; onSettled?: (receipt: PdfReceipt, error?: string) => void; selected?: string; navigation?: { id: string; serial: number }; onSelect?: (id: string) => void; issues?: ReadonlySet<string>;
}) {
  const [loaded, setLoaded] = useState<{ pdf: PDFDocumentProxy; width: number; height: number; key: string; receipt?: PdfReceipt; task: PDFDocumentLoadingTask } | null>(null);
  const tasks = useRef(new Set<PDFDocumentLoadingTask>());
  const displayed = useRef<PDFDocumentLoadingTask | null>(null);
  const [error, setError] = useState('');
  const scroll = useRef<HTMLDivElement>(null);
  const ratio = usePdfDeviceRatio();
  const documentKey = receipt ? `${receipt.id}:${receipt.revision}` : 'bytes';
  useEffect(() => {
    const fail = (error: unknown) => { if (!disposed) { setError(String(error)); if (receipt) onSettled?.(receipt, String(error)); } };
    const range = receipt ? new NativePdfRange(receipt, error => { fail(error); void task.destroy(); }) : undefined;
    const task = getDocument(range ? { range, rangeChunkSize: 65536, disableAutoFetch: true, disableStream: true, useSystemFonts: true } : { data: bytes!.slice(), useSystemFonts: true });
    tasks.current.add(task);
    let disposed = false, published = false;
    void task.promise.then(async pdf => {
      const first = await pdf.getPage(1), viewport = first.getViewport({ scale: 1 });
      if (!disposed) {
        published = true;
        const previous = displayed.current; displayed.current = task;
        setLoaded({ pdf, width: viewport.width, height: viewport.height, key: documentKey, receipt, task }); setError('');
        // Release the old native reader before allowing the next revision to
        // prune its file. Retained canvases alone do not establish ownership.
        if (previous && tasks.current.delete(previous)) await previous.destroy();
        if (!disposed && receipt) onSettled?.(receipt);
      }
    }).catch(fail);
    // Keep the previous page geometry and canvas until the new PDF is ready.
    return () => { disposed = true; if (!published && tasks.current.delete(task)) { range?.abort(); void task.destroy(); } };
  }, [bytes, receipt, documentKey, onSettled]);
  useEffect(() => { const live = tasks.current; return () => { live.forEach(task => { void task.destroy(); }); live.clear(); }; }, []);
  const locations = useMemo(() => {
    const pages = new Map<number, ItemLocation[]>();
    for (const location of loaded?.receipt?.locations ?? []) { const page = pages.get(location.page) ?? []; page.push(location); pages.set(location.page, page); }
    return pages;
  }, [loaded]);
  const diagramNotices = useMemo(() => new Map(diagramPreviewIssues(loaded?.receipt).map(issue => [issue.id, issue])), [loaded?.receipt]);
  // The previous document stays visible while an updated PDF is loading.
  const outsideNumbers = loaded?.receipt?.pageNumbers === false;
  const { width, stride: pageStride, zoom, scaleAt } = usePreviewZoom(scroll,
    loaded ? loaded.height / loaded.width : 297 / 210, outsideNumbers ? 36 : 20, loaded?.pdf.numPages ?? 0);
  const currentPage = useRef(1);
  const queue = useMemo(() => new PdfDrawQueue(() => currentPage.current), []);
  const virtual = useVirtualizer({ count: loaded?.pdf.numPages ?? 0, getScrollElement: () => scroll.current, estimateSize: () => pageStride, overscan: 1 });
  useLayoutEffect(() => { virtual.measure(); }, [pageStride, virtual]);
  const navigated = useRef<typeof navigation>(undefined);
  useEffect(() => {
    if (!navigation?.id || !loaded || loaded.key !== documentKey || navigation === navigated.current) return;
    navigated.current = navigation;
    const location = receipt?.locations.find(location => location.id === navigation.id);
    if (location) virtual.scrollToOffset(Math.max(0, (location.page - 1) * pageStride + (loaded.height - location.rect[3]) * width / loaded.width - 50));
  }, [navigation, receipt, loaded, documentKey, virtual, pageStride, width]);
  return <div ref={scroll} className="export-preview" role="region" tabIndex={0} aria-label="PDF 预览"
    onScroll={event => { currentPage.current = 1 + Math.floor(event.currentTarget.scrollTop / pageStride); }}
    onPointerDown={event => {
      if (!(event.target instanceof Element && event.target.closest('button, summary'))) event.currentTarget.focus({ preventScroll: true });
    }}
    onWheelCapture={event => {
      // A wheel over the page belongs to its native scroller, not a previously
      // focused settings field. Preserve browser pixel/line deltas and momentum.
      if (!event.ctrlKey && !event.metaKey && !event.currentTarget.contains(document.activeElement)) event.currentTarget.focus({ preventScroll: true });
    }}>
    {tools && loaded && createPortal(<div className="export-zoom" role="group" aria-label="预览缩放">
      <button className="export-icon" aria-label="缩小预览" title="缩小预览" disabled={zoom <= MIN_PREVIEW_ZOOM} onClick={() => scaleAt(zoom / 1.2)}><Minus size={15} /></button>
      <button className="export-icon" aria-label="恢复预览宽度" title="恢复预览宽度 (Ctrl+0)" onClick={() => scaleAt(1)}>{Math.round(zoom * 100)}%</button>
      <button className="export-icon" aria-label="放大预览" title="放大预览" disabled={zoom >= MAX_PREVIEW_ZOOM} onClick={() => scaleAt(zoom * 1.2)}><Plus size={15} /></button>
    </div>, tools)}
    {error && <p role="alert">{error}</p>}
    <div style={{ height: pageStride * (loaded?.pdf.numPages ?? 0), position: 'relative', width, margin: '20px auto' }}>
      {loaded && virtual.getVirtualItems().map(item => <div key={item.key} style={{ position: 'absolute', top: item.start, left: 0 }}>
        <Page pdf={loaded.pdf} index={item.index} width={width} ratio={ratio} queue={queue} scroll={scroll} locations={locations.get(item.index + 1) ?? EMPTY_LOCATIONS} selected={selected} onSelect={onSelect} issues={loaded.key === documentKey ? issues : undefined} diagramNotices={diagramNotices}/>
        {outsideNumbers && <div className="export-page-number" aria-hidden="true">{item.index + 1}</div>}
      </div>)}
    </div>
  </div>;
}
