import { expect, it, vi } from 'vitest';
import { renderMermaidSvg } from '../../src/features/diagram-preview/mermaidRenderer';

const engine = vi.hoisted(() => ({ initialize: vi.fn(), render: vi.fn() }));
vi.mock('mermaid', () => ({ default: engine }));

it('captures fonts when queuing renders, drops canceled work, and releases a failed render host', async () => {
  let fail!: (error: Error) => void;
  engine.render.mockImplementationOnce(() => new Promise((_resolve, reject) => { fail = reject; }));
  engine.render.mockResolvedValueOnce({ svg: '<svg>Final result</svg>' });
  const style = document.documentElement.style;
  const originalStyle = style.cssText;
  try {
    style.setProperty('--content-font-family', 'Arial, sans-serif');
    const first = renderMermaidSvg('broken', 'dark');
    const failure = expect(first).rejects.toThrow('Broken syntax');
    const cancel = new AbortController();
    const second = renderMermaidSvg('canceled', 'default', cancel.signal);
    style.setProperty('--mermaid-font-family', 'Georgia, sans-serif');
    const third = renderMermaidSvg('final', 'default');
    style.setProperty('--mermaid-font-family', 'Tahoma, sans-serif');
    await vi.waitFor(() => expect(engine.render).toHaveBeenCalledOnce());
    cancel.abort(); expect(await second).toBe('');
    fail(new Error('Broken syntax')); await failure;
    expect(await third).toBe('<svg>Final result</svg>');
    expect(engine.render.mock.calls.map(call => call[1])).toEqual(['broken', 'final']);
    // Both NoteBoard palettes: dark for the editor, its own light one for export.
    expect(engine.initialize.mock.calls.map(call => call[0].themeVariables.primaryColor)).toEqual(['#25364c', '#eff6ff']);
    expect(engine.initialize.mock.calls[0][0].themeVariables.lineColor).toBe('#a4b3c9');
    expect(engine.initialize.mock.calls.map(call => call[0].fontFamily)).toEqual(['Arial, sans-serif', 'Georgia, sans-serif']);
    expect(engine.initialize.mock.calls[1][0].themeVariables.fontFamily).toBe('Georgia, sans-serif');
    expect(document.body.children).toHaveLength(0);
  } finally { style.cssText = originalStyle; }
});
