import { convertFileSrc } from '@tauri-apps/api/core';
import type { FontFamily } from '../core/ipc/types';

// WebView2 can lack access to per-user fonts by family even though DirectWrite
// lists them. Register file-backed faces lazily, separately in each WebView.
const active = new Map<string, FontFace>();

export function syncUserFontFaces(fonts: readonly FontFamily[]) {
  if (typeof FontFace === 'undefined' || !document.fonts) return;
  const stale = new Set(active.keys());
  for (const { family, userFaces } of fonts) {
    for (const { path, weight, style } of userFaces ?? []) {
      const key = JSON.stringify([family, path, weight, style]);
      stale.delete(key);
      const old = active.get(key);
      if (old && old.status !== 'error') continue;
      if (old) document.fonts.delete(old);
      const face = new FontFace(family, 'url(' + JSON.stringify(convertFileSrc(path)) + ')', {
        weight: String(weight), style, display: 'swap',
      });
      document.fonts.add(face);
      active.set(key, face);
    }
  }
  for (const key of stale) {
    document.fonts.delete(active.get(key)!);
    active.delete(key);
  }
}
