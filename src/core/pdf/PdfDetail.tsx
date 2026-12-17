import { useEffect, useRef, type RefObject } from 'react';
import type { PDFPageProxy, RenderTask } from 'pdfjs-dist';
import type { PdfDrawQueue } from './PdfSurface';
import { pdfRaster } from './pdfRaster';

const DETAIL_BUDGET = 12 * 1024 * 1024;
const OVERSCAN = 96;

type Box = { left: number; top: number; right: number; bottom: number };

// Coordinates are page-local CSS pixels. Snap the crop, not the page layout,
// to whole device pixels so strokes remain steady when panning.
export function detailRaster(visible: Box, width: number, height: number, ratio: number) {
  if (visible.left >= visible.right || visible.top >= visible.bottom) return null;
  const left = Math.max(0, Math.floor((visible.left - OVERSCAN) * ratio) / ratio);
  const top = Math.max(0, Math.floor((visible.top - OVERSCAN) * ratio) / ratio);
  const right = Math.min(width, Math.ceil((visible.right + OVERSCAN) * ratio) / ratio);
  const bottom = Math.min(height, Math.ceil((visible.bottom + OVERSCAN) * ratio) / ratio);
  const raster = pdfRaster({ width: right - left, height: bottom - top }, ratio, DETAIL_BUDGET);
  raster.transform[4] = -left * raster.transform[0];
  raster.transform[5] = -top * raster.transform[3];
  return { left, top, right, bottom, ...raster };
}

// Redraw only the visible part of an oversized page from PDF operators. Its
// lower-resolution full-page canvas stays underneath during scroll and zoom.
export function PdfDetail({ page, number, scale, ratio, scroller, queue }: {
  page: PDFPageProxy; number: number; scale: number; ratio: number;
  scroller: RefObject<HTMLDivElement | null>; queue: PdfDrawQueue;
}) {
  const host = useRef<HTMLDivElement>(null);
  useEffect(() => {
    const root = scroller.current!, layer = host.current!;
    const viewport = page.getViewport({ scale });
    let shown: Box | undefined;
    let timer: number | undefined;
    let pending: (() => void) | undefined;
    function clear() {
      const canvas = layer.firstElementChild as HTMLCanvasElement | null;
      if (canvas) { canvas.remove(); canvas.width = canvas.height = 0; }
      shown = undefined;
    }
    function render() {
      const sheet = layer.getBoundingClientRect(), bounds = root.getBoundingClientRect();
      const left = bounds.left - sheet.left, top = bounds.top - sheet.top;
      const visible = { left: Math.max(0, left), top: Math.max(0, top),
        right: Math.min(viewport.width, left + root.clientWidth), bottom: Math.min(viewport.height, top + root.clientHeight) };
      const crop = detailRaster(visible, viewport.width, viewport.height, ratio);
      if (!crop) { clear(); return; }
      if (shown && shown.left <= visible.left && shown.top <= visible.top
        && shown.right >= visible.right && shown.bottom >= visible.bottom) return;
      let stopped = false, task: RenderTask | undefined;
      const dequeue = queue.enqueue(number, async () => {
        const target = document.createElement('canvas');
        target.width = crop.width;
        target.height = crop.height;
        Object.assign(target.style, { position: 'absolute', left: crop.left + 'px', top: crop.top + 'px',
          width: (crop.right - crop.left) + 'px', height: (crop.bottom - crop.top) + 'px' });
        try {
          task = page.render({ canvas: target, viewport, transform: crop.transform });
          await task.promise;
          if (stopped) return;
          clear();
          layer.append(target);
          shown = crop;
        } finally {
          if (target.parentNode !== layer) target.width = target.height = 0;
          if (!stopped) pending = undefined;
        }
      });
      pending = () => { stopped = true; dequeue(); task?.cancel(); };
    }
    function schedule() {
      pending?.();
      window.clearTimeout(timer);
      timer = window.setTimeout(render, 65);
    }
    root.addEventListener('scroll', schedule, { passive: true });
    const observer = new ResizeObserver(schedule);
    observer.observe(root);
    schedule();
    return () => {
      root.removeEventListener('scroll', schedule);
      observer.disconnect();
      window.clearTimeout(timer);
      pending?.();
      clear();
    };
  }, [page, number, scale, ratio, scroller, queue]);
  return <div aria-hidden="true" ref={host} style={{ position: 'absolute', inset: 0, overflow: 'hidden', pointerEvents: 'none' }} />;
}
