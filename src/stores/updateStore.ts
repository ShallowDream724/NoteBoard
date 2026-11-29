import { create } from 'zustand';
import type { UpdateCheckResult, UpdateDownloadProgress } from '../core/ipc/types';
import * as ipc from '../core/ipc/commands';
import { canPrepareUpdate, translateUpdateCheckError } from '../core/updates';
import { onUpdateDownloadProgress } from '../core/ipc/events';
import { useSettingsStore } from './settingsStore';

type UpdateInstallation =
  | { phase: 'downloading'; progress?: UpdateDownloadProgress }
  | { phase: 'ready' | 'restarting' }
  | { phase: 'download-failed' | 'restart-failed'; error: string };

interface UpdateStore {
  checking: boolean;
  updateResult: UpdateCheckResult | null;
  installation: UpdateInstallation | null;
  checkError: string | null;
  modalOpen: boolean;
  checkForUpdates: (silent?: boolean) => Promise<void>;
  retryDownload: (version: string) => Promise<void>;
  restartToUpdate: (version: string) => Promise<void>;
  openModal: () => void;
  closeModal: () => void;
  initAutoUpdateTimer: () => () => void;
}

const MINUTE = 60_000;
const REGULAR_INTERVAL = 30 * MINUTE;
const MAX_RETRY_INTERVAL = 6 * 60 * MINUTE;

function errorMessage(error: unknown): string {
  return error instanceof Error ? error.message : String(error);
}

function operationErrorMessage(reason: string): string {
  if (reason === 'update_error:installer_unavailable') return '安装包暂不可用，请重新检查更新。';
  return reason.replace(/^update_error:(installer_invalid|prepare):/, '');
}

export const useUpdateStore = create<UpdateStore>((set, get) => {
  let inFlight: Promise<void> | null = null;
  let manualCheck = false;
  let retryNotBefore = 0;
  let activeOperation: symbol | undefined;

  const prepare = async (manual = false) => {
    const { updateResult, installation } = get();
    const { initialized, settings } = useSettingsStore.getState();
    if (!updateResult || !canPrepareUpdate(updateResult)) return;
    if (!manual && (!initialized || settings.updates?.ignoredVersion === updateResult.latestVersion)) return;
    if (installation && !(manual && installation.phase === 'download-failed')) return;

    const operation = activeOperation = Symbol();
    set({ installation: { phase: 'downloading' } });
    try {
      await ipc.prepareUpdate(updateResult.latestVersion);
      if (activeOperation === operation) set({ installation: { phase: 'ready' } });
    } catch (error) {
      if (activeOperation === operation) set({ installation: { phase: 'download-failed', error: operationErrorMessage(errorMessage(error)) } });
    }
  };

  return {
    checking: false, updateResult: null, installation: null, checkError: null, modalOpen: false,
    checkForUpdates: (silent = false) => {
      // A user may join an automatic request; their click must still open its status.
      if (!silent) {
        manualCheck = true;
        set({ modalOpen: true });
      }
      if (inFlight) return inFlight;
      if (silent && get().modalOpen) return Promise.resolve();
      inFlight = (async () => {
        // Start after publishing the shared promise, including synchronous IPC failures.
        await Promise.resolve();
        try {
          const result = await ipc.checkForUpdates();
          retryNotBefore = 0;
          const previous = get().updateResult;
          if (!canPrepareUpdate(result) || result.latestVersion !== previous?.latestVersion ||
              result.installerAssetName !== previous.installerAssetName ||
              result.installerDownloadUrl !== previous.installerDownloadUrl ||
              result.installerSize !== previous.installerSize) {
            activeOperation = undefined;
            set({ updateResult: result, installation: null });
          } else {
            set({ updateResult: result });
          }
          void prepare(manualCheck);
        } catch (error) {
          const reason = errorMessage(error);
          const reset = /^update_error:rate_limited:(\d+)$/.exec(reason);
          retryNotBefore = reset ? Math.min(Date.now() + 24 * 60 * MINUTE, Number(reset[1]) * 1000) : 0;
          // Keep the last successful result, but never present a failed request as "up to date".
          set({ checkError: translateUpdateCheckError(reason) });
        } finally {
          manualCheck = false;
          inFlight = null;
          set({ checking: false });
        }
      })();
      set({ checking: true, checkError: null });
      return inFlight;
    },
    retryDownload: async version => {
      if (get().updateResult?.latestVersion === version) await prepare(true);
    },
    restartToUpdate: async version => {
      const { updateResult, installation } = get();
      if (updateResult?.latestVersion !== version || (installation?.phase !== 'ready' && installation?.phase !== 'restart-failed')) return;

      const operation = activeOperation = Symbol();
      set({ installation: { phase: 'restarting' } });
      try {
        await ipc.restartToUpdate(version);
        if (activeOperation === operation) set({ installation: { phase: 'ready' } });
      } catch (error) {
        if (activeOperation !== operation) return;
        const reason = errorMessage(error);
        const packageUnavailable = reason === 'update_error:installer_unavailable' || reason.startsWith('update_error:installer_invalid:');
        const phase = packageUnavailable ? 'download-failed' : 'restart-failed';
        set({ installation: { phase, error: operationErrorMessage(reason) } });
      }
    },
    openModal: () => set({ modalOpen: true }),
    closeModal: () => set({ modalOpen: false }),
    initAutoUpdateTimer: () => {
      let stopped = false, failures = 0;
      let unlisten: (() => void) | undefined;
      void onUpdateDownloadProgress(progress => {
        const { updateResult, installation } = get();
        if (!stopped && updateResult?.latestVersion === progress.version && installation?.phase === 'downloading') {
          set({ installation: { phase: 'downloading', progress } });
        }
      }).then(stop => {
        if (stopped) stop(); else unlisten = stop;
      }).catch(error => console.error('Update download progress:', error));
      const unsubscribeSettings = useSettingsStore.subscribe((state, previous) => {
        if (state.initialized !== previous.initialized || state.settings.updates?.ignoredVersion !== previous.settings.updates?.ignoredVersion) {
          void prepare();
        }
      });
      let timer: ReturnType<typeof setTimeout>;
      const schedule = (delay: number) => { clearTimeout(timer); timer = setTimeout(run, delay); };
      const run = async () => {
        if (stopped) return;
        if (navigator.onLine === false) { schedule(MAX_RETRY_INTERVAL); return; }
        await get().checkForUpdates(true);
        if (stopped) return;
        const failed = Boolean(get().checkError);
        failures = failed ? Math.min(failures + 1, 5) : 0;
        const delay = failed ? Math.min(MAX_RETRY_INTERVAL, REGULAR_INTERVAL * 2 ** (failures - 1)) : REGULAR_INTERVAL;
        schedule(Math.max(delay, retryNotBefore - Date.now()));
      };
      const online = () => {
        if (stopped || inFlight) return;
        if (!get().updateResult || get().checkError) schedule(Math.max(3000, retryNotBefore - Date.now()));
      };
      schedule(3000);
      window.addEventListener('online', online);
      return () => {
        stopped = true;
        clearTimeout(timer);
        unlisten?.();
        unsubscribeSettings();
        window.removeEventListener('online', online);
      };
    },
  };
});
