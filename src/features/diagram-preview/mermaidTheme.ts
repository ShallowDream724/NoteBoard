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
  if (!code.includes('handDrawn')) return false;
  const frontmatter = /^([ \t]*)---[ \t]*\r?\n([\s\S]*?)^\1---[ \t]*(?:\r?\n|$)/my.exec(code);
  let requested = frontmatter ? frontmatterLook(frontmatter[2]) : false;
  const diagram = frontmatter ? code.slice(frontmatter[0].length) : code;
  let offset = 0;
  for (let open = diagram.indexOf('%%{'); open !== -1; open = diagram.indexOf('%%{', offset)) {
    const prefix = diagram.slice(offset, open);
    offset = open + 3;
    if (prefix.slice(prefix.lastIndexOf('\n') + 1).trim()) continue;
    const close = diagram.indexOf('}%%', offset);
    if (close === -1) break;
    const directive = diagram.slice(offset, close);
    offset = close + 3;
    const init = /^\s*(?:init|initialize)\s*:\s*/.exec(directive);
    if (init) requested = flowLook(directive.slice(init[0].length)) ?? requested;
  }
  return requested;
}

function fieldValue(field: string, name: string): string | undefined {
  const colon = field.indexOf(':');
  if (colon === -1) return;
  const key = field.slice(0, colon).trim();
  if (key === name || key === `'${name}'` || key === `"${name}"`) return field.slice(colon + 1).trim();
}

function isHandDrawn(value: string): boolean {
  return value === 'handDrawn' || value === "'handDrawn'" || value === '"handDrawn"';
}

function frontmatterLook(body: string): boolean {
  const lines = body.split(/\r?\n/);
  let rootIndent: number | undefined;
  let configIndent: number | undefined;
  let inConfig = false;
  let requested = false;
  for (const [index, raw] of lines.entries()) {
    const line = raw.trimStart();
    if (!line || line.startsWith('#')) continue;
    const indent = raw.length - line.length;
    rootIndent ??= indent;
    if (indent === rootIndent) {
      const value = fieldValue(line, 'config');
      if (value?.startsWith('{')) return flowLook([value, ...lines.slice(index + 1)].join('\n'), true) ?? false;
      inConfig = value === '' || value?.startsWith('#') === true;
      configIndent = undefined;
    } else if (inConfig) {
      configIndent ??= indent;
      if (indent === configIndent) {
        const look = fieldValue(line, 'look');
        if (look !== undefined) requested = isHandDrawn(look.replace(/\s+#.*$/, '').trimEnd());
      }
    }
  }
  return requested;
}

/** Inspect the object's own fields, so quoted strings and nested settings stay opaque. */
function flowLook(text: string, yaml = false): boolean | undefined {
  if (!text.startsWith('{')) return;
  let requested: boolean | undefined;
  let start = 1;
  let beforeComment = '';
  let nesting = 0;
  let quote = '';
  for (let index = start; index < text.length; index++) {
    const char = text[index];
    if (quote) {
      if (char === '\\') index++;
      else if (char === quote) quote = '';
    } else if (char === '"' || char === "'") {
      quote = char;
    } else if (yaml && char === '#' && /\s/.test(text[index - 1])) {
      beforeComment += text.slice(start, index);
      const newline = text.indexOf('\n', index);
      if (newline === -1) return;
      index = start = newline;
    } else if (char === '{' || char === '[') {
      nesting++;
    } else if (!nesting && (char === ',' || char === '}')) {
      const look = fieldValue(beforeComment + text.slice(start, index), 'look');
      if (look !== undefined) requested = isHandDrawn(look);
      if (char === '}') return requested;
      start = index + 1;
      beforeComment = '';
    } else if (char === '}' || char === ']') {
      nesting--;
    }
  }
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
