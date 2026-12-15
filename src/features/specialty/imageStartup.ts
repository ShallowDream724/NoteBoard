import { invoke } from '@tauri-apps/api/core';

export interface ImageCanvasSource {
  path: string;
  name: string;
  mimeType: string;
  documentOutput?: string | null;
}

async function readOriginal() {
  const bytes = await invoke<ArrayBuffer>('native_specialty_image_read');
  // The native read establishes the original version used to validate a draft.
  try {
    const draft = await invoke<string | null>('native_specialty_image_draft');
    return { bytes, draft, warning: '' };
  } catch (reason) {
    return { bytes, draft: null, warning: String(reason) };
  }
}

export async function loadCanvasImage(knownImage?: ImageCanvasSource) {
  try {
    const [payload, { bytes, draft, warning }] = await Promise.all([
      knownImage ? { image: knownImage } : invoke<{ image: ImageCanvasSource }>('native_specialty_payload'),
      readOriginal(),
    ]);
    const image = payload.image;
    const source = new Blob([bytes], { type: image.mimeType });
    return { ok: true, image, source, draft, warning } as const;
  } catch (reason) {
    // This may settle before the editor module has finished loading.
    return { ok: false, error: String(reason) || '图片无法打开' } as const;
  }
}

let scheduled = false;
export function notifyImagePainted() {
  if (scheduled) return;
  scheduled = true;
  // Keep the notification independent of the canvas redraw effect. A resize
  // can replace that effect between drawing and the compositor's next frame.
  const send = () => {
    cancelAnimationFrame(frame);
    clearTimeout(fallback);
    void invoke('native_specialty_image_painted').catch(console.error);
  };
  let frame = requestAnimationFrame(() => { frame = requestAnimationFrame(send); });
  const fallback = window.setTimeout(send, 150); // Background WebViews may suspend rAF.
}
