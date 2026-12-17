import { useEffect, useSyncExternalStore } from 'react';
import * as ipc from '../../core/ipc/commands';
import { syncUserFontFaces } from '../../app/userFontFaces';
import type { FontFamily } from '../../core/ipc/types';
import { getApplicationFontFamilies, PACKAGED_FONT_FAMILIES, subscribeApplicationFontFamilies } from '../../app/fontPack';

export type FontFilterCategory = 'all' | 'zh' | 'en' | 'mono';
interface Catalog { fonts: FontFamily[]; applicationFonts: ReadonlySet<string>; loading: boolean; error: string }
let systemFonts: FontFamily[] | null = null;
let request: Promise<void> | null = null;
let refreshing = false;
const listeners = new Set<() => void>();

function mergeFonts(): FontFamily[] {
  const registered = new Set(getApplicationFontFamilies().map(name => name.toLowerCase()));
  const map = new Map<string, FontFamily>();
  PACKAGED_FONT_FAMILIES.forEach((family, index) => {
    if (registered.has(family.toLowerCase())) map.set(family.toLowerCase(), { family, isMonospace: true, hasCjk: index === 1 });
  });
  for (const font of systemFonts ?? []) if (!map.has(font.family.toLowerCase())) map.set(font.family.toLowerCase(), font);
  return [...map.values()];
}
const applicationFonts = () => new Set(getApplicationFontFamilies().map(name => name.toLowerCase()));
let snapshot: Catalog = { fonts: mergeFonts(), applicationFonts: applicationFonts(), loading: false, error: '' };
const getSnapshot = () => snapshot;
function publish(patch: Partial<Catalog>) { snapshot = { ...snapshot, ...patch }; listeners.forEach(fn => fn()); }
const subscribe = (listener: () => void) => { listeners.add(listener); return () => { listeners.delete(listener); }; };
const dormant = () => () => {};
subscribeApplicationFontFamilies(() => publish({ fonts: mergeFonts(), applicationFonts: applicationFonts() }));

export function loadFontCatalog(refresh = true): Promise<void> {
  if (request) {
    // A prefetch for the saved selection can return cached data. Opening the
    // menu while it runs still needs one fresh enumeration.
    return refresh && !refreshing ? request.then(() => loadFontCatalog(true)) : request;
  }
  if (!refresh && systemFonts) return Promise.resolve();
  refreshing = refresh;
  publish({ loading: true, error: '' });
  request = ipc.listSystemFonts(refresh).then(fonts => {
    syncUserFontFaces(fonts);
    systemFonts = fonts; publish({ fonts: mergeFonts(), loading: false });
  }).catch(() => publish({ loading: false, error: '无法读取系统字体，请重试。' })).finally(() => { request = null; });
  return request;
}

/** Saved selections may use the cache. Opening the menu refreshes it. */
export function useFontCatalog(active: boolean, refresh = true): Catalog {
  const catalog = useSyncExternalStore(active ? subscribe : dormant, getSnapshot, getSnapshot);
  useEffect(() => { if (active) void loadFontCatalog(refresh); }, [active, refresh]);
  return catalog;
}

function isCjk(font: FontFamily): boolean {
  return font.hasCjk || /[\u4e00-\u9fff]/.test(font.family) || /yahei|simsun|simhei|kaiti|fangsong|dengxian|pingfang|noto sans sc|noto serif sc|source han|songti|heiti|lxgw|xiawu|sarasa|maple|wenquanyi|jhenghei|mingliu/i.test(font.family);
}
function isMono(font: FontFamily): boolean {
  return font.isMonospace || /mono|code|consolas|courier|typewriter|terminal|fixed|fira|jetbrains|maple|cascadia/i.test(font.family);
}
// IME output can contain variation selectors, directional marks or other
// invisible modifiers. Only normalize the search index, never the CSS family.
export const fontSearchKey = (value: string) =>
  value.normalize('NFKC').replace(/[\s\p{Default_Ignorable_Code_Point}\p{Cc}]+/gu, '').toLowerCase();

export function filterFonts(fonts: FontFamily[], category: FontFilterCategory, query: string): FontFamily[] {
  const classified = fonts.filter(font => category === 'all' || (category === 'mono' ? isMono(font) : category === 'zh' ? isCjk(font) : !isCjk(font)));
  const term = fontSearchKey(query);
  if (!term) return classified;
  const matches = (list: FontFamily[]) => {
    const ranked: FontFamily[][] = [[], [], []];
    for (const font of list) {
      const names = [font.family, ...font.aliases ?? []].map(fontSearchKey);
      if (names.includes(term)) ranked[0].push(font);
      else if (names.some(name => name.startsWith(term))) ranked[1].push(font);
      else if (names.some(name => name.includes(term))) ranked[2].push(font);
    }
    return ranked.flat();
  };
  const result = matches(classified);
  return result.length || category === 'all' ? result : matches(fonts);
}
