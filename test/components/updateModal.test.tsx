import { act, type ReactNode } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { UpdateModal } from '../../src/components/UpdateModal';
import { UpdateStatus } from '../../src/components/statusbar/UpdateStatus';
import { renderUpdateReleaseNotes } from '../../src/components/updateReleaseNotes';
import * as ipc from '../../src/core/ipc/commands';
import { useSettingsStore } from '../../src/stores/settingsStore';
import { useUpdateStore } from '../../src/stores/updateStore';

vi.mock('../../src/core/ipc/commands', () => ({ prepareUpdate: vi.fn(), restartToUpdate: vi.fn(), openExternalUrl: vi.fn() }));
vi.mock('../../src/components/Tooltip', () => ({ Tooltip: ({ children }: { children: ReactNode }) => children }));

let root: Root;
const release = { currentVersion: '1.0.1', latestVersion: '1.0.2', updateAvailable: true, releaseUrl: 'https://github.com/ShallowDream724/NoteBoard/releases/tag/v1.0.2', installerDownloadUrl: 'https://github.com/ShallowDream724/NoteBoard/releases/download/v1.0.2/NoteBoard.exe', installerAssetName: 'NoteBoard.exe', installerSize: 1024, releaseBody: '## 编辑体验\n\n- **表格**选择更稳定。\n- 查看[完整说明](https://github.com/ShallowDream724/NoteBoard/releases)。' };
beforeEach(() => {
  vi.stubGlobal('IS_REACT_ACT_ENVIRONMENT', true);
  const host = document.createElement('div');
  document.body.append(host);
  root = createRoot(host);
  vi.resetAllMocks();
  vi.mocked(ipc.openExternalUrl).mockResolvedValue(true);
  useSettingsStore.setState({ initialized: true });
  useUpdateStore.setState({ modalOpen: true, updateResult: release, installation: null, checkError: null, checking: false });
});
afterEach(async () => { await act(async () => root.unmount()); document.body.replaceChildren(); vi.unstubAllGlobals(); });
const button = (name: string) => [...document.querySelectorAll<HTMLButtonElement>('button')].find(element => element.textContent === name)!;

describe('更新内容与显式操作', () => {
  it('renders headings and lists while rejecting executable markup and external images', () => {
    const host = document.createElement('div');
    host.innerHTML = renderUpdateReleaseNotes('## 更新\n\n- **改进**\n\n<script>alert(1)</script>\n\n[unsafe](javascript:alert(1))\n\n![截图](https://example.com/tracker.png)');
    expect(host.querySelector('h2')?.textContent).toBe('更新');
    expect(host.querySelector('li strong')?.textContent).toBe('改进');
    expect(host.querySelector('script, img, a')).toBeNull();
    expect(host.textContent).toContain('<script>alert(1)</script>');
    expect(host.textContent).toContain('截图');
  });
  it('opening notes never downloads, and a note link opens externally without navigating the app', async () => {
    await act(async () => root.render(<UpdateModal />));
    expect(document.querySelector('.update-release-notes h2')?.textContent).toBe('编辑体验');
    expect(ipc.prepareUpdate).not.toHaveBeenCalled();
    const event = new MouseEvent('click', { bubbles: true, cancelable: true });
    await act(async () => document.querySelector('a')!.dispatchEvent(event));
    expect(event.defaultPrevented).toBe(true);
    expect(ipc.openExternalUrl).toHaveBeenCalledExactlyOnceWith('https://github.com/ShallowDream724/NoteBoard/releases');
  });
  it('allows closing during a download and keeps its failure and retry visible when reopened', async () => {
    let rejectDownload!: (error: Error) => void;
    vi.mocked(ipc.prepareUpdate).mockReturnValue(new Promise((_, reject) => { rejectDownload = reject; }));
    await act(async () => root.render(<UpdateModal />));
    await act(async () => button('下载更新').click());
    expect(ipc.prepareUpdate).toHaveBeenCalledExactlyOnceWith(release.latestVersion);
    expect(button('稍后').disabled).toBe(false);
    await act(async () => document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true })));
    expect(useUpdateStore.getState()).toMatchObject({ modalOpen: false, installation: { phase: 'downloading' } });
    await act(async () => rejectDownload(new Error('network unavailable')));
    await act(async () => useUpdateStore.getState().openModal());
    expect(document.querySelector('[role="alert"]')?.textContent).toContain('network unavailable');
    expect(button('重新下载').disabled).toBe(false);
  });
  it('a release without an installable asset offers its release-page fallback', async () => {
    useUpdateStore.setState({ updateResult: { ...release, installerAssetName: undefined } });
    await act(async () => root.render(<UpdateModal />));
    expect(button('下载更新')).toBeUndefined();
    expect(button('重启更新')).toBeUndefined();
    expect(button('发布页').disabled).toBe(false);
    expect(document.body.textContent).toContain('此版本暂无可用安装包');
  });
  it('restarts directly from the status bar once and restores the ready action after cancellation', async () => {
    let finishRestart!: () => void;
    vi.mocked(ipc.restartToUpdate).mockReturnValue(new Promise(resolve => { finishRestart = resolve; }));
    useUpdateStore.setState({ modalOpen: false, installation: { phase: 'ready' } });
    await act(async () => root.render(<><UpdateStatus /><UpdateModal /></>));
    await act(async () => {
      const restart = button('重启更新');
      restart.click();
      restart.click();
    });
    expect(ipc.restartToUpdate).toHaveBeenCalledExactlyOnceWith(release.latestVersion);
    expect(useUpdateStore.getState().modalOpen).toBe(false);
    expect(button('正在重启更新').disabled).toBe(true);
    await act(async () => finishRestart());
    expect(button('重启更新').disabled).toBe(false);
    expect(document.querySelector('[role="alert"]')).toBeNull();
  });
  it('shows restart failures in the update details with a retry action', async () => {
    vi.mocked(ipc.restartToUpdate).mockRejectedValue('无法启动安装程序');
    useUpdateStore.setState({ modalOpen: false, installation: { phase: 'ready' } });
    await act(async () => root.render(<><UpdateStatus /><UpdateModal /></>));
    await act(async () => button('重启更新').click());
    await act(async () => button('重启更新失败').click());
    expect(document.querySelector('[role="alert"]')?.textContent).toContain('无法启动安装程序');
    expect(button('重启更新').disabled).toBe(false);
  });
});
