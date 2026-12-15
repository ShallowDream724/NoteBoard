import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { getCurrentWindow } from '@tauri-apps/api/window';
import { save } from '@tauri-apps/plugin-dialog';
import { writeImageEdit } from '../../core/ipc/commands';
import { ToastContainer } from '../../components/Toast';
import { TooltipProvider } from '../../components/Tooltip';
import { useSettingsStore } from '../../stores/settingsStore';
import { showToast } from '../../stores/toastStore';
import { ImageEditDialog } from '../image-editor/ImageEditDialog';
import { archiveImageDraft, restoreImageDraft } from '../image-editor/draftArchive';
import { getImageEditorDraft, updateImageEditorDraft } from '../image-editor/sessions';
import type { ImageEditorClose, ImageEditorController, ImageEditorOptions, ImageEditorSaveMetadata } from '../image-editor/types';
import { updateCloseReply, useSpecialtyClose } from './updateClose';
import { loadCanvasImage, notifyImagePainted, type ImageCanvasSource } from './imageStartup';
import './specialty.css';

type Launch = ReturnType<typeof loadCanvasImage>;

export function NativeImageCanvas({ launch }: { launch: Launch }) {
  return <TooltipProvider>
    <ImageCanvasWindow launch={launch} />
    <ToastContainer />
  </TooltipProvider>;
}

export default function ImageCanvasWindow({ image: knownImage, launch }:
  { image: ImageCanvasSource; launch?: never } | { launch: Launch; image?: never }) {
  const [loaded, setLoaded] = useState<{ image: ImageCanvasSource; source: Blob }>();
  const image = loaded?.image;
  const onReady = launch ? notifyImagePainted : undefined;
  const [error, setError] = useState('');
  const controller = useRef<ImageEditorController | null>(null);
  const finishing = useRef(false);
  const documentSaved = useRef(false);
  const review = useRef<{ token: number; reason?: ImageEditorClose; approved: boolean } | null>(null);
  const [waiting, setWaiting] = useState(false);
  const [held, setHeld] = useState(false);
  const register = useCallback((value: ImageEditorController) => { controller.current = value; }, []);
  const cancelClose = useCallback(() => {
    const current = review.current;
    const cancel = current ? updateCloseReply(current.token, false) : invoke('native_specialty_cancel_close');
    if (current) {
      review.current = null;
      controller.current?.resumeClose();
      setWaiting(false);
      setHeld(false);
    }
    void cancel
      .catch((reason: unknown) => showToast('无法取消关闭：' + String(reason), 'error'));
  }, []);

  useEffect(() => {
    let live = true;
    async function load() {
      const [result] = await Promise.all([
        launch ?? loadCanvasImage(knownImage),
        launch && useSettingsStore.getState().init({ syncDocumentPolicies: false }),
      ]);
      if (!live) return;
      if (!result.ok) { setError(result.error); return; }
      const { image, source, draft, warning } = result;
      if (warning) showToast('无法恢复图片暂存：' + warning, 'warning');
      try {
        if (draft) updateImageEditorDraft(image.path, restoreImageDraft(draft));
      } catch (reason) {
        showToast('无法恢复图片暂存：' + String(reason), 'warning');
      }
      setLoaded({ image, source });
    }
    void load().catch((reason: unknown) => { if (live) setError(String(reason)); });
    return () => { live = false; };
  }, [knownImage, launch]);
  useEffect(() => { if (error) onReady?.(); }, [error, onReady]);

  const store = useCallback(async (reason: ImageEditorClose) => {
    if (!image) return;
    const history = reason === 'suspend' ? getImageEditorDraft(image.path) : undefined;
    const draft = history ? archiveImageDraft(history) : null;
    await invoke<void>('native_specialty_store_image_draft', { draft, commitDocument: reason === 'saved' && documentSaved.current });
  }, [image]);

  const close = useCallback((reason: ImageEditorClose, token: number | null) => {
    if (token !== null) {
      const current = review.current;
      if (current?.token !== token || current.approved) return;
      current.reason = reason;
      setHeld(true);
      const approve = async () => {
        if (reason === 'suspend') await store(reason);
        if (review.current !== current) return;
        current.approved = true;
        await updateCloseReply(token, true, reason === 'saved' && documentSaved.current);
      };
      void approve().catch((failure: unknown) => {
        cancelClose();
        showToast('无法确认关闭：' + String(failure), 'error');
      });
      return;
    }
    if (finishing.current) return;
    finishing.current = true;
    const finish = async () => {
      await store(reason);
      await getCurrentWindow().destroy();
    };
    void finish().catch((failure: unknown) => {
      finishing.current = false;
      cancelClose();
      showToast('关闭失败：' + String(failure), 'error');
    });
  }, [cancelClose, store]);

  const prepare = useCallback(() => {
    const current = review.current;
    if (!current || current.approved || current.reason) return;
    if (controller.current?.requestClose(current.token)) {
      setWaiting(false);
    } else if (error) {
      current.approved = true;
      setHeld(true);
      setWaiting(false);
      void updateCloseReply(current.token, true);
    } else {
      setWaiting(true);
    }
  }, [error]);

  useEffect(() => {
    if (!waiting) return;
    const timer = window.setInterval(prepare, 150);
    return () => window.clearInterval(timer);
  }, [prepare, waiting]);

  useSpecialtyClose(async command => {
    if (!command) {
      if (finishing.current) return;
      if (controller.current) controller.current.requestClose();
      else await getCurrentWindow().destroy();
    } else if (command.phase === 'prepare') {
      if (review.current?.token === command.token) return;
      review.current = { token: command.token, approved: false };
      prepare();
    } else if (command.phase === 'abort') {
      if (review.current?.token === command.token) {
        review.current = null;
        controller.current?.resumeClose();
        setWaiting(false);
        setHeld(false);
      }
      await updateCloseReply(command.token, false);
    } else if (review.current?.token === command.token && review.current.approved) {
      const reason = review.current.reason;
      if (reason && reason !== 'suspend') await store(reason);
      await getCurrentWindow().destroy();
    }
  });

  const options = useMemo<ImageEditorOptions | undefined>(() => {
    if (!loaded || !image) return undefined;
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
      src: loaded.source,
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
  }, [loaded, image, cancelClose]);

  if (!options) return <div className="specialty-status" role={error ? 'alert' : 'status'}>
    {error || '正在打开图片…'}
    {waiting && <button type="button" onClick={cancelClose}>取消更新</button>}
    {error && <button type="button" disabled={held} onClick={() => void getCurrentWindow().destroy()}>关闭</button>}
  </div>;
  return <ImageEditDialog options={options} register={register} close={close} held={held} cancelWaiting={waiting ? cancelClose : undefined} onReady={onReady} />;
}
