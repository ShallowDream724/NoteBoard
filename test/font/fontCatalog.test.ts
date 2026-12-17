import { describe, expect, it, vi } from 'vitest';
import { filterFonts, loadFontCatalog } from '@/components/settings/fontCatalog';
import { listSystemFonts } from '@/core/ipc/commands';
import { syncUserFontFaces } from '@/app/userFontFaces';

vi.mock('@/core/ipc/commands', () => ({ listSystemFonts: vi.fn().mockResolvedValue([]) }));
vi.mock('@tauri-apps/api/core', () => ({ convertFileSrc: (path: string) => 'asset://' + path }));

describe('system font picker catalog', () => {
  it('refreshes on a later opening and shares concurrent enumeration', async () => {
    const first = loadFontCatalog();
    expect(loadFontCatalog()).toBe(first);
    await first;
    await loadFontCatalog();
    expect(vi.mocked(listSystemFonts).mock.calls).toEqual([[true], [true]]);
  });

  it('finds localized aliases and returns the family used for rendering', () => {
    const font = { family: 'Source Han Sans SC', aliases: ['思源黑体'], hasCjk: true, isMonospace: false };
    expect(filterFonts([font], 'zh', ' 思源 ')).toEqual([font]);
    expect(filterFonts([font], 'all', 'SOURCE HAN')).toEqual([font]);
  });

  it('ranks Chinese family and localized prefixes before partial matches, including pasted spacing', () => {
    const families = ['今朝', '朝时体', '专注体'].map(family => ({ family, isMonospace: false, hasCjk: true }));
    expect(filterFonts(families, 'zh', '朝').map(font => font.family)).toEqual(['朝时体', '今朝']);
    expect(filterFonts(families, 'all', '专\u200b 注')).toEqual([families[2]]);
    expect(filterFonts(families, 'all', '\u202a朝\ufe0f\u202c时\u{e0100}')).toEqual([families[1]]);
    expect(filterFonts(families, 'all', '不匹配')).toEqual([]);
  });

  it('registers user faces lazily and removes stale files without disturbing other fonts', () => {
    const unrelated = {};
    const fonts = new Set<unknown>([unrelated]);
    const local = {
      family: '手写体', hasCjk: true, isMonospace: false,
      userFaces: [{ path: 'D:/Fonts/ink.ttf', weight: 400, style: 'normal' }],
    };
    vi.stubGlobal('document', { fonts });
    vi.stubGlobal('FontFace', class {
      constructor(public family: string, public source: string) {}
    });
    try {
      syncUserFontFaces([local]);
      const registered = [...fonts][1];
      expect(registered).toMatchObject({ family: '手写体', source: 'url("asset://D:/Fonts/ink.ttf")' });
      syncUserFontFaces([local]);
      expect(fonts.size).toBe(2);
      expect(fonts.has(registered)).toBe(true);
      syncUserFontFaces([]);
      expect([...fonts]).toEqual([unrelated]);
    } finally {
      vi.unstubAllGlobals();
    }
  });
});
