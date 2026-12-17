import { invoke } from '@tauri-apps/api/core';
import { save } from '@tauri-apps/plugin-dialog';
import type { WriteResult } from '../../core/ipc/types';
import { useDocumentStore } from '../../stores/documentStore';
import { useWindowStore } from '../../stores/windowStore';
import { normalizePath, parentDirectory } from '../explorer/pathUtils';
import { flushDocument, writeDocumentWithBarrier } from '../session/documentSession';

export type SaveIntent = 'save' | 'saveAs' | 'stage';
const formats = {
  board: { name: '自由画板', extensions: ['excalidraw', 'board', 'canvas'] },
  bitable: { name: '多维表格', extensions: ['bitable', 'table'] },
  mindmap: { name: '思维导图', extensions: ['mindmap'] },
  drawio: { name: 'Draw.io 架构图', extensions: ['drawio'] },
};

/** Commit the active cell/node, including changes that React batches on blur. */
export async function commitFocusedInput() {
  const element = document.activeElement;
  if (element instanceof HTMLElement && element.closest('.specialty-editor')
    && element.matches('input, textarea, [contenteditable="true"]')) {
    element.blur();
    await new Promise<void>(resolve => window.setTimeout(resolve, 0));
  }
}

/** One child owns one live editor. Keep its key and undo history across path changes. */
function bindPath(key: string, path: string) {
  const displayName = path.split(/[\\/]/).pop() || path;
  useDocumentStore.setState(state => {
    const doc = state.documents.get(key);
    if (!doc) return state;
    const documents = new Map(state.documents);
    documents.set(key, { ...doc, displayName, dirPath: parentDirectory(path), readonly: false, externalStatus: 'clean' });
    return { documents };
  });
  useWindowStore.setState(state => ({
    tabs: state.tabs.map(tab => tab.key === key
      ? { ...tab, path, displayName, externalStatus: 'clean' as const } : tab),
  }));
}

export async function saveSpecialty(key: string, intent: SaveIntent): Promise<boolean> {
  await commitFocusedInput();
  const tab = useWindowStore.getState().getTab(key);
  const doc = useDocumentStore.getState().getDocument(key);
  if (!doc || !tab || !Object.hasOwn(formats, doc.kind)) return false;
  let copy = intent !== 'save' || !tab.path || doc.readonly;
  let path: string | null = null;
  if (copy && intent !== 'stage') {
    const filter = formats[doc.kind as keyof typeof formats];
    path = await save({ defaultPath: tab.path ?? tab.displayName, filters: [filter] });
    if (!path) return false;
    if (tab.path && normalizePath(path).toLowerCase() === normalizePath(tab.path).toLowerCase()) {
      if (doc.readonly) throw new Error('请选择可写的新文件位置。');
      copy = false;
    }
  }
  const captured = await flushDocument(key, 'save');
  if (captured?.content == null) throw new Error('暂时无法取得最新文档，请重试保存。');
  return writeDocumentWithBarrier(key, captured.content, {
    revision: captured.revision,
    createOnly: copy,
    writeCopy: copy ? async (content, encoding, eol) => {
      const saved = await invoke<{ path: string; result: WriteResult }>('native_specialty_save_as', {
        path, content, encoding, eol,
      });
      if (saved.result.ok) bindPath(key, saved.path);
      return saved.result;
    } : undefined,
  });
}
