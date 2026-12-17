import { beforeEach, expect, it, vi } from 'vitest';
import { act, createElement } from 'react';
import { createRoot } from 'react-dom/client';
import { invoke } from '@tauri-apps/api/core';
import { save } from '@tauri-apps/plugin-dialog';
import { bumpDocumentRevision, getDocumentRevision, registerEditorCapabilities, resetEditorRegistryForTest } from '@/core/editor/editorRegistry';
import { TooltipProvider } from '@/components/Tooltip';
import { BitableEditor } from '@/features/bitable/BitableEditor';
import { parseBitableDocument } from '@/features/bitable/bitableConverter';
import { writeDocument } from '@/core/ipc/commands';
import { saveSpecialty } from '@/features/specialty/saveSpecialty';
import { hasUnsavedWork } from '@/features/staging/stagingPolicy';
import { useDocumentStore } from '@/stores/documentStore';
import { useWindowStore } from '@/stores/windowStore';

vi.mock('@tauri-apps/plugin-dialog', () => ({ save: vi.fn() }));
vi.mock('@tauri-apps/api/core', async importOriginal => ({
  ...await importOriginal<typeof import('@tauri-apps/api/core')>(), invoke: vi.fn(),
}));
vi.mock('@/core/ipc/commands', () => ({
  writeDocument: vi.fn(), setDocumentDirty: vi.fn().mockResolvedValue(undefined),
}));

const key = '未命名.bitable';
const path = 'C:\\笔记\\项目.bitable';
const result = { ok: true, mtime: 1, size: 12, error: null };
const tab = () => useWindowStore.getState().getTab(key);
const doc = () => useDocumentStore.getState().getDocument(key);
function edit(content: string) {
  bumpDocumentRevision(key);
  useDocumentStore.getState().setContent(key, content);
  useWindowStore.getState().setTabDirty(key, true);
}

beforeEach(() => {
  vi.clearAllMocks();
  resetEditorRegistryForTest();
  useWindowStore.setState({ tabs: [], activeKey: null });
  useDocumentStore.setState({ documents: new Map() });
  useDocumentStore.getState().upsertFromPayload({
    key, displayName: key, dirPath: '', kind: 'bitable', language: 'json',
    content: '', encoding: 'utf8', eol: 'lf', size: 0, mtime: 0, readonly: false,
  });
  useWindowStore.getState().openTab({
    key, path: null, displayName: key, kind: 'bitable', language: 'json', isDirty: false,
    isPreview: false, isDetached: false, viewMode: 'visual', externalStatus: 'clean',
  });
});

function installEditor() {
  registerEditorCapabilities({
    docKey: key, instanceId: 'bitable', getRevision: () => getDocumentRevision(key),
    flush: async () => ({ docKey: key, instanceId: 'bitable', revision: getDocumentRevision(key), content: doc()!.content ?? '' }),
    getSelectedText: () => '', focus: () => {}, canSuspend: () => true,
  });
  edit('第一版');
}

it('多维表格实际编辑器新建记录后，首次保存及暂存的文件可恢复对应行', async () => {
  const host = document.body.appendChild(document.createElement('div'));
  const root = createRoot(host);
  vi.stubGlobal('IS_REACT_ACT_ENVIRONMENT', true);
  const click = async (name: string) => {
    const button = Array.from(document.querySelectorAll('button')).find(item => item.textContent === name);
    expect(button, name).toBeDefined();
    await act(async () => button!.click());
  };
  const rows = parseBitableDocument('').rows.length;
  try {
    await act(async () => root.render(createElement(TooltipProvider, { children: createElement(BitableEditor, { docKey: key }) })));
    expect(hasUnsavedWork(key)).toBe(false);
    for (const [mode, count] of [['save', rows + 1], ['stage', rows + 2]] as const) {
      await click('新建记录');
      await click('新建一行');
      expect(hasUnsavedWork(key)).toBe(true);
      if (mode === 'save') vi.mocked(save).mockResolvedValueOnce(path);
      vi.mocked(invoke).mockResolvedValueOnce({ path, result });
      await act(async () => { expect(await saveSpecialty(key, mode)).toBe(true); });
      const data = vi.mocked(invoke).mock.calls.at(-1)![1] as { content: string };
      expect(parseBitableDocument(data.content).rows).toHaveLength(count);
      expect(hasUnsavedWork(key)).toBe(false);
    }
  } finally {
    await act(async () => root.unmount());
    host.remove();
    vi.unstubAllGlobals();
  }
});

it('取消首次另存保留无路径草稿和修改', async () => {
  installEditor();
  vi.mocked(save).mockResolvedValueOnce(null);
  expect(await saveSpecialty(key, 'save')).toBe(false);
  expect(tab()?.path).toBeNull();
  expect(hasUnsavedWork(key)).toBe(true);
  expect(invoke).not.toHaveBeenCalled();
});

it('首次保存绑定新路径，后续保存复用会话，另存失败仍保留后续修改', async () => {
  installEditor();
  vi.mocked(save).mockResolvedValueOnce(path);
  vi.mocked(invoke).mockResolvedValueOnce({ path, result });
  expect(await saveSpecialty(key, 'save')).toBe(true);
  expect(invoke).toHaveBeenCalledWith('native_specialty_save_as', expect.objectContaining({ path, content: '第一版' }));
  expect(tab()?.path).toBe(path);
  expect(doc()?.displayName).toBe('项目.bitable');
  expect(hasUnsavedWork(key)).toBe(false);
  edit('第二版');
  vi.mocked(writeDocument).mockResolvedValueOnce(result);
  expect(await saveSpecialty(key, 'save')).toBe(true);
  expect(save).toHaveBeenCalledTimes(1);
  expect(writeDocument).toHaveBeenCalledWith(key, '第二版', 'utf8', 'lf');
  edit('第三版');
  vi.mocked(save).mockResolvedValueOnce('C:\\笔记\\其他.bitable');
  vi.mocked(invoke).mockRejectedValueOnce(new Error('拒绝写入'));
  await expect(saveSpecialty(key, 'saveAs')).rejects.toThrow('拒绝写入');
  expect(tab()?.path).toBe(path);
  expect(doc()?.baselineContent).toBe('第二版');
  expect(hasUnsavedWork(key)).toBe(true);
});

it('暂存跳过选址，提交编辑中的单元格，并保留写入期间的新输入', async () => {
  installEditor();
  const editor = document.createElement('div');
  editor.className = 'specialty-editor';
  const cell = editor.appendChild(document.createElement('input'));
  document.body.appendChild(editor);
  cell.addEventListener('blur', () => edit('单元格'));
  cell.focus();
  vi.mocked(invoke).mockImplementationOnce(async () => {
    edit('更新的输入');
    return { path, result };
  });
  try {
    expect(await saveSpecialty(key, 'stage')).toBe(true);
    expect(invoke).toHaveBeenCalledWith('native_specialty_save_as', expect.objectContaining({ path: null, content: '单元格' }));
    expect(save).not.toHaveBeenCalled();
    expect(doc()?.baselineContent).toBe('单元格');
    expect(doc()?.content).toBe('更新的输入');
    expect(hasUnsavedWork(key)).toBe(true);
  } finally { editor.remove(); }
});
