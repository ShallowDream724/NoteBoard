import { lazy, Suspense, useCallback, useEffect, useRef, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { getCurrentWindow } from '@tauri-apps/api/window';
import { Save } from 'lucide-react';
import { TooltipProvider } from '../../components/Tooltip';
import { ToastContainer } from '../../components/Toast';
import type { DocumentPayload } from '../../core/ipc/types';
import { useDocumentStore } from '../../stores/documentStore';
import { useLayoutStore } from '../../stores/layoutStore';
import { useSettingsStore } from '../../stores/settingsStore';
import { showToast } from '../../stores/toastStore';
import { useWindowStore } from '../../stores/windowStore';
import { loaderFactories } from '../editor-host/editorLoaderFactories';
import { parentDirectory } from '../explorer/pathUtils';
import {
  beginClosing,
  drainDocumentWrites,
  endClosing,
  flushDocument,
  writeDocumentWithBarrier,
} from '../session/documentSession';
import { hasUnsavedWork } from '../staging/stagingPolicy';
import type { ImageCanvasSource } from './ImageCanvasWindow';
import { updateCloseReply, useSpecialtyClose } from './updateClose';
import './specialty.css';

const editors = {
  board: lazy(loaderFactories.board),
  mindmap: lazy(loaderFactories.mindmap),
  drawio: lazy(loaderFactories.drawio),
  bitable: lazy(loaderFactories.bitable),
};
type SpecialtyKind = keyof typeof editors;
type SpecialtyDocument = DocumentPayload & { kind: SpecialtyKind };
const ExportModal = lazy(async () => ({ default: (await import('../export/ExportModal')).ExportModal }));
const ImageCanvasWindow = lazy(() => import('./ImageCanvasWindow'));

type PrintSource = { title: string; path: string | null; kind: 'markdown' | 'noteboard'; source: string };
type Payload = { mode: 'file'; document: SpecialtyDocument } | { mode: 'print'; snapshot: PrintSource } | { mode: 'image'; image: ImageCanvasSource };

export default function SpecialtyWindow() {
  const [payload, setPayload] = useState<Payload>();
  const [error, setError] = useState('');
  useEffect(() => {
    let mounted = true;
    const load = async () => {
      const [data] = await Promise.all([
        invoke<Payload>('native_specialty_payload'),
        useSettingsStore.getState().init(),
      ]);
      if (!mounted) return;
      if (data.mode === 'file') {
        const doc = data.document;
        if (!Object.hasOwn(editors, doc.kind)) throw new Error('此文档没有专用编辑器');
        useDocumentStore.getState().upsertFromPayload(doc);
        useWindowStore.getState().openTab({
          key: doc.key,
          path: doc.key,
          displayName: doc.displayName,
          kind: doc.kind,
          language: doc.language,
          isDirty: false,
          isPreview: false,
          isDetached: false,
          viewMode: 'visual',
          externalStatus: 'clean',
        });
      }
      setPayload(data);
    };
    void load().catch((reason: unknown) => { if (mounted) setError(String(reason)); });
    return () => { mounted = false; };
  }, []);

  return <TooltipProvider>
    {payload?.mode === 'file' ? <FileEditor doc={payload.document} />
      : payload?.mode === 'print' ? <PrintPreview snapshot={payload.snapshot} />
      : payload?.mode === 'image' ? <Suspense fallback={<div className="specialty-status" role="status">正在打开图片…</div>}>
        <ImageCanvasWindow image={payload.image} />
      </Suspense>
      : error ? <div className="specialty-status" role="alert">{error}</div>
      : <div className="specialty-status" role="status">正在打开文档…</div>}
    <ToastContainer />
  </TooltipProvider>;
}

function FileEditor({ doc }: { doc: SpecialtyDocument }) {
  const Editor = editors[doc.kind];
  const presenting = useLayoutStore(state => doc.kind === 'board' && state.boardPresentationMode);
  const dirty = useWindowStore(state => state.getTab(doc.key)?.isDirty ?? false);
  const [saving, setSaving] = useState(false);
  const [closeState, setCloseState] = useState<'idle' | 'checking' | 'confirm' | 'approved'>('idle');
  const closePending = useRef<'normal' | number | null>(null);
  const approved = useRef<number | null>(null);
  const saveInFlight = useRef<Promise<boolean> | null>(null);

  const save = useCallback(() => {
    if (saveInFlight.current) return saveInFlight.current;
    if (doc.readonly) return Promise.resolve(false);
    setSaving(true);
    const write = async () => {
      const captured = await flushDocument(doc.key, 'save');
      if (captured?.content == null) {
        showToast('暂时无法取得最新文档，请重试保存', 'warning');
        return false;
      }
      return writeDocumentWithBarrier(doc.key, captured.content, { revision: captured.revision });
    };
    const task = write().catch((error: unknown) => {
      showToast('保存失败：' + String(error), 'error');
      return false;
    }).finally(() => {
      saveInFlight.current = null;
      setSaving(false);
    });
    saveInFlight.current = task;
    return task;
  }, [doc.key, doc.readonly]);

  const destroy = useCallback(async () => {
    beginClosing(doc.key);
    try {
      await drainDocumentWrites(doc.key);
      await getCurrentWindow().destroy();
    } catch (error) {
      endClosing(doc.key);
      closePending.current = null;
      setCloseState('idle');
      showToast('关闭失败：' + String(error), 'error');
    }
  }, [doc.key]);

  const approve = useCallback(async () => {
    const token = closePending.current;
    if (token === 'normal') await destroy();
    else if (typeof token === 'number') {
      beginClosing(doc.key);
      approved.current = token;
      setCloseState('approved');
      try {
        await drainDocumentWrites(doc.key);
        if (approved.current !== token) return;
        await updateCloseReply(token, true);
      } catch (error) {
        if (approved.current !== token) return;
        endClosing(doc.key);
        approved.current = null;
        setCloseState('confirm');
        showToast('无法确认关闭：' + String(error), 'error');
      }
    }
  }, [destroy, doc.key]);

  const requestClose = useCallback(async (intent: 'normal' | number) => {
    if (closePending.current !== null) {
      if (typeof intent === 'number' && closePending.current !== intent) await updateCloseReply(intent, false);
      return;
    }
    closePending.current = intent;
    setCloseState('checking');
    try {
      await saveInFlight.current;
      await drainDocumentWrites(doc.key);
      if (closePending.current !== intent) return;
      // Capturing an untouched scene can normalize its JSON. Use the editor's
      // live dirty and draft state for the close decision.
      if (hasUnsavedWork(doc.key)) {
        setCloseState('confirm');
        return;
      }
      await approve();
    } catch (error) {
      if (closePending.current !== intent) return;
      setCloseState('confirm');
      showToast('无法检查最新文档：' + String(error), 'error');
    }
  }, [approve, doc.key]);

  useSpecialtyClose(async command => {
    if (!command) await requestClose('normal');
    else if (command.phase === 'prepare') await requestClose(command.token);
    else if (command.phase === 'abort') {
      if (closePending.current === command.token) {
        if (approved.current === command.token) endClosing(doc.key);
        closePending.current = null;
        approved.current = null;
        setCloseState('idle');
      }
      await updateCloseReply(command.token, false);
    } else if (approved.current === command.token) await destroy();
  });

  useEffect(() => {
    const keydown = (event: KeyboardEvent) => {
      if ((event.ctrlKey || event.metaKey) && !event.shiftKey && event.key.toLowerCase() === 's') {
        event.preventDefault();
        if (closeState === 'idle') void save();
      }
    };
    window.addEventListener('keydown', keydown, true);
    return () => window.removeEventListener('keydown', keydown, true);
  }, [closeState, save]);

  const resume = () => {
    const intent = closePending.current;
    const cancel = typeof intent === 'number' ? updateCloseReply(intent, false) : invoke('native_specialty_cancel_close');
    void cancel.then(() => {
      if (closePending.current !== intent) return;
      closePending.current = null;
      setCloseState('idle');
    }).catch((error: unknown) => showToast('无法取消关闭：' + String(error), 'error'));
  };
  const saveAndClose = async () => {
    const intent = closePending.current;
    if (await save() && closePending.current === intent && !hasUnsavedWork(doc.key)) await approve();
  };
  return <div className="specialty-shell">
    {!presenting && <header className="specialty-toolbar">
      <strong title={doc.key}>{doc.displayName}{dirty ? ' ●' : ''}</strong>
      <button type="button" onClick={() => void save()} disabled={doc.readonly || saving || closeState !== 'idle'} title="保存 (Ctrl+S)">
        <Save size={15} />{saving ? '保存中…' : '保存'}
      </button>
    </header>}
    <main className="specialty-editor" inert={closeState !== 'idle'}>
      <Suspense fallback={<div className="specialty-status" role="status">正在加载编辑器…</div>}>
        <Editor docKey={doc.key} />
      </Suspense>
    </main>
    {closeState === 'confirm' && <div className="specialty-close-backdrop">
      <section className="specialty-close-dialog" role="alertdialog" aria-modal="true" aria-labelledby="specialty-close-title"
        onKeyDown={event => { if (event.key === 'Escape' && !saving) resume(); }}>
        <h2 id="specialty-close-title">保留对 {doc.displayName} 的修改？</h2>
        <div className="specialty-close-actions">
          <button type="button" autoFocus onClick={resume} disabled={saving}>继续编辑</button>
          <button type="button" onClick={() => void approve()} disabled={saving}>放弃修改</button>
          <button type="button" onClick={() => void saveAndClose()} disabled={saving || doc.readonly}>保存并关闭</button>
        </div>
      </section>
    </div>}
  </div>;
}

function PrintPreview({ snapshot }: { snapshot: PrintSource }) {
  const [phase, setPhase] = useState<'idle' | 'waiting' | 'approved'>('idle');
  const review = useRef<{ token: number; decided: boolean; approved: boolean } | null>(null);
  const busy = useRef(true);
  const close = useCallback(() => {
    if (!review.current) void getCurrentWindow().destroy();
  }, []);
  const approveWhenIdle = useCallback(async () => {
    const current = review.current;
    if (!current || busy.current || current.decided) return;
    current.decided = true;
    current.approved = true;
    setPhase('approved');
    await updateCloseReply(current.token, true);
  }, []);
  const onActivity = useCallback((active: boolean) => {
    busy.current = active;
    if (!active) void approveWhenIdle().catch(error => showToast('无法确认关闭：' + String(error), 'error'));
  }, [approveWhenIdle]);
  useSpecialtyClose(async command => {
    if (!command) { close(); return; }
    if (command.phase === 'prepare') {
      if (review.current?.token === command.token) return;
      review.current = { token: command.token, decided: false, approved: false };
      setPhase('waiting');
      await approveWhenIdle();
    } else if (command.phase === 'abort') {
      if (review.current?.token === command.token) {
        review.current = null;
        setPhase('idle');
      }
      await updateCloseReply(command.token, false);
    } else if (review.current?.token === command.token && review.current.approved) {
      await getCurrentWindow().destroy();
    }
  });
  const capture = useCallback(async (signal: AbortSignal) => {
    const { prepareDocument } = await import('../export/documentConversion');
    const directory = snapshot.path ? parentDirectory(snapshot.path) : '';
    signal.throwIfAborted();
    const result = await prepareDocument(snapshot.source, snapshot.title, directory, signal, snapshot.kind);
    return { ...result, source: snapshot.source, inputFormat: snapshot.kind };
  }, [snapshot]);
  const exported = useCallback(async (path: string, warnings?: string) => {
    try {
      await invoke<void>('native_specialty_export_complete', { path, warnings });
    } catch (error) {
      throw new Error('文件已导出，可在保存位置打开。' + String(error));
    }
  }, []);
  const print = useCallback((id: string, revision: number) =>
    invoke<void>('native_specialty_print_preview', { id, revision }), []);
  return <Suspense fallback={<div className="specialty-status" role="status">正在准备导出…</div>}>
    <div inert={phase !== 'idle'}>
      <ExportModal docKey="native-specialty-print" onClose={close} capture={capture} onExported={exported} onPrint={print} onActivity={onActivity} />
    </div>
    {phase === 'waiting' && <div className="specialty-close-backdrop">
      <section className="specialty-close-dialog" role="status">
        <p>正在等待打印或导出结束。</p>
        <button autoFocus onClick={() => {
          const pending = review.current;
          if (pending && !pending.decided) {
            pending.decided = true;
            void updateCloseReply(pending.token, false);
          }
        }}>取消更新</button>
      </section>
    </div>}
  </Suspense>;
}
