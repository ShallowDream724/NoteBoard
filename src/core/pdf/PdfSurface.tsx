import { useEffect, useRef, useState } from 'react';
import type { RefObject } from 'react';
import type { PDFPageProxy, RenderTask } from 'pdfjs-dist';
import { pdfRaster, usePdfDeviceRatio } from './pdfRaster';
import { PdfDetail } from './PdfDetail';

const MAX_PARALLEL_DRAWS = 2;
const RERENDER_DELAY = 90;

type Draw = { page: number; run: () => Promise<void> };

export class PdfDrawQueue {
  private pending = new Set<Draw>();
  private running = 0;
  private scheduled = false;

  constructor(private readonly currentPage: () => number) {}

  enqueue(page: number, run: Draw['run']) {
    const draw = { page, run };
    this.pending.add(draw);
    this.schedule();
    return () => { this.pending.delete(draw); };
  }

  private schedule() {
    if (this.scheduled || this.running >= MAX_PARALLEL_DRAWS || !this.pending.size) return;
    this.scheduled = true;
    queueMicrotask(() => {
      this.scheduled = false;
      const currentPage = this.currentPage();
      while (this.running < MAX_PARALLEL_DRAWS && this.pending.size) {
        let next: Draw | undefined;
        for (const draw of this.pending) {
          if (!next || Math.abs(draw.page - currentPage) < Math.abs(next.page - currentPage)) next = draw;
        }
        this.pending.delete(next!);
        this.running += 1;
        const settled = () => { this.running -= 1; this.schedule(); };
        void next!.run().then(settled, settled);
      }
    });
  }
}

function releaseCanvas(canvas: HTMLCanvasElement) {
  canvas.remove();
  canvas.width = canvas.height = 0;
}

export function PdfSurface({ page, number, scale, pixelRatioLimit, queue, scroller }: {
  page: PDFPageProxy;
  number: number;
  scale: number;
  pixelRatioLimit: number;
  queue: PdfDrawQueue;
  scroller: RefObject<HTMLDivElement | null>;
}) {
  const pixels = useRef<HTMLDivElement>(null);
  const shown = useRef<HTMLCanvasElement | null>(null);
  const shownPage = useRef<PDFPageProxy | null>(null);
  const [drawError, setDrawError] = useState(false);
  const ratio = usePdfDeviceRatio();
  const viewport = page.getViewport({ scale });
  const raster = pdfRaster(viewport, pixelRatioLimit);
  const needsDetail = raster.width < Math.round(viewport.width * ratio) || raster.height < Math.round(viewport.height * ratio);

  useEffect(() => () => {
    if (shown.current) releaseCanvas(shown.current);
    shown.current = null;
  }, []);

  useEffect(() => {
    const host = pixels.current!;
    let disposed = false;
    let task: RenderTask | undefined;
    let dequeue: (() => void) | undefined;

    async function render() {
      const target = document.createElement('canvas');
      target.setAttribute('role', 'img');
      target.setAttribute('aria-label', `第 ${number} 页`);
      try {
        const viewport = page.getViewport({ scale });
        const raster = pdfRaster(viewport, pixelRatioLimit);
        if (shownPage.current === page && shown.current?.width === raster.width && shown.current.height === raster.height) return;
        target.width = raster.width;
        target.height = raster.height;
        target.style.cssText = 'display:block;width:100%;height:100%';
        task = page.render({ canvas: target, viewport, transform: raster.transform });
        await task.promise;
        if (disposed) return;
        const previous = shown.current;
        host.replaceChildren(target);
        shown.current = target;
        shownPage.current = page;
        if (previous) releaseCanvas(previous);
        setDrawError(false);
      } catch {
        if (!disposed && !shown.current) setDrawError(true);
      } finally {
        if (target !== shown.current) releaseCanvas(target);
      }
    }

    const request = () => { dequeue = queue.enqueue(number, render); };
    // Keep the existing surface visible at its CSS size until the next raster completes.
    const timer = shown.current && shownPage.current === page ? window.setTimeout(request, RERENDER_DELAY) : undefined;
    if (timer === undefined) request();
    return () => {
      disposed = true;
      window.clearTimeout(timer);
      dequeue?.();
      task?.cancel();
    };
  }, [number, page, pixelRatioLimit, queue, scale]);

  return <>
    <div ref={pixels} style={{ position: 'absolute', inset: 0 }} />
    {needsDetail && <PdfDetail page={page} number={number} scale={scale} ratio={ratio} scroller={scroller} queue={queue} />}
    {drawError && <div className="nb-pdf-page-error" role="alert">无法显示此页面。</div>}
  </>;
}
