import { act } from 'react';
import { createRoot } from 'react-dom/client';
import { expect, it, vi } from 'vitest';
import { FontSelect } from '@/components/settings/FontSelect';
import { loadFontCatalog } from '@/components/settings/fontCatalog';
import { listSystemFonts } from '@/core/ipc/commands';
import type { FontFamily } from '@/core/ipc/types';

vi.mock('@/core/ipc/commands', () => ({ listSystemFonts: vi.fn() }));

it('waits for the refreshed catalog and selects a full family after IME confirmation', async () => {
  vi.stubGlobal('IS_REACT_ACT_ENVIRONMENT', true);
  vi.stubGlobal('ResizeObserver', class { observe() {} disconnect() {} unobserve() {} });
  const host = document.createElement('div');
  document.body.append(host);
  const root = createRoot(host);
  const choose = vi.fn();
  const face = (family: string) => ({ family, hasCjk: true, isMonospace: false });
  let resolve!: (fonts: FontFamily[]) => void;
  vi.mocked(listSystemFonts).mockResolvedValueOnce([face('宋体')])
    .mockReturnValueOnce(new Promise(done => { resolve = done; }));
  try {
    await loadFontCatalog(false);
    await act(async () => root.render(<FontSelect value="" installedOnly onChange={choose}/>));
    await act(async () => host.querySelector('button')!.click());
    const input = document.querySelector<HTMLInputElement>('[role=combobox]')!;
    const setValue = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value')!.set!;
    await act(async () => {
      input.dispatchEvent(new CompositionEvent('compositionstart', { bubbles: true }));
      setValue.call(input, 'chao');
      input.dispatchEvent(new InputEvent('input', { bubbles: true, isComposing: true }));
    });
    await act(async () => {
      setValue.call(input, '朝\uFE0F');
      input.dispatchEvent(new CompositionEvent('compositionend', { bubbles: true, data: '朝\uFE0F' }));
    });
    expect(document.body.textContent).not.toContain('找不到匹配的字体');
    await act(async () => resolve([face('宋体'), face('朝时体')]));
    expect(document.querySelector('[role=listbox]')!.textContent).toBe('朝时体');
    const enter = (isComposing: boolean) => input.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', isComposing, bubbles: true }));
    await act(async () => { enter(true); });
    expect(choose).not.toHaveBeenCalled();
    await act(async () => { enter(false); });
    expect(choose).toHaveBeenCalledWith('朝时体');
  } finally {
    await act(async () => root.unmount());
    host.remove();
    vi.unstubAllGlobals();
  }
});
