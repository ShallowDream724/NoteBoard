import { convertFileSrc } from '@tauri-apps/api/core';
import { useFontPackStore } from '../../stores/fontPackStore';

export function exportFontCss() {
  const css = getComputedStyle(document.documentElement);
  const faces = useFontPackStore.getState().status?.faces ?? [];
  const quoted = (value: string) => JSON.stringify(value);
  return `:root{--export-body-font:${css.getPropertyValue('--content-font-family') || "'Segoe UI','Microsoft YaHei',sans-serif"};--export-mono-font:${css.getPropertyValue('--mono-font-family') || 'Consolas,monospace'};}`
    + faces.map(face => `@font-face{font-family:${quoted(face.family)};font-style:${face.style};font-weight:${face.weight};src:url(${quoted(convertFileSrc(face.path))})}`).join('\n');
}
