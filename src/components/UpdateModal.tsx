import { useState, useEffect, useMemo, type MouseEvent } from 'react';
import * as Dialog from '@radix-ui/react-dialog';
import { Download, ExternalLink, X, RefreshCw, CheckCircle2, AlertCircle, ArrowUpCircle } from 'lucide-react';
import { Tooltip } from './Tooltip';
import { renderUpdateReleaseNotes } from './updateReleaseNotes';
import { canPrepareUpdate, downloadProgressPercent } from '../core/updates';
import * as ipc from '../core/ipc/commands';
import { useUpdateStore } from '../stores/updateStore';
import './updateModal.css';

function formatBytes(bytes?: number | null): string {
  if (!bytes || !Number.isFinite(bytes) || bytes <= 0) return '未知大小';
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
  return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
}

function formatReleaseDate(value?: string | null): string | null {
  if (!value) return null;
  const date = new Date(value);
  return Number.isNaN(date.getTime()) ? null : date.toLocaleDateString('zh-CN', { year: 'numeric', month: 'long', day: 'numeric' });
}

export function UpdateModal() {
  const { modalOpen, closeModal, updateResult: result, checkError, checking, installation,
    checkForUpdates, retryDownload, restartToUpdate } = useUpdateStore();
  const [linkError, setLinkError] = useState<string | null>(null);
  const releaseHtml = useMemo(() => renderUpdateReleaseNotes(result?.releaseBody?.trim() ?? ''), [result?.releaseBody]);
  useEffect(() => { if (!modalOpen) setLinkError(null); }, [modalOpen]);

  const handleOpenUrl = (url: string) => {
    setLinkError(null);
    void ipc.openExternalUrl(url).catch(() => setLinkError('无法打开链接，请稍后重试。'));
  };
  const handleReleaseLink = (event: MouseEvent<HTMLDivElement>) => {
    const anchor = (event.target as HTMLElement).closest('a');
    if (!anchor) return;
    event.preventDefault();
    const href = anchor.getAttribute('href');
    if (href && /^https?:\/\//i.test(href)) handleOpenUrl(href);
  };

  if (!modalOpen) return null;
  const showDetail = Boolean(result?.updateAvailable && !checking);
  const publishedDate = formatReleaseDate(result?.publishedAt);
  const canInstall = Boolean(result && canPrepareUpdate(result));
  const phase = installation?.phase;
  const downloadProgress = phase === 'downloading' ? installation?.progress : undefined;
  const progressPercent = downloadProgressPercent(downloadProgress);

  return <Dialog.Root open onOpenChange={open => { if (!open) closeModal(); }}>
    <Dialog.Portal>
      <Dialog.Overlay className="update-modal-overlay">
        <Dialog.Content className="update-modal" data-shortcuts-suspended aria-describedby={undefined}>
          <header className="update-modal-header">
            <Dialog.Title className="update-modal-title">{showDetail ? '更新内容' : '软件更新'}</Dialog.Title>
            <Tooltip content="关闭" shortcut="Esc" side="bottom" sideOffset={4}>
              <button type="button" className="update-modal-close" onClick={closeModal} aria-label="关闭更新弹窗"><X size={16} /></button>
            </Tooltip>
          </header>
          <div className="update-modal-body">
            {checking && <div className="update-modal-state" role="status">
              <RefreshCw size={25} className="update-modal-spinner" aria-hidden="true" />
              <h3>正在检查更新</h3><p>正在连接 GitHub 获取最新版本…</p>
            </div>}
            {!checking && checkError && !showDetail && <div className="update-modal-state update-modal-state-error" role="alert">
              <AlertCircle size={25} aria-hidden="true" /><h3>暂时无法检查更新</h3><p>{checkError}</p>
            </div>}
            {!checking && !checkError && result && !result.updateAvailable && <div className="update-modal-state" role="status">
              <CheckCircle2 size={28} aria-hidden="true" />
              <h3>{result.latestVersion ? '已是最新版本' : '尚未发布正式版本'}</h3>
              <p>{result.latestVersion ? `当前版本 v${result.currentVersion}` : `继续使用当前版本 v${result.currentVersion}`}</p>
            </div>}
            {showDetail && result && <>
              <div className="update-modal-release">
                <div className="update-modal-version"><ArrowUpCircle size={21} aria-hidden="true" /><h2>NoteBoard v{result.latestVersion}</h2></div>
                <div className="update-modal-metadata"><span>当前 v{result.currentVersion}</span>{publishedDate && <span>{publishedDate}</span>}{result.installerSize ? <span>{formatBytes(result.installerSize)}</span> : null}</div>
              </div>
              {releaseHtml ? <div className="update-release-notes" onClick={handleReleaseLink} onAuxClick={handleReleaseLink} dangerouslySetInnerHTML={{ __html: releaseHtml }} />
                : <p className="update-modal-empty">本次更新暂无详细说明。</p>}
            </>}
          </div>
          <footer className="update-modal-footer">
            {showDetail && checkError && <p role="status" className="update-modal-empty">{checkError}</p>}
            {linkError && <p role="alert" className="update-modal-error"><AlertCircle size={15} aria-hidden="true" /><span>{linkError}</span></p>}
            {showDetail && installation && 'error' in installation && <p role="alert" className="update-modal-error">
              <AlertCircle size={15} aria-hidden="true" /><span>{phase === 'download-failed' ? '更新准备失败' : '未能重启更新'}：{installation.error}</span>
            </p>}
            {showDetail && phase === 'downloading' && <div className="update-modal-progress">
              <div className="update-modal-progress-label"><span>正在后台准备更新</span>{progressPercent !== undefined && <span>{progressPercent}%</span>}</div>
              <div className="update-modal-progress-track" role="progressbar" aria-label="安装包下载进度" aria-valuenow={progressPercent}>
                {progressPercent !== undefined && <div style={{ width: `${progressPercent}%` }} />}
              </div>
            </div>}
            {showDetail && phase === 'ready' && <p role="status" className="update-modal-empty">更新已准备好</p>}
            {showDetail && phase === 'restarting' && <p role="status" className="update-modal-empty">正在重启更新…</p>}
            {showDetail && !canInstall && <p className="update-modal-empty">此版本暂无可用安装包，可前往发布页查看。</p>}
            <div className="update-modal-actions">
              {result?.releaseUrl && <button type="button" className="update-modal-link" onClick={() => handleOpenUrl(result.releaseUrl)}><ExternalLink size={14} aria-hidden="true" />发布页</button>}
              <div className="update-modal-actions-main">
                <button type="button" className="update-modal-button" onClick={closeModal}>{showDetail ? '稍后' : '关闭'}</button>
                {!checking && checkError && <button type="button" className="update-modal-button" onClick={() => void checkForUpdates()}><RefreshCw size={14} aria-hidden="true" />重新检查</button>}
                {showDetail && result && canInstall && (!phase || phase === 'download-failed') && <button type="button" className="update-modal-button update-modal-primary" onClick={() => void retryDownload(result.latestVersion)}><Download size={14} aria-hidden="true" />{phase ? '重新下载' : '下载更新'}</button>}
                {showDetail && result && (phase === 'ready' || phase === 'restart-failed') && <button type="button" className="update-modal-button update-modal-primary" onClick={() => void restartToUpdate(result.latestVersion)}><RefreshCw size={14} aria-hidden="true" />重启更新</button>}
              </div>
            </div>
          </footer>
        </Dialog.Content>
      </Dialog.Overlay>
    </Dialog.Portal>
  </Dialog.Root>;
}
