import { useSyncExternalStore } from 'react';
import type { MermaidConfig } from 'mermaid';

export type MermaidTheme = 'default' | 'dark' | 'forest' | 'chen-guang' | 'hu-po' | 'mo-ye';
const listeners = new Set<() => void>();
let observer: MutationObserver | undefined;
export function currentDiagramTheme(): MermaidTheme {
  const value = typeof document === 'undefined' ? '' : document.documentElement.dataset.theme;
  return value === 'mo-ye' || value === 'hu-po' || value === 'chen-guang' ? value : value === 'dark' ? 'mo-ye' : 'chen-guang';
}
function subscribe(listener: () => void) {
  listeners.add(listener);
  if (!observer) {
    observer = new MutationObserver(() => listeners.forEach(notify => notify()));
    observer.observe(document.documentElement, { attributes: true, attributeFilter: ['data-theme'] });
  }
  return () => { listeners.delete(listener); if (!listeners.size) { observer?.disconnect(); observer = undefined; } };
}
/** One observer for all mounted diagrams, including the standalone preview. */
export function useDiagramTheme() { return useSyncExternalStore(subscribe, currentDiagramTheme, () => 'chen-guang' as const); }

/** NoteBoard's light diagram colors, shared with the native renderer (native/crates/render/src/mermaid.rs). */
const NOTEBOARD_LIGHT: MermaidConfig['themeVariables'] = {
  background: '#ffffff', primaryColor: '#eff6ff', secondaryColor: '#f0fdf4', tertiaryColor: '#faf5ff',
  primaryTextColor: '#1e293b', secondaryTextColor: '#1e293b', tertiaryTextColor: '#1e293b', textColor: '#334155',
  primaryBorderColor: '#93b4e8', secondaryBorderColor: '#8fcfa6', tertiaryBorderColor: '#c4a8e8',
  lineColor: '#8193ab', defaultLinkColor: '#8193ab', edgeLabelBackground: '#ffffff',
  clusterBkg: '#f8fafc', clusterBorder: '#cbd5e1', actorBkg: '#eff6ff', actorBorder: '#93b4e8', actorTextColor: '#1e293b',
  signalColor: '#64748b', signalTextColor: '#1e293b', labelBoxBkgColor: '#f8fafc', labelTextColor: '#334155',
  noteBkgColor: '#fefce8', noteBorderColor: '#e6d37a', noteTextColor: '#3f3a1e',
};

/** Sketched shapes fill with hatching in the fill color, which vanishes in the plain pale fills,
 * and label in handwriting. Kept in step with `sketch` in native/crates/render/src/mermaid.rs. */
const HAND_DRAWN: Record<'light' | 'sepia' | 'dark', MermaidConfig['themeVariables']> = {
  light: {
    primaryColor: '#bfdbfe', secondaryColor: '#bbf7d0', tertiaryColor: '#e9d5ff',
    primaryBorderColor: '#5b7fb8', secondaryBorderColor: '#4f9a6c', tertiaryBorderColor: '#8b6bbf',
    lineColor: '#5f6f86', defaultLinkColor: '#5f6f86', clusterBkg: '#eef2f7', actorBkg: '#bfdbfe',
    actorBorder: '#5b7fb8', noteBkgColor: '#fde68a', noteBorderColor: '#c9a93a',
  },
  sepia: {
    primaryColor: '#e2d3b4', secondaryColor: '#d3ddbd', tertiaryColor: '#e6cfc4',
    primaryBorderColor: '#7a705f', secondaryBorderColor: '#6f7a5c', tertiaryBorderColor: '#8a6e62',
    actorBkg: '#e2d3b4', actorBorder: '#7a705f',
  },
  dark: {
    primaryColor: '#3a5a86', secondaryColor: '#2f6052', tertiaryColor: '#54467a',
    primaryBorderColor: '#9bb3d4', secondaryBorderColor: '#8cc2b0', tertiaryBorderColor: '#b8a8d8',
    actorBkg: '#3a5a86', actorBorder: '#9bb3d4',
  },
};
/** Latin handwriting faces that ship with Windows, then KaiTi for Chinese. */
const HAND_FONT = '"Segoe Print", "Ink Free", KaiTi, STKaiti, sans-serif';

/** Whether front matter or an init directive asks for the hand-drawn look, as native detects it. */
export function asksHandDrawn(code: string): boolean {
  const asks = (text: string) => /look["']?\s*:\s*["']?handDrawn/.test(text);
  const lines = code.split(/\r?\n/);
  if (lines[0]?.trimEnd() === '---') {
    for (const line of lines.slice(1)) {
      if (line.trimEnd() === '---') break;
      if (asks(line)) return true;
    }
  }
  return lines.some(line => line.trimStart().startsWith('%%{') && asks(line));
}

/** Rounded by default, as on screen; a diagram's own front matter may choose `classic` or `handDrawn`.
 * Labels use the document's font, or handwriting in a sketch. */
export function mermaidThemeConfig(theme: MermaidTheme, code = '', font = ''): MermaidConfig {
  const colors = mermaidColors(theme);
  if (!asksHandDrawn(code)) {
    if (!font) return { look: 'neo', ...colors };
    return { look: 'neo', ...colors, fontFamily: font, themeVariables: { ...colors.themeVariables, fontFamily: font } };
  }
  const tone = theme === 'mo-ye' || theme === 'dark' ? 'dark' : theme === 'hu-po' ? 'sepia' : 'light';
  return {
    look: 'neo', theme: colors.theme, handDrawnSeed: 1, fontFamily: HAND_FONT,
    themeVariables: { ...colors.themeVariables, ...HAND_DRAWN[tone], fontFamily: HAND_FONT },
  };
}

function mermaidColors(theme: MermaidTheme): Pick<MermaidConfig, 'theme' | 'themeVariables'> {
  // Export explicitly requests "default" and stays independent of screen theme.
  if (theme === 'default' || theme === 'chen-guang') return { theme: 'base', themeVariables: NOTEBOARD_LIGHT };
  if (theme === 'forest') return { theme };
  if (theme === 'mo-ye' || theme === 'dark') return { theme: 'base', themeVariables: {
    darkMode: true, background: '#0f172a', primaryColor: '#25364c', secondaryColor: '#24413c', tertiaryColor: '#38314a',
    primaryTextColor: '#c6cfdd', secondaryTextColor: '#c6cfdd', tertiaryTextColor: '#c6cfdd', textColor: '#c6cfdd',
    primaryBorderColor: '#8097b6', secondaryBorderColor: '#739e91', tertiaryBorderColor: '#9b8eb6',
    lineColor: '#a4b3c9', defaultLinkColor: '#a4b3c9', edgeLabelBackground: '#1e293b',
    clusterBkg: '#182337', clusterBorder: '#60758f', actorBkg: '#25364c', actorBorder: '#8097b6', actorTextColor: '#c6cfdd',
    signalColor: '#a4b3c9', signalTextColor: '#c6cfdd', labelBoxBkgColor: '#1e293b', labelTextColor: '#c6cfdd',
  } };
  if (theme === 'hu-po') return { theme: 'base', themeVariables: {
    background: '#faf9f5', primaryColor: '#eee9de', secondaryColor: '#e9eddf', tertiaryColor: '#eee5e1',
    primaryTextColor: '#45433c', secondaryTextColor: '#45433c', tertiaryTextColor: '#45433c', textColor: '#45433c',
    primaryBorderColor: '#8c8475', secondaryBorderColor: '#858c74', tertiaryBorderColor: '#9b8278',
    lineColor: '#716d62', defaultLinkColor: '#716d62', edgeLabelBackground: '#faf9f5',
    clusterBkg: '#f3f0e8', clusterBorder: '#a39a8a', actorBkg: '#eee9de', actorBorder: '#8c8475', actorTextColor: '#45433c',
    signalColor: '#716d62', signalTextColor: '#45433c', labelBoxBkgColor: '#faf9f5', labelTextColor: '#45433c',
  } };
  return { theme: 'base', themeVariables: NOTEBOARD_LIGHT };
}
