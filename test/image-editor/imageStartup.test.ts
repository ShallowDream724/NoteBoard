// @vitest-environment jsdom
import { afterEach, expect, it, vi } from 'vitest';

const invoke = vi.hoisted(() => vi.fn());
vi.mock('@tauri-apps/api/core', () => ({ invoke }));

const image = { name: 'test.png', path: 'test.png', mimeType: 'image/png' };
afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllGlobals();
  vi.resetModules();
  invoke.mockReset();
});

it('starts the image read with metadata, then checks the draft against the established version', async () => {
  const { loadCanvasImage } = await import('../../src/features/specialty/imageStartup');
  let finishRead!: (bytes: ArrayBuffer) => void;
  const read = new Promise<ArrayBuffer>(resolve => { finishRead = resolve; });
  invoke.mockResolvedValueOnce({ image }).mockReturnValueOnce(read).mockResolvedValueOnce('draft');
  const launch = loadCanvasImage();
  expect(invoke.mock.calls).toEqual([['native_specialty_payload'], ['native_specialty_image_read']]);
  finishRead(new ArrayBuffer(8));
  expect(await launch).toMatchObject({ ok: true, image, source: { size: 8, type: image.mimeType }, draft: 'draft' });
  expect(invoke).toHaveBeenLastCalledWith('native_specialty_image_draft');
});

it('preserves the original if draft recovery fails and skips drafts when the read fails', async () => {
  const { loadCanvasImage } = await import('../../src/features/specialty/imageStartup');
  invoke.mockResolvedValueOnce(new ArrayBuffer(8)).mockRejectedValueOnce('invalid draft');
  expect(await loadCanvasImage(image)).toMatchObject({ ok: true, draft: null, warning: 'invalid draft' });
  invoke.mockReset().mockRejectedValueOnce('unreadable');
  expect(await loadCanvasImage(image)).toEqual({ ok: false, error: 'unreadable' });
  expect(invoke.mock.calls).toEqual([['native_specialty_image_read']]);
});

it.each([false, true])('signals a painted surface once, including when frames are paused (%s)', async paused => {
  const { notifyImagePainted } = await import('../../src/features/specialty/imageStartup');
  vi.useFakeTimers();
  if (paused) vi.stubGlobal('requestAnimationFrame', () => 0);
  invoke.mockResolvedValue(undefined);
  notifyImagePainted();
  notifyImagePainted();
  vi.advanceTimersByTime(16);
  expect(invoke).not.toHaveBeenCalled();
  vi.advanceTimersByTime(paused ? 500 : 32);
  expect(invoke).toHaveBeenCalledWith('native_specialty_image_painted');
  vi.advanceTimersByTime(500);
  expect(invoke).toHaveBeenCalledOnce();
});
