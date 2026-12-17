import { useCallback, useEffect, useLayoutEffect, useRef, useState, type RefObject } from 'react';

export const MIN_PREVIEW_ZOOM = 0.25;
export const MAX_PREVIEW_ZOOM = 8;
const TOP = 20;

export function usePreviewZoom(scroll: RefObject<HTMLDivElement | null>, aspect: number, gap: number, count: number) {
  const [fit, setFit] = useState(600);
  const [zoom, setZoom] = useState(1);
  const requested = useRef(1);
  const anchor = useRef<{ page: number; u: number; v: number; x: number; y: number } | null>(null);
  const width = fit * zoom, height = width * aspect, stride = height + gap;

  useLayoutEffect(() => {
    const root = scroll.current!;
    const update = () => setFit(Math.max(180, Math.min(1000, root.clientWidth - 48)));
    update();
    const observer = new ResizeObserver(update);
    observer.observe(root);
    return () => observer.disconnect();
  }, [scroll]);

  const scaleAt = useCallback((value: number, x?: number, y?: number) => {
    const root = scroll.current;
    const next = Math.max(MIN_PREVIEW_ZOOM, Math.min(MAX_PREVIEW_ZOOM, value));
    if (!root || !count || next === requested.current) return;
    const left = Math.max(0, (root.clientWidth - width) / 2);
    const docY = root.scrollTop + (y ?? root.clientHeight / 2) - TOP;
    const page = Math.max(0, Math.min(count - 1, Math.floor(docY / stride)));
    const u = Math.min(1, Math.max(0, (root.scrollLeft + (x ?? root.clientWidth / 2) - left) / width));
    const v = Math.min(1, Math.max(0, (docY - page * stride) / height));
    anchor.current = next === zoom ? null : {
      page, u, v, x: left + u * width - root.scrollLeft, y: TOP + page * stride + v * height - root.scrollTop,
    };
    requested.current = next;
    setZoom(next);
  }, [count, height, scroll, stride, width, zoom]);

  useLayoutEffect(() => {
    const root = scroll.current, point = anchor.current;
    if (!root || !point) return;
    anchor.current = null;
    root.scrollLeft = Math.max(0, (root.clientWidth - width) / 2) + width * point.u - point.x;
    root.scrollTop = TOP + stride * point.page + height * point.v - point.y;
  }, [height, scroll, stride, width]);

  useEffect(() => {
    const root = scroll.current!;
    function wheel(event: WheelEvent) {
      if (!event.ctrlKey && !event.metaKey) return;
      event.preventDefault();
      event.stopPropagation();
      const rect = root.getBoundingClientRect();
      const pixels = event.deltaY * (event.deltaMode === 1 ? 16 : event.deltaMode === 2 ? root.clientHeight : 1);
      scaleAt(requested.current * Math.exp(-pixels * 0.004), event.clientX - rect.left, event.clientY - rect.top);
    }
    function key(event: KeyboardEvent) {
      if (!(event.ctrlKey || event.metaKey) || event.altKey || event.isComposing) return;
      if (!['+', '=', '-', '0'].includes(event.key)) return;
      event.preventDefault();
      event.stopPropagation();
      scaleAt(event.key === '0' ? 1 : requested.current * (event.key === '-' ? 1 / 1.2 : 1.2));
    }
    root.addEventListener('wheel', wheel, { passive: false });
    root.addEventListener('keydown', key);
    return () => {
      root.removeEventListener('wheel', wheel);
      root.removeEventListener('keydown', key);
    };
  }, [scaleAt, scroll]);

  return { width, stride, zoom, scaleAt };
}
