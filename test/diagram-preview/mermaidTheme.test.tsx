// @vitest-environment jsdom
import React, { act } from 'react';
import { createRoot } from 'react-dom/client';
import { expect, it, vi } from 'vitest';
import { asksHandDrawn, currentDiagramTheme, mermaidThemeConfig, useDiagramTheme } from '../../src/features/diagram-preview/mermaidTheme';
import { contrastRatio } from '../../src/core/theme/contrast';
import lookCases from './mermaidLookCases.json';

it('uses actual theme IDs, visible dark strokes, and an independent light export', () => {
  document.documentElement.dataset.theme = 'mo-ye';
  expect(currentDiagramTheme()).toBe('mo-ye');
  const dark = mermaidThemeConfig(currentDiagramTheme()).themeVariables!;
  expect(contrastRatio(dark.lineColor as string, '#0f172a')).toBeGreaterThan(3);
  expect(contrastRatio(dark.primaryTextColor as string, dark.primaryColor as string)).toBeGreaterThan(4.5);
  // Export draws in NoteBoard's own light colors whatever the screen theme, rounded like the editor.
  const light = mermaidThemeConfig('default');
  expect(light).toMatchObject({ look: 'neo', theme: 'base', themeVariables: { primaryColor: '#eff6ff' } });
  expect(light).toEqual(mermaidThemeConfig('chen-guang'));
  document.documentElement.dataset.theme = 'chen-guang';
});
it('labels in the document font, and sketches in handwriting with the native fills', () => {
  const font = '"Georgia", "LXGW WenKai GB Screen"';
  const plain = mermaidThemeConfig('default', 'flowchart LR\n A --> B', font);
  expect(plain).toMatchObject({ look: 'neo', fontFamily: font, themeVariables: { fontFamily: font, primaryColor: '#eff6ff' } });
  const sketch = mermaidThemeConfig('mo-ye', '---\nconfig:\n  look: handDrawn\n---\nflowchart LR\n A --> B', font);
  expect(sketch).toMatchObject({ handDrawnSeed: 1, themeVariables: { primaryColor: '#3a5a86', darkMode: true } });
  expect(sketch.fontFamily).toContain('Segoe Print');
});
it.each(lookCases)('detects the hand-drawn look in %s', (_name, source, expected) => {
  expect(asksHandDrawn(source as string)).toBe(expected);
});
it('shares one theme observer and releases it when the final diagram unmounts', async () => {
  (globalThis as Record<string, unknown>).IS_REACT_ACT_ENVIRONMENT = true;
  const observe = vi.spyOn(MutationObserver.prototype, 'observe'), disconnect = vi.spyOn(MutationObserver.prototype, 'disconnect');
  const host = document.createElement('div'); document.body.append(host); const root = createRoot(host);
  const Theme = () => <span>{useDiagramTheme()}</span>;
  try {
    await act(async () => root.render(<><Theme/><Theme/></>));
    expect(observe).toHaveBeenCalledTimes(1);
    await act(async () => { document.documentElement.dataset.theme = 'mo-ye'; await Promise.resolve(); });
    expect(host.textContent).toBe('mo-yemo-ye');
    await act(async () => root.render(<Theme/>));
    expect(disconnect).not.toHaveBeenCalled();
    await act(async () => root.unmount());
    expect(disconnect).toHaveBeenCalledTimes(1);
  } finally { host.remove(); vi.restoreAllMocks(); document.documentElement.dataset.theme = 'chen-guang'; }
});
