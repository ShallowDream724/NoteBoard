import { act } from 'react';
import { createRoot } from 'react-dom/client';
import { expect, it, vi } from 'vitest';
import { pdfRaster } from '../../src/core/pdf/pdfRaster';
import { detailRaster } from '../../src/core/pdf/PdfDetail';
import { PdfPreview } from '../../src/features/export/PdfPreview';

const { getDocument } = vi.hoisted(() => ({ getDocument: vi.fn() }));
vi.mock('../../src/core/pdf/pdfRuntime', () => ({ getDocument }));
vi.mock('../../src/features/export/nativePdfRange', () => ({ NativePdfRange: class {} }));
vi.mock('@tanstack/react-virtual', () => ({
  useVirtualizer: () => ({
    measure() {}, getTotalSize: () => 1450, getVirtualItems: () => [{ key: 0, index: 0, start: 0 }],
  }),
}));

it('maps the whole PDF onto integer pixels while bounding very large or narrow pages', () => {
  for (const [width, height, ratio] of [[999, 1412.8, 1.25], [1000, 1414.2, 4], [120, 32768, 2]]) {
    const raster = pdfRaster({ width, height }, ratio);
    expect(raster.width * raster.height).toBeLessThanOrEqual(6 * 1024 * 1024);
    expect(Math.max(raster.width, raster.height)).toBeLessThanOrEqual(8192);
    expect(raster.transform[0] * width).toBeCloseTo(raster.width, 8);
    expect(raster.transform[3] * height).toBeCloseTo(raster.height, 8);
  }
});

it('clips an 800% page to the device pixels in view, including a small pan margin', () => {
  const crop = detailRaster({ left: 3620, top: 8320, right: 4620, bottom: 9020 }, 8000, 11313, 2)!;
  expect(crop.transform).toEqual([2, 0, 0, 2, -7048, -16448]);
  expect([crop.width, crop.height]).toEqual([2384, 1784]);
  expect(detailRaster({ left: 0, top: 0, right: 1000, bottom: -100 }, 8000, 11313, 2)).toBeNull();
});

it('redraws A3 at display density and zooms about the pointer without reopening the PDF', async () => {
  vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] });
  vi.stubGlobal('IS_REACT_ACT_ENVIRONMENT', true);
  vi.stubGlobal('ResizeObserver', class { observe() {} disconnect() {} });
  vi.stubGlobal('devicePixelRatio', 1.25);
  const media = new EventTarget();
  vi.stubGlobal('matchMedia', () => media);
  const width = vi.spyOn(HTMLElement.prototype, 'clientWidth', 'get').mockReturnValue(1048);
  const host = document.createElement('div');
  document.body.append(host);
  const root = createRoot(host);
  const page = {
    getViewport: ({ scale }: { scale: number }) => ({ width: 297 * scale, height: 420 * scale }),
    render: vi.fn(() => ({ promise: Promise.resolve(), cancel: vi.fn() })),
    cleanup: vi.fn(),
  };
  getDocument.mockReturnValue({ promise: Promise.resolve({ numPages: 1, getPage: async () => page }), destroy: vi.fn() });
  try {
    const receipt = { id: 'a3', revision: 1, size: 512, pages: 1, issues: [], adjustable: [], locations: [], pageNumbers: false };
    const tools = document.createElement('div');
    await act(async () => root.render(<PdfPreview receipt={receipt} tools={tools} />));
    expect(host.querySelector('canvas')?.width).toBe(1250);
    expect(host.querySelector('.export-page-number')?.textContent).toBe('1');
    await act(async () => {
      vi.stubGlobal('devicePixelRatio', 2);
      media.dispatchEvent(new Event('change'));
    });
    await act(async () => { await vi.advanceTimersByTimeAsync(100); });
    const canvas = host.querySelector('canvas')!;
    expect(canvas.width).toBe(2000);
    expect(canvas.height).toBe(2828);
    expect(canvas.parentElement?.parentElement?.style.width).toBe('1000px');
    const region = host.querySelector<HTMLDivElement>('.export-preview')!;
    const wheel = (ctrlKey: boolean) => new WheelEvent('wheel', { ctrlKey, deltaY: -Math.log(2) / 0.004, clientX: 200, clientY: 320, cancelable: true });
    expect(region.dispatchEvent(wheel(false))).toBe(true);
    region.scrollTop = 100;
    await act(async () => { expect(region.dispatchEvent(wheel(true))).toBe(false); });
    expect(region.scrollTop).toBeCloseTo(500);
    expect(region.scrollLeft).toBeCloseTo(152);
    expect(tools.textContent).toContain('200%');
    await act(async () => { region.dispatchEvent(new KeyboardEvent('keydown', { key: '0', ctrlKey: true })); });
    expect(tools.textContent).toContain('100%');
    expect(host.querySelectorAll('.export-page-number')).toHaveLength(1);
    expect(getDocument).toHaveBeenCalledTimes(1);
  } finally {
    await act(async () => root.unmount());
    host.remove();
    width.mockRestore();
    vi.unstubAllGlobals();
    vi.useRealTimers();
  }
});
