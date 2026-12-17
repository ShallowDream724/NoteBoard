import { useSyncExternalStore } from 'react';

const MAX_CANVAS_AREA = 6 * 1024 * 1024;
const MAX_CANVAS_SIDE = 8192;

function deviceRatio() { return window.devicePixelRatio || 1; }

function watchDeviceRatio(notify: () => void) {
  // Moving between displays can change the pixel density without resizing the pane.
  let query: MediaQueryList | undefined;
  let ratio: number | undefined;
  function changed() {
    if (ratio === deviceRatio()) return;
    ratio = deviceRatio();
    query?.removeEventListener('change', changed);
    query = window.matchMedia?.(`(resolution: ${ratio}dppx)`);
    query?.addEventListener('change', changed);
    notify();
  }
  changed();
  window.addEventListener('resize', changed);
  return () => {
    window.removeEventListener('resize', changed);
    query?.removeEventListener('change', changed);
  };
}

export function usePdfDeviceRatio() {
  return useSyncExternalStore(watchDeviceRatio, deviceRatio);
}

export function pdfRaster(viewport: { width: number; height: number }, ratio: number, pixelBudget = MAX_CANVAS_AREA) {
  const { width, height } = viewport;
  const density = Math.min(ratio, Math.sqrt(pixelBudget / (width * height)), MAX_CANVAS_SIDE / Math.max(width, height));
  const pixelsX = Math.max(1, Math.round(width * density));
  const pixelsY = Math.max(1, Math.min(Math.round(height * density), Math.floor(pixelBudget / pixelsX)));
  // Map each edge to the actual backing store. Rounding only the canvas leaves
  // a partial pixel border and can resample the entire page when it is displayed.
  return { width: pixelsX, height: pixelsY, transform: [pixelsX / width, 0, 0, pixelsY / height, 0, 0] };
}
