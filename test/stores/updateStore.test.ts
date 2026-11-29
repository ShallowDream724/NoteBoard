import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import { useUpdateStore } from '../../src/stores/updateStore';
import { useSettingsStore } from '../../src/stores/settingsStore';
import type { UpdateCheckResult } from '../../src/core/ipc/types';
import * as ipc from '../../src/core/ipc/commands';
import { onUpdateDownloadProgress } from '../../src/core/ipc/events';

vi.mock('../../src/core/ipc/events', () => ({ onUpdateDownloadProgress: vi.fn() }));

vi.mock('../../src/core/ipc/commands', () => ({
  checkForUpdates: vi.fn(),
  prepareUpdate: vi.fn(),
  restartToUpdate: vi.fn(),
}));

const settings = useSettingsStore.getState().settings;
const release: UpdateCheckResult = {
  currentVersion: '1.0.0',
  latestVersion: '1.1.0',
  updateAvailable: true,
  releaseUrl: 'https://github.com/ShallowDream724/NoteBoard/releases',
  installerAssetName: 'NoteBoard.exe',
  installerDownloadUrl: 'https://github.com/ShallowDream724/NoteBoard/releases/download/v1.1.0/NoteBoard.exe',
  installerSize: 1024,
};

describe('useUpdateStore 状态管理与检查逻辑', () => {
  beforeEach(() => {
    vi.resetAllMocks();
    vi.mocked(onUpdateDownloadProgress).mockResolvedValue(() => {});
    vi.mocked(ipc.prepareUpdate).mockResolvedValue();
    useSettingsStore.setState({ initialized: true, settings });
    useUpdateStore.setState({
      checking: false,
      updateResult: null,
      installation: null,
      checkError: null,
      modalOpen: false,
    });
  });

  afterEach(() => {
    vi.useRealTimers();
    vi.restoreAllMocks();
  });

  it('主动检查更新时打开详情并准备新版本', async () => {
    vi.mocked(ipc.checkForUpdates).mockResolvedValueOnce(release);

    const promise = useUpdateStore.getState().checkForUpdates(false);
    expect(useUpdateStore.getState().modalOpen).toBe(true);
    expect(useUpdateStore.getState().checking).toBe(true);

    await promise;

    const state = useUpdateStore.getState();
    expect(state.checking).toBe(false);
    expect(state.updateResult).toEqual(release);
    expect(state.installation?.phase).toBe('ready');
    expect(state.checkError).toBeNull();
  });

  it('静默发现新版本即后台准备，重复轮询不重复下载或重启', async () => {
    vi.mocked(ipc.checkForUpdates).mockResolvedValue(release);
    let complete!: () => void;
    vi.mocked(ipc.prepareUpdate).mockReturnValueOnce(new Promise(resolve => { complete = resolve; }));
    const { checkForUpdates } = useUpdateStore.getState();
    await checkForUpdates(true);
    expect(useUpdateStore.getState()).toMatchObject({ updateResult: release, modalOpen: false, installation: { phase: 'downloading' } });
    await checkForUpdates(true);
    expect(ipc.prepareUpdate).toHaveBeenCalledExactlyOnceWith(release.latestVersion);
    complete();
    await Promise.resolve();
    await checkForUpdates(true);
    expect(useUpdateStore.getState().installation?.phase).toBe('ready');
    expect(ipc.prepareUpdate).toHaveBeenCalledTimes(1);
    expect(ipc.restartToUpdate).not.toHaveBeenCalled();
  });

  it('静默检查未发现新版本时保留检查结果', async () => {
    vi.mocked(ipc.checkForUpdates).mockResolvedValueOnce({
      currentVersion: '0.1.0',
      latestVersion: '0.1.0',
      updateAvailable: false,
      releaseUrl: 'https://github.com/CrazyFigure/NoteBoard/releases',
    });

    await useUpdateStore.getState().checkForUpdates(true);

    const state = useUpdateStore.getState();
    expect(state.modalOpen).toBe(false);
    expect(state.updateResult?.updateAvailable).toBe(false);
    expect(ipc.prepareUpdate).not.toHaveBeenCalled();
  });

  it('缺少经过验证的安装包时保留发布信息和链接', async () => {
    const releaseWithoutAsset = { ...release, installerAssetName: null, installerDownloadUrl: null, installerSize: null };
    vi.mocked(ipc.checkForUpdates).mockResolvedValueOnce(releaseWithoutAsset);
    await useUpdateStore.getState().checkForUpdates(true);
    expect(useUpdateStore.getState()).toMatchObject({ updateResult: releaseWithoutAsset, installation: null });
    expect(ipc.prepareUpdate).not.toHaveBeenCalled();
  });

  it('主动检查失败：应记录错误提示并展示在弹窗中', async () => {
    vi.mocked(ipc.checkForUpdates).mockRejectedValueOnce(
      new Error('update_error:network:Connection timed out')
    );

    await useUpdateStore.getState().checkForUpdates(false);

    const state = useUpdateStore.getState();
    expect(state.modalOpen).toBe(true);
    expect(state.checking).toBe(false);
    expect(state.checkError).toContain('无法连接 GitHub');
  });

  it('openModal 与 closeModal 能正常切换弹窗显示状态', () => {
    const { openModal, closeModal } = useUpdateStore.getState();
    openModal();
    expect(useUpdateStore.getState().modalOpen).toBe(true);
    closeModal();
    expect(useUpdateStore.getState().modalOpen).toBe(false);
  });

  it('主动检查可以加入正在进行的自动检查并显示结果，不重复请求', async () => {
    useSettingsStore.setState({ settings: { ...settings, updates: { ignoredVersion: release.latestVersion } } });
    let complete!: (result: UpdateCheckResult) => void;
    vi.mocked(ipc.checkForUpdates).mockReturnValueOnce(new Promise(resolve => { complete = resolve; }));
    const automatic = useUpdateStore.getState().checkForUpdates(true);
    const manual = useUpdateStore.getState().checkForUpdates(false);
    expect(automatic).toBe(manual);
    expect(useUpdateStore.getState().modalOpen).toBe(true);
    await Promise.resolve();
    expect(ipc.checkForUpdates).toHaveBeenCalledTimes(1);
    complete(release);
    await manual;
    expect(ipc.prepareUpdate).toHaveBeenCalledExactlyOnceWith(release.latestVersion);
  });

  it('静默检查跳过忽略的版本，主动检查仍可准备该版本', async () => {
    useSettingsStore.setState({ settings: { ...settings, updates: { ignoredVersion: release.latestVersion } } });
    vi.mocked(ipc.checkForUpdates).mockResolvedValue(release);
    const { checkForUpdates } = useUpdateStore.getState();
    await checkForUpdates(true);
    expect(ipc.prepareUpdate).not.toHaveBeenCalled();
    await checkForUpdates();
    expect(ipc.prepareUpdate).toHaveBeenCalledExactlyOnceWith(release.latestVersion);
  });

  it('启动检查先于设置完成时，读取忽略版本后才决定是否准备', async () => {
    useSettingsStore.setState({ initialized: false });
    vi.mocked(ipc.checkForUpdates).mockResolvedValue(release);
    const stop = useUpdateStore.getState().initAutoUpdateTimer();
    try {
      await useUpdateStore.getState().checkForUpdates(true);
      expect(ipc.prepareUpdate).not.toHaveBeenCalled();
      useSettingsStore.setState({ initialized: true, settings: { ...settings, updates: { ignoredVersion: release.latestVersion } } });
      expect(ipc.prepareUpdate).not.toHaveBeenCalled();
      useSettingsStore.setState({ settings });
      expect(ipc.prepareUpdate).toHaveBeenCalledExactlyOnceWith(release.latestVersion);
    } finally { stop(); }
  });

  it('静默网络失败不弹窗，也不清除已发现的版本', async () => {
    useUpdateStore.setState({ updateResult: release });
    vi.mocked(ipc.checkForUpdates).mockRejectedValueOnce('update_error:network:timeout');
    await useUpdateStore.getState().checkForUpdates(true);
    expect(useUpdateStore.getState()).toMatchObject({ updateResult: release, modalOpen: false, checking: false });
    expect(useUpdateStore.getState().checkError).toContain('无法连接 GitHub');
  });

  it('网络失败按退避间隔重试，清理后不再安排请求', async () => {
    vi.useFakeTimers();
    vi.mocked(ipc.checkForUpdates).mockRejectedValue('update_error:network:timeout');
    const stop = useUpdateStore.getState().initAutoUpdateTimer();
    try {
      await vi.advanceTimersByTimeAsync(3000);
      expect(ipc.checkForUpdates).toHaveBeenCalledTimes(1);
      await vi.advanceTimersByTimeAsync(30 * 60_000 - 1);
      expect(ipc.checkForUpdates).toHaveBeenCalledTimes(1);
      await vi.advanceTimersByTimeAsync(1);
      expect(ipc.checkForUpdates).toHaveBeenCalledTimes(2);
      await vi.advanceTimersByTimeAsync(60 * 60_000);
      expect(ipc.checkForUpdates).toHaveBeenCalledTimes(3);
    } finally { stop(); }
    await vi.advanceTimersByTimeAsync(24 * 60 * 60_000);
    expect(ipc.checkForUpdates).toHaveBeenCalledTimes(3);
  });

  it('离线时不请求，恢复联网后重试并遵守服务端限流时间', async () => {
    vi.useFakeTimers();
    const online = vi.spyOn(navigator, 'onLine', 'get').mockReturnValue(false);
    const reset = Math.floor(Date.now() / 1000) + 3600;
    vi.mocked(ipc.checkForUpdates).mockRejectedValue(`update_error:rate_limited:${reset}`);
    const stop = useUpdateStore.getState().initAutoUpdateTimer();
    try {
      await vi.advanceTimersByTimeAsync(3000);
      expect(ipc.checkForUpdates).not.toHaveBeenCalled();
      online.mockReturnValue(true); window.dispatchEvent(new Event('online'));
      await vi.advanceTimersByTimeAsync(3000);
      expect(ipc.checkForUpdates).toHaveBeenCalledTimes(1);
      window.dispatchEvent(new Event('online'));
      await vi.advanceTimersByTimeAsync(30 * 60_000);
      expect(ipc.checkForUpdates).toHaveBeenCalledTimes(1);
    } finally { stop(); }
  });

  it('新版本的状态不受旧版本的进度和完成结果影响', async () => {
    const unlisten = vi.fn();
    vi.mocked(onUpdateDownloadProgress).mockResolvedValue(unlisten);
    let completeOld!: () => void;
    let completeNew!: () => void;
    const latest = { ...release, latestVersion: '1.2.0' };
    vi.mocked(ipc.checkForUpdates).mockResolvedValueOnce(release).mockResolvedValueOnce(latest);
    vi.mocked(ipc.prepareUpdate)
      .mockReturnValueOnce(new Promise(resolve => { completeOld = resolve; }))
      .mockReturnValueOnce(new Promise(resolve => { completeNew = resolve; }));
    const stop = useUpdateStore.getState().initAutoUpdateTimer();
    try {
      const { checkForUpdates } = useUpdateStore.getState();
      const receive = vi.mocked(onUpdateDownloadProgress).mock.calls[0][0];
      await checkForUpdates(true);
      await checkForUpdates(true);
      receive({ version: release.latestVersion, downloadedBytes: 1024 });
      completeOld();
      await Promise.resolve();
      expect(useUpdateStore.getState()).toMatchObject({ updateResult: latest, installation: { phase: 'downloading' } });
      expect(useUpdateStore.getState().installation).not.toHaveProperty('progress');
      receive({ version: latest.latestVersion, downloadedBytes: 512 });
      expect(useUpdateStore.getState().installation).toHaveProperty('progress.downloadedBytes', 512);
      completeNew();
      await Promise.resolve();
      expect(useUpdateStore.getState().installation?.phase).toBe('ready');
    } finally { stop(); }
    expect(unlisten).toHaveBeenCalledOnce();
  });

  it('卸载时尚未注册完成的监听也会释放，不继续读取会话', async () => {
    vi.useFakeTimers();
    let registered!: (stop: () => void) => void;
    vi.mocked(onUpdateDownloadProgress).mockReturnValue(new Promise(resolve => { registered = resolve; }));
    const stop = useUpdateStore.getState().initAutoUpdateTimer();
    stop();
    const unlisten = vi.fn(); registered(unlisten);
    await Promise.resolve();
    expect(unlisten).toHaveBeenCalledOnce();
    expect(ipc.checkForUpdates).not.toHaveBeenCalled();
  });

  it('普通轮询保留下载失败，用户可以重试', async () => {
    vi.mocked(ipc.checkForUpdates).mockResolvedValue(release);
    vi.mocked(ipc.prepareUpdate).mockRejectedValueOnce('网络连接已断开');
    const { checkForUpdates, retryDownload } = useUpdateStore.getState();
    await checkForUpdates(true);
    await checkForUpdates(true);
    expect(useUpdateStore.getState().installation).toEqual({ phase: 'download-failed', error: '网络连接已断开' });
    expect(ipc.prepareUpdate).toHaveBeenCalledTimes(1);
    await retryDownload(release.latestVersion);
    expect(useUpdateStore.getState().installation?.phase).toBe('ready');
  });

  it('安装重验失败允许重新下载', async () => {
    vi.mocked(ipc.checkForUpdates).mockResolvedValue(release);
    vi.mocked(ipc.restartToUpdate).mockRejectedValueOnce('update_error:installer_invalid:包已损坏');
    const { checkForUpdates, retryDownload, restartToUpdate } = useUpdateStore.getState();
    await checkForUpdates(true);
    await restartToUpdate(release.latestVersion);
    expect(useUpdateStore.getState().installation?.phase).toBe('download-failed');
    await retryDownload(release.latestVersion);
    expect(ipc.prepareUpdate).toHaveBeenCalledTimes(2);
    expect(useUpdateStore.getState().installation?.phase).toBe('ready');
  });
});
