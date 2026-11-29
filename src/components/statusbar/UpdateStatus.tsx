import { AlertCircle, ArrowUpCircle, Download, RotateCw } from 'lucide-react';
import { Tooltip } from '../Tooltip';
import { useSettingsStore } from '../../stores/settingsStore';
import { useUpdateStore } from '../../stores/updateStore';

const statusByPhase = {
  downloading: { label: '正在下载更新', icon: Download },
  ready: { label: '重启更新', icon: RotateCw },
  restarting: { label: '正在重启更新', icon: RotateCw },
  'download-failed': { label: '更新准备失败', icon: AlertCircle },
  'restart-failed': { label: '重启更新失败', icon: AlertCircle },
};

export function UpdateStatus() {
  const version = useUpdateStore(({ updateResult }) => updateResult?.updateAvailable ? updateResult.latestVersion : '');
  const phase = useUpdateStore(state => state.installation?.phase);
  const initialized = useSettingsStore(state => state.initialized);
  const ignored = useSettingsStore(state => state.settings.updates?.ignoredVersion);
  if (!initialized || !version || version === ignored) return null;

  const { label, icon: Icon } = phase ? statusByPhase[phase] : { label: '有可用更新', icon: ArrowUpCircle };
  return <Tooltip content={`${label} · v${version}`} side="top">
    <button type="button" className="nb-status-mode nb-status-field nb-status-update"
      data-ready={phase === 'ready' || undefined} aria-label={label} disabled={phase === 'restarting'}
      onClick={() => {
        const state = useUpdateStore.getState();
        if (phase === 'ready') void state.restartToUpdate(version);
        else state.openModal();
      }}>
      <Icon size={13} aria-hidden="true" /><span>{label}</span>
    </button>
  </Tooltip>;
}
