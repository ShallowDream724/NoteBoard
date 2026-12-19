import { useCallback, useEffect, useRef, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { getCurrentWindow } from '@tauri-apps/api/window';
import { TooltipProvider } from '../../components/Tooltip';
import { ToastContainer } from '../../components/Toast';
import { showToast } from '../../stores/toastStore';
import { ExportModal } from '../export/ExportModal';
import { parentDirectory } from '../explorer/pathUtils';
import { updateCloseReply, useSpecialtyClose } from './updateClose';
import './specialty.css';

export type PrintSource = { title: string; path: string | null; kind: 'markdown' | 'noteboard'; source: string };

export default function PrintPreview({ snapshot }: { snapshot: PrintSource }) {
  const [phase, setPhase] = useState<'idle' | 'waiting' | 'approved'>('idle');
  const review = useRef<{ token: number; decided: boolean; approved: boolean } | null>(null);
  const busy = useRef(true);
  // This window enables WebView2 zoom so touchpad pinches reach the page preview, which scales
  // the pages itself. Anywhere else a pinch or zoom key would scale the whole interface.
  useEffect(() => {
    const wheel = (event: WheelEvent) => { if (event.ctrlKey || event.metaKey) event.preventDefault(); };
    const key = (event: KeyboardEvent) => {
      if ((event.ctrlKey || event.metaKey) && ['+', '=', '-', '0'].includes(event.key)) event.preventDefault();
    };
    window.addEventListener('wheel', wheel, { passive: false });
    window.addEventListener('keydown', key);
    return () => {
      window.removeEventListener('wheel', wheel);
      window.removeEventListener('keydown', key);
    };
  }, []);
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
  const capture = useCallback(async () => ({
    title: snapshot.title, source: snapshot.source, inputFormat: snapshot.kind, sourcePath: snapshot.path ?? undefined,
    baseDirectory: snapshot.path ? parentDirectory(snapshot.path) : '',
  }), [snapshot]);
  const exported = useCallback(async (path: string, warnings?: string) => {
    try {
      await invoke<void>('native_specialty_export_complete', { path, warnings });
    } catch (error) {
      throw new Error('文件已导出，可在保存位置打开。' + String(error));
    }
  }, []);
  const print = useCallback((id: string, revision: number) =>
    invoke<void>('native_specialty_print_preview', { id, revision }), []);
  return <TooltipProvider>
    <div className="specialty-print" inert={phase !== 'idle'}>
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
    <ToastContainer />
  </TooltipProvider>;
}
