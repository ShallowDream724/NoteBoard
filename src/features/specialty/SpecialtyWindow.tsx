import { lazy, Suspense, useCallback, useEffect, useRef, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { getCurrentWindow } from '@tauri-apps/api/window';
import { FilePenLine, Save } from 'lucide-react';
import { TooltipProvider } from '../../components/Tooltip';
import { ToastContainer } from '../../components/Toast';
import type { DocumentPayload } from '../../core/ipc/types';
import { getEditorCapabilities } from '../../core/editor/editorRegistry';
import { useDocumentStore } from '../../stores/documentStore';
import { useLayoutStore } from '../../stores/layoutStore';
import { useSettingsStore } from '../../stores/settingsStore';
import { showToast } from '../../stores/toastStore';
import { useWindowStore } from '../../stores/windowStore';
import { loaderFactories } from '../editor-host/editorLoaderFactories';
import type { PrintSource } from './PrintPreview';
import {
  beginClosing,
  drainDocumentWrites,
  endClosing,
  flushDocument,
} from '../session/documentSession';
import { commitFocusedInput, saveSpecialty, type SaveIntent } from './saveSpecialty';
import { hasUnsavedWork } from '../staging/stagingPolicy';
import type { ImageCanvasSource } from './imageStartup';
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
const PrintPreview = lazy(() => import('./PrintPreview'));
const ImageCanvasWindow = lazy(() => import('./ImageCanvasWindow'));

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
          path: doc.dirPath ? doc.key : null,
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

  if (payload?.mode === 'print') return <Suspense fallback={<div className="specialty-status" role="status">正在准备导出…</div>}>
    <PrintPreview snapshot={payload.snapshot} />
  </Suspense>;
  return <TooltipProvider>
    {payload?.mode === 'file' ? <FileEditor doc={payload.document} />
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
  const tab = useWindowStore(state => state.getTab(doc.key));
  const displayName = tab?.displayName ?? doc.displayName;
  const readonly = useDocumentStore(state => state.getDocument(doc.key)?.readonly ?? doc.readonly);
  const [saving, setSaving] = useState(false);
  const [closeState, setCloseState] = useState<'idle' | 'checking' | 'confirm' | 'approved'>('idle');
  const closePending = useRef<'normal' | number | null>(null);
  const approved = useRef<number | null>(null);
  const saveInFlight = useRef<Promise<boolean> | null>(null);

  const save = useCallback((intent: SaveIntent = 'save') => {
    if (saveInFlight.current) return saveInFlight.current;
    setSaving(true);
    const task = saveSpecialty(doc.key, intent).catch((error: unknown) => {
      showToast('保存失败：' + String(error), 'error');
      return false;
    }).finally(() => {
      saveInFlight.current = null;
      setSaving(false);
    });
    saveInFlight.current = task;
    return task;
  }, [doc.key]);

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
      await commitFocusedInput();
      await saveInFlight.current;
      await drainDocumentWrites(doc.key);
      if (closePending.current !== intent) return;
      // A Draw.io iframe may still be editing a node before its first autosave.
      if (doc.kind === 'drawio' && getEditorCapabilities(doc.key)?.hasUnconfirmedInput?.()
        && !hasUnsavedWork(doc.key)) {
        const captured = await flushDocument(doc.key, 'save');
        if (closePending.current !== intent) return;
        if (!captured) throw new Error('无法取得最新的 Draw.io 图表。');
      }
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
  }, [approve, doc.key, doc.kind]);

  const editorSave = useCallback(() => closePending.current === null
    ? save() : Promise.resolve(false), [save]);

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
      if ((event.ctrlKey || event.metaKey) && !event.altKey && event.key.toLowerCase() === 's') {
        event.preventDefault();
        event.stopPropagation();
        if (closeState === 'idle') void save(event.shiftKey ? 'saveAs' : 'save');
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
  const saveAndClose = async (mode: SaveIntent) => {
    const intent = closePending.current;
    if (await save(mode) && closePending.current === intent && !hasUnsavedWork(doc.key)) await approve();
  };
  return <div className="specialty-shell">
    {!presenting && <header className="specialty-toolbar">
      <strong title={tab?.path ?? displayName}>{displayName}{tab?.isDirty ? ' ●' : ''}</strong>
      <button type="button" onClick={() => void save('saveAs')} disabled={saving || closeState !== 'idle'} title="另存为 (Ctrl+Shift+S)">
        <FilePenLine size={15} />另存为
      </button>
      <button type="button" onClick={() => void save()} disabled={readonly || saving || closeState !== 'idle'} title="保存 (Ctrl+S)">
        <Save size={15} />{saving ? '保存中…' : '保存'}
      </button>
    </header>}
    <main className="specialty-editor" inert={closeState !== 'idle'}>
      <Suspense fallback={<div className="specialty-status" role="status">正在加载编辑器…</div>}>
        <Editor docKey={doc.key} onSave={editorSave} />
      </Suspense>
    </main>
    {closeState === 'confirm' && <div className="specialty-close-backdrop">
      <section className="specialty-close-dialog" role="alertdialog" aria-modal="true" aria-labelledby="specialty-close-title"
        onKeyDown={event => { if (event.key === 'Escape' && !saving) resume(); }}>
        <h2 id="specialty-close-title">保留对 {displayName} 的修改？</h2>
        <div className="specialty-close-actions">
          <button type="button" autoFocus onClick={resume} disabled={saving}>继续编辑</button>
          <button type="button" onClick={() => void approve()} disabled={saving}>放弃修改</button>
          <button type="button" onClick={() => void saveAndClose('stage')} disabled={saving}>暂存</button>
          <button type="button" onClick={() => void saveAndClose(readonly ? 'saveAs' : 'save')} disabled={saving}>{readonly ? '另存并关闭' : '保存并关闭'}</button>
        </div>
      </section>
    </div>}
  </div>;
}
