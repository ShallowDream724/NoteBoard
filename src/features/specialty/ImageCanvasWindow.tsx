import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { getCurrentWindow } from '@tauri-apps/api/window';
import { save } from '@tauri-apps/plugin-dialog';
import { writeImageEdit } from '../../core/ipc/commands';
import { showToast } from '../../stores/toastStore';
import { ImageEditDialog } from '../image-editor/ImageEditDialog';
import { archiveImageDraft, restoreImageDraft } from '../image-editor/draftArchive';
import { getImageEditorDraft, updateImageEditorDraft } from '../image-editor/sessions';
import type { ImageEditorClose, ImageEditorController, ImageEditorOptions, ImageEditorSaveMetadata } from '../image-editor/types';

export interface ImageCanvasSource {
  path: string;
  name: string;
  mimeType: string;
  documentOutput?: string | null;
}

export default function ImageCanvasWindow({ image }: { image: ImageCanvasSource }) {
  const [source, setSource] = useState<Blob>();
  const [error, setError] = useState('');
  const controller = useRef<ImageEditorController | null>(null);
  const finishing = useRef(false);
  const documentSaved = useRef(false);
  const register = useCallback((value: ImageEditorController) => { controller.current = value; }, []);
  const cancelClose = useCallback(() => {
    void invoke('native_specialty_cancel_close')
      .catch((reason: unknown) => showToast('无法取消关闭：' + String(reason), 'error'));
  }, []);

  useEffect(() => {
    let live = true;
    async function load() {
      const bytes = await invoke<ArrayBuffer>('native_specialty_image_read');
      if (!live) return;
      try {
        const draft = await invoke<string | null>('native_specialty_image_draft');
        if (live && draft) updateImageEditorDraft(image.path, restoreImageDraft(draft));
      } catch (reason) {
        if (live) showToast('无法恢复图片暂存：' + String(reason), 'warning');
      }
      if (live) setSource(new Blob([bytes], { type: image.mimeType }));
    }
    void load().catch((reason: unknown) => { if (live) setError(String(reason)); });
    return () => { live = false; };
  }, [image]);

  useEffect(() => {
    const window = getCurrentWindow();
    let live = true;
    let unlisten: (() => void) | undefined;
    void window.onCloseRequested(event => {
      event.preventDefault();
      if (finishing.current) return;
      if (controller.current) controller.current.requestClose();
      else void window.destroy();
    }).then(remove => { if (live) unlisten = remove; else remove(); })
      .catch((reason: unknown) => showToast('无法监听窗口关闭：' + String(reason), 'error'));
    return () => { live = false; unlisten?.(); };
  }, []);

  const close = useCallback((reason: ImageEditorClose) => {
    if (finishing.current) return;
    finishing.current = true;
    const finish = async () => {
      const history = reason === 'suspend' ? getImageEditorDraft(image.path) : undefined;
      const draft = history ? archiveImageDraft(history) : null;
      await invoke<void>('native_specialty_store_image_draft', { draft, commitDocument: reason === 'saved' && documentSaved.current });
      await getCurrentWindow().destroy();
    };
    void finish().catch((failure: unknown) => {
      finishing.current = false;
      cancelClose();
      showToast('关闭失败：' + String(failure), 'error');
    });
  }, [image.path, cancelClose]);

  const options = useMemo<ImageEditorOptions | undefined>(() => {
    if (!source) return undefined;
    const write = async (path: string, blob: Blob, signal?: AbortSignal) => {
      if (signal?.aborted) return false;
      const bytes = new Uint8Array(await blob.arrayBuffer());
      if (signal?.aborted) return false;
      const result = await writeImageEdit(path, bytes);
      if (!result.ok) throw new Error(result.error?.kind === 'io' ? result.error.message : '图片保存失败');
      return true;
    };
    const saveCopy = async (blob: Blob, output: ImageEditorSaveMetadata, signal?: AbortSignal) => {
      const base = (image.documentOutput ? image.name : image.path).replace(/\.[^./\\]+$/, '');
      const path = await save({
        title: '保存编辑后的图片',
        defaultPath: `${base}-edited.${output.extension}`,
        filters: [{ name: output.extension.toUpperCase(), extensions: [output.extension] }],
      });
      if (!path) return false;
      documentSaved.current = false;
      return write(path, blob, signal);
    };
    return {
      key: image.path,
      src: source,
      name: image.name,
      saveLabel: image.documentOutput ? '保存到文档' : '另存为',
      onCloseCancelled: cancelClose,
      onSaveCopy: image.documentOutput ? saveCopy : undefined,
      onSave: image.documentOutput ? async (blob, output, signal) => {
        const saved = await write(`${image.documentOutput}\\edited.${output.extension}`, blob, signal);
        documentSaved.current = saved;
        return saved;
      } : saveCopy,
    };
  }, [source, image, cancelClose]);

  if (!options) return <div className="specialty-status" role={error ? 'alert' : 'status'}>
    {error || '正在打开图片…'}
    {error && <button type="button" onClick={() => void getCurrentWindow().destroy()}>关闭</button>}
  </div>;
  return <ImageEditDialog options={options} register={register} close={close} />;
}
