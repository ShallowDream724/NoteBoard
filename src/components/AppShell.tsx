// NoteBoard AppShell
// 资源管理器 + 全宽编辑区；大纲是正文右侧留白中的导航层。
// 详见 docs/07-UI布局与交互规范.md §1

import { lazy, Suspense, useCallback, useEffect, useRef, useState, useMemo } from 'react';
import { Group, Panel } from 'react-resizable-panels';
import { useRememberedPanelSize } from './useRememberedPanelSize';
import type { Editor } from '@tiptap/core';
import { TitleBar } from './titlebar/TitleBar';
import { PanelResizeHandle } from './PanelResizeHandle';
import './appShell.css';
import { List } from 'lucide-react';
import { Tooltip } from './Tooltip';
import { StatusBar } from './statusbar/StatusBar';
import { bindWorkspaceHistoryShortcuts } from '../features/history/workspaceHistoryShortcuts';
import { ToastContainer } from './Toast';
import { FileDropOverlay } from './FileDropOverlay';
import { useWindowStore, type Tab } from '../stores/windowStore';
import { useSettingsStore } from '../stores/settingsStore';
import {
  useLayoutStore,
  EXPLORER_MIN,
  EXPLORER_MAX,
} from '../stores/layoutStore';
// 🔴 S05：全部编辑器按类型懒加载（EditorHost + editorLoaders），壳不再静态导入任何编辑器
import { EditorHost } from '../features/editor-host/EditorHost';
// 🔴 S10：会话恢复的轻量标签按需加载（激活时才读盘）
import { loadRestoredTab } from '../features/session/closedWindowSession';
// 用户已确认：已打开内核保留至关闭，切换不进入回收调度。
import { EditorActivityContext } from '../core/editor/EditorActivityContext';
import '../features/outline/outlineToggle.css';
import { UnsavedGuardDialog } from '../features/editor-code/UnsavedGuardDialog';
import { Explorer } from '../features/explorer/Explorer';
import { SearchReplaceBar } from '../features/search/SearchReplaceBar';
import { EditorToolbar } from '../features/toolbar/EditorToolbar';
import { captureDocumentSearchSelection, openDocumentSearch } from '../features/search/openDocumentSearch';
import { QUICK_ACCESS_COMMANDS, type QuickAccessMode, type QuickAccessRequest } from '../features/quick-access/quickAccessItems';
import { emit } from '../core/emitter';
// 🔴 S03：快捷键与工具栏统一走 core 能力注册表，不再从编辑器组件导入实例 getter
import { getEditorCapabilities } from '../core/editor/editorRegistry';
import { registerShortcut } from '../core/shortcuts';
import { saveDocument, saveDocumentForClose, takeLastSaveIdentityMove } from '../features/editor-code/orchestration/saveDocument';
import { cancelUpdateClose, currentUpdateCloseAttempt, performWindowClose } from '../features/window/windowManager';
import {
  openFileDialog,
  openFolderDialog,
  openStagingArea,
  newMarkdown,
  newNativeDocument,
  newMindmap,
  newTextDiff,
  newDrawio,
  newBitable,
  newBoard,
  newMermaid,
  newPlantUml,
  newInfographic,
  newJson,
  newYaml,
  newSql,
  newXml,
  newText,
} from '../features/welcome/welcomeActions';
import { useFavoritesStore } from '../features/favorites/favoritesStore';
import { getCurrentWindow } from '@tauri-apps/api/window';
import { discardStagedDocuments, stashPendingDocuments, assertStagedDocumentsCurrent } from '../features/staging/stagingManager';
import { showToast } from '../stores/toastStore';
import { hasUnsavedWork } from '../features/staging/stagingPolicy';
import {
  saveCurrentWindowSnapshot,
} from '../features/session/closedWindowSession';
import { MissingFileDialog } from '../features/external/MissingFileDialog';
import { checkActiveDocumentStillExists } from '../features/external/missingFileGuard';
import { usePracticeStore } from '../features/learning/practiceStore';
import { trackPracticeTab } from '../features/learning/practiceLifecycle';
import { relinquishDocumentBookmarks } from '../features/bookmarks/storage';
import { ReferencePane } from '../features/reference-pane/ReferencePane';
import { supportsReference } from '../features/reference-pane/referenceDocument';

// ── AppShell ──
const WelcomeScreen = lazy(() => import('./WelcomeScreen').then(module => ({ default: module.WelcomeScreen })));
const UnsupportedView = lazy(() => import('./UnsupportedView').then(module => ({ default: module.UnsupportedView })));
const LinkedMarkdownBanner = lazy(() => import('../features/document-format/LinkedMarkdownBanner').then(module => ({ default: module.LinkedMarkdownBanner })));
const InteractivePracticePanel = lazy(() => import('../features/learning/InteractivePracticePanel'));
const QuickAccessDialog = lazy(() => import('../features/quick-access/QuickAccessDialog'));
const OutlinePanel = lazy(() => import('../features/outline/OutlinePanel').then(module => ({ default: module.OutlinePanel })));

function DocumentWorkspace({ children, referenceTab, onCloseReference }: {
  children: React.ReactNode;
  referenceTab?: Tab;
  onCloseReference: () => void;
}) {
  return (
    <Panel id="nb-editor" minSize="30%">
      <Group id="nb-document-layout" orientation="horizontal" style={{ width: '100%', height: '100%' }}>
        <Panel id="nb-primary-document" minSize="35%">{children}</Panel>
        {referenceTab && (
          <>
            <PanelResizeHandle label="调整右侧预览宽度" />
            <Panel id="nb-reference-document" defaultSize="45%" minSize="24%">
              <ReferencePane tab={referenceTab} onClose={onCloseReference} />
            </Panel>
          </>
        )}
      </Group>
    </Panel>
  );
}

export function AppShell(_props: { children?: React.ReactNode }) {
  useEffect(bindWorkspaceHistoryShortcuts, []);
  useEffect(() => {
    let disposed = false;
    let stop: (() => void) | undefined;
    void import('../features/document-format/nativeDocumentLifecycle').then(module => {
      if (!disposed) stop = module.startNativeDocumentLifecycle();
    });
    return () => { disposed = true; stop?.(); };
  }, []);
  const tabs = useWindowStore((s) => s.tabs);
  const activeKey = useWindowStore((s) => s.activeKey);
  const [quickAccess, setQuickAccess] = useState<QuickAccessRequest | null>(null);
  const launchQuickAccess = useCallback((mode: QuickAccessMode) => {
    const previousFocus = document.activeElement instanceof HTMLElement ? document.activeElement : null;
    if (previousFocus?.closest('[role="dialog"]')) return;
    emit('close-titlebar-menus', undefined);
    setQuickAccess({ mode, previousFocus, searchSelection: captureDocumentSearchSelection() });
  }, []);

  useEffect(() => {
    const unregisterFiles = registerShortcut({ id: QUICK_ACCESS_COMMANDS.files, key: 'Ctrl+Alt+P',
      action: () => launchQuickAccess('files'), scope: 'global', stopPropagation: true, description: '快速打开文件' });
    const unregisterCommands = registerShortcut({ id: QUICK_ACCESS_COMMANDS.commands, key: 'Ctrl+Shift+P',
      action: () => launchQuickAccess('commands'), scope: 'global', stopPropagation: true, description: '打开命令面板' });
    return () => { unregisterFiles(); unregisterCommands(); };
  }, [launchQuickAccess]);
  const [referenceKey, setReferenceKey] = useState<string | null>(null);
  const referenceTab = tabs.find(tab => tab.key === referenceKey && supportsReference(tab));
  const openReference = useCallback((key: string) => {
    const store = useWindowStore.getState();
    const tab = store.getTab(key);
    if (!tab || !supportsReference(tab)) return;
    if (tab.isPreview) store.setTabPreview(key, false);
    setReferenceKey(key);
  }, []);
  const closeReference = () => {
    if (referenceTab) document.querySelector<HTMLElement>(`[data-tab-key="${CSS.escape(referenceTab.key)}"]`)?.focus();
    setReferenceKey(null);
  };
  useEffect(() => {
    if (referenceKey && !referenceTab) setReferenceKey(null);
  }, [referenceKey, referenceTab]);
  const practiceSessionKey = usePracticeStore((s) => s.sessionKey);
  const navigationPanelMode = useSettingsStore(s => s.settings.editor.navigationPanelMode ?? 'floating');
  // Session ownership survives hidden panels, including board presentation mode.
  useEffect(() => practiceSessionKey ? trackPracticeTab() : undefined, [practiceSessionKey]);
  // 🔴 迁移保护中的文档：阻断编辑输入（pointerEvents），避免迁移期间新修改无法同步到目标
  const transferringKeys = useWindowStore((s) => s.transferringKeys);
  const {
    explorerVisible,
    explorerWidth,
    outlineVisible,
    statusBarVisible,
    boardPresentationMode,
  } = useLayoutStore();

  const [activeEditor, setActiveEditor] = useState<Editor | null>(null);
  // 所有保活 Markdown 内核使用稳定回调登记实例。切换标签时直接按 activeKey 取实例，
  // 避免旧标签 effect 的迟到 null 覆盖新标签 editor，导致大纲绑定错误或反复重挂监听。
  const markdownEditorsRef = useRef(new Map<string, Editor>());
  const markdownEditorReadyHandlersRef = useRef(new Map<string, (editor: Editor | null) => void>());

  /** 为每个 Markdown 标签返回身份稳定的内核就绪回调，并维护活动大纲的唯一 editor。 */
  const getMarkdownEditorReadyHandler = useCallback((docKey: string) => {
    const existing = markdownEditorReadyHandlersRef.current.get(docKey);
    if (existing) return existing;

    const handler = (editor: Editor | null) => {
      if (editor) {
        markdownEditorsRef.current.set(docKey, editor);
      } else {
        markdownEditorsRef.current.delete(docKey);
      }
      if (useWindowStore.getState().activeKey === docKey) {
        setActiveEditor((current) => current === editor ? current : editor);
      }
    };
    markdownEditorReadyHandlersRef.current.set(docKey, handler);
    return handler;
  }, []);

  const layoutElementRef = useRef<HTMLDivElement>(null);

  // 标签激活变化只切换大纲的数据源，不修改或重建任何 Markdown 编辑器内核。
  useEffect(() => {
    const nextEditor = activeKey ? markdownEditorsRef.current.get(activeKey) ?? null : null;
    setActiveEditor((current) => current === nextEditor ? current : nextEditor);
  }, [activeKey]);

  // 标签真正关闭后释放回调与实例引用，保活期间则维持身份稳定。
  useEffect(() => {
    const openKeys = new Set(tabs.map((tab) => tab.key));
    for (const key of markdownEditorReadyHandlersRef.current.keys()) {
      if (!openKeys.has(key)) {
        markdownEditorReadyHandlersRef.current.delete(key);
        markdownEditorsRef.current.delete(key);
      }
    }
  }, [tabs]);

  // 统一关闭拦截状态与操作
  const pendingCloseKeys = useWindowStore((s) => s.pendingCloseKeys);
  const confirmCloseBatch = useWindowStore((s) => s.confirmCloseBatch);
  const clearPendingClose = useWindowStore((s) => s.clearPendingClose);

  // 待关闭列表中处于脏态的标签页列表
  const dirtyPendingTabs = useMemo(() => {
    if (pendingCloseKeys.length === 0) return [];
    return tabs.filter((tab) => pendingCloseKeys.includes(tab.key) && hasUnsavedWork(tab.key));
  }, [pendingCloseKeys, tabs]);

  const resumeExplicitDraft = (keys: string[]): boolean => {
    const key = keys.find(key => getEditorCapabilities(key)?.hasExplicitDraft?.());
    if (!key) return false;
    cancelUpdateClose(currentUpdateCloseAttempt());
    clearPendingClose();
    useWindowStore.getState().activateTab(key);
    showToast('请先保存或取消说明草稿，再关闭文档', 'warning');
    return true;
  };

  // 保存并关闭
  const handleSaveAndClose = async (keys: string[]) => {
    const updateAttempt = currentUpdateCloseAttempt();
    if (resumeExplicitDraft(keys)) return;
    // 🔴 N03：另存为会迁移文档身份——逐个保存后用实际新 key 检查脏态与关闭，
    //    不能继续按原 key 断言（原 key 的标签/文档已随迁移移除）
    const closeKeys: string[] = [];
    for (const key of keys) {
      const ok = await saveDocumentForClose(key);
      if (!ok) {
        // 用户在另存为对话框中取消了保存，中断关闭流程
        cancelUpdateClose(updateAttempt);
        return;
      }
      const move = takeLastSaveIdentityMove();
      const effectiveKey = move?.from === key ? move.to : key;
      // 🔴 R12：保存期间又产生新编辑（flush-and-compare 后仍脏）→ 不静默关闭
      if (hasUnsavedWork(effectiveKey)) {
        cancelUpdateClose(updateAttempt);
        showToast('保存期间有新的修改，请再次保存后关闭', 'warning');
        return;
      }
      closeKeys.push(effectiveKey);
    }
    const pending = useWindowStore.getState().pendingCloseKeys;
    const targetKeys = pending.length ? [...pending] : closeKeys;
    if (targetKeys.some(key => hasUnsavedWork(key))) {
      cancelUpdateClose(updateAttempt);
      showToast('保存期间有新的修改，请再次保存后关闭', 'warning');
      return;
    }
    const willCloseWindow = useWindowStore.getState().isWindowClosing;
    if (updateAttempt && currentUpdateCloseAttempt() !== updateAttempt) return;
    if (willCloseWindow) {
      // 窗口级关闭必须在技术性移除标签前记录，否则会把仍打开的标签误判成已独立关闭。
      try {
        await saveCurrentWindowSnapshot();
      } catch (error) {
        console.error('保存最近文件快照失败:', error);
        showToast('最近文件记录失败，但文件已经保存', 'warning');
        if (updateAttempt) {
          cancelUpdateClose(updateAttempt);
          return;
        }
      }
      if (targetKeys.some(key => hasUnsavedWork(key))) {
        cancelUpdateClose(updateAttempt);
        showToast('保存期间有新的修改，请再次保存后关闭', 'warning');
        return;
      }
      await performWindowClose(getCurrentWindow().label, true, updateAttempt);
    } else {
      confirmCloseBatch(targetKeys);
    }
  };

  // 丢弃修改并关闭
  const handleDiscardAndClose = async (keys: string[]) => {
    const updateAttempt = currentUpdateCloseAttempt();
    const targetKeys = [...useWindowStore.getState().pendingCloseKeys];
    const willCloseWindow = useWindowStore.getState().isWindowClosing;
    // “不保存”保持彻底丢弃语义，清理由自动关闭保护产生的副本。
    const discard = async () => {
      await discardStagedDocuments(keys);
      const { discardDocumentBookmarks } = await import('../features/bookmarks/sourcePersistence');
      for (const key of keys) {
        if (!await discardDocumentBookmarks(key)) showToast('书签位置未能恢复到已保存内容；已有书签副本已保留', 'warning');
        if (!updateAttempt) relinquishDocumentBookmarks(key);
      }
    };
    if (!updateAttempt) {
      try { await discard(); }
      catch (error) {
        showToast(`未能清理暂存副本，窗口尚未关闭：${error instanceof Error ? error.message : String(error)}`, 'error', 5000);
        return;
      }
    }
    if (willCloseWindow) {
      try {
        // 明确丢弃的标签不进入最近文件，其余仍打开标签继续记录。
        await saveCurrentWindowSnapshot(keys);
      } catch (error) {
        console.error('保存最近文件快照失败:', error);
        if (updateAttempt) {
          cancelUpdateClose(updateAttempt);
          showToast('最近文件记录失败，已取消更新', 'error');
          return;
        }
        showToast('最近文件记录失败，但仍会按“不保存”关闭', 'warning');
      }
      await performWindowClose(getCurrentWindow().label, true, updateAttempt, { acceptedDirtyKeys: keys, commit: discard });
    } else {
      confirmCloseBatch(targetKeys);
    }
  };

  // 暂存：确认所有目标文档已写入用户设置的位置后才真正移除标签/关闭窗口。
  const handleStashAndClose = async (keys: string[]) => {
    const updateAttempt = currentUpdateCloseAttempt();
    if (resumeExplicitDraft(keys)) return;
    try {
      await stashPendingDocuments({ keys, retain: true });
      if (updateAttempt && currentUpdateCloseAttempt() !== updateAttempt) return;
      const targetKeys = [...useWindowStore.getState().pendingCloseKeys];
      const willCloseWindow = useWindowStore.getState().isWindowClosing;
      if (willCloseWindow) {
        try {
          await saveCurrentWindowSnapshot();
        } catch (error) {
          console.error('保存最近文件快照失败:', error);
          showToast('最近文件记录失败，但暂存文件已经保留', 'warning');
          if (updateAttempt) {
            cancelUpdateClose(updateAttempt);
            return;
          }
        }
        assertStagedDocumentsCurrent(targetKeys);
        await performWindowClose(getCurrentWindow().label, true, updateAttempt, {
          acceptedDirtyKeys: targetKeys,
          validate: () => assertStagedDocumentsCurrent(targetKeys),
        });
      } else {
        assertStagedDocumentsCurrent(targetKeys);
        confirmCloseBatch(targetKeys);
      }
    } catch (error) {
      cancelUpdateClose(updateAttempt);
      showToast(`暂存失败，窗口尚未关闭：${error instanceof Error ? error.message : String(error)}`, 'error', 5000);
    }
  };

  // 取消关闭
  const handleCancelClose = () => {
    cancelUpdateClose(currentUpdateCloseAttempt());
    clearPendingClose();
  };

  // 文档导航仅富文本文档显示。
  const activeTab = tabs.find((t) => t.key === activeKey);
  const showOutline = isRichDocument(activeTab?.kind) && activeTab?.viewMode !== 'source';
  // 仅活动画板可以接管应用外壳；切到其他格式时立即恢复常规布局
  const isBoardPresentationMode = boardPresentationMode && activeTab?.kind === 'board';

  // 🔴 S05：已移除 AppShell 的全局 Drawio 空闲预热（E 节 8：取消无意图的全编辑器空闲
  //    预热；.drawio 首次打开时由编辑器自身按需加载，远程资源耗时单独统计）

  // 已加载正文的标签直接保持挂载；恢复描述符仍在首次激活后才加载正文与内核。
  // 🔴 S10：激活会话恢复的轻量标签时按需加载正文（读盘/注册/编辑器加载）
  useEffect(() => {
    if (!activeKey) return;
    const tab = useWindowStore.getState().getTab(activeKey);
    if (tab?.lazySource) {
      void loadRestoredTab(activeKey).catch((e) => {
        console.error('恢复标签加载失败:', e);
      });
    }
  }, [activeKey]);

  // Ctrl+S 快捷键注册
  useEffect(() => {
    const unregCtrlS = registerShortcut({
      key: 'Ctrl+S',
      action: () => {
        const cur = useWindowStore.getState().activeKey;
        if (cur) {
          saveDocument(cur);
        }
      },
      scope: 'global',
      description: '保存当前文档',
    });

    const unregExplorer = registerShortcut({
      key: 'Ctrl+Shift+B',
      action: () => useLayoutStore.getState().toggleExplorer(),
      scope: 'global',
      description: '展开/收起左侧栏',
      stopPropagation: true,
    });
    const unregOutline = registerShortcut({
      key: 'Ctrl+Alt+B',
      action: () => {
        if (isRichDocument(useWindowStore.getState().activeTab()?.kind)) {
          useLayoutStore.getState().toggleOutline();
        }
      },
      scope: 'global',
      description: '展开/收起大纲',
      stopPropagation: true,
    });

    // Ctrl+F 查找
    const unregCtrlF = registerShortcut({
      key: 'Ctrl+F',
      action: () => openDocumentSearch('search'),
      scope: 'global',
      description: '查找文本',
    });

    // Ctrl+H 替换
    const unregCtrlH = registerShortcut({
      key: 'Ctrl+H',
      action: () => openDocumentSearch('replace'),
      scope: 'global',
      description: '替换文本',
    });

    // Ctrl+W 关闭当前标签页
    const unregCtrlW = registerShortcut({
      key: 'Ctrl+W',
      action: () => {
        const curKey = useWindowStore.getState().activeKey;
        if (curKey) {
          useWindowStore.getState().requestCloseTab(curKey);
        }
      },
      scope: 'global',
      description: '关闭当前标签页',
    });

    // ── JSON 快捷操作（支持 .json / .txt / 源码模式等） ──

    // 1. JSON 展开 / 格式化 (Shift+Alt+F / Ctrl+Alt+L)
    const handleExpandAction = () => {
      const currentTab = useWindowStore.getState().activeTab();
      if (!currentTab) return;
      // code 与 markdown 源码模式均通过能力注册表分发；能力内部按当前模式判断可用性
      getEditorCapabilities(currentTab.key)?.codeOps?.expandJson();
    };

    const unregExpandShiftAltF = registerShortcut({
      key: 'Shift+Alt+F',
      action: handleExpandAction,
      scope: 'global',
      description: 'JSON 展开 / 格式化',
    });

    const unregExpandCtrlAltL = registerShortcut({
      key: 'Ctrl+Alt+L',
      action: handleExpandAction,
      scope: 'global',
      description: 'JSON 展开 / 格式化 (JetBrains)',
    });

    // 2. JSON 压缩 (Shift+Alt+M / Ctrl+Alt+M)
    const handleMinifyAction = () => {
      const currentTab = useWindowStore.getState().activeTab();
      if (!currentTab) return;
      getEditorCapabilities(currentTab.key)?.codeOps?.minifyJson();
    };

    const unregMinifyShiftAltM = registerShortcut({
      key: 'Shift+Alt+M',
      action: handleMinifyAction,
      scope: 'global',
      description: 'JSON 压缩为单行',
    });

    const unregMinifyCtrlAltM = registerShortcut({
      key: 'Ctrl+Alt+M',
      action: handleMinifyAction,
      scope: 'global',
      description: 'JSON 压缩为单行',
    });

    // 3. JSON 格式校验 (Shift+Alt+V / Ctrl+Alt+V)
    const handleValidateAction = () => {
      const currentTab = useWindowStore.getState().activeTab();
      if (!currentTab) return;
      const tools = getEditorCapabilities(currentTab.key)?.codeOps;
      if (tools?.validateSyntax) tools.validateSyntax();
      else tools?.validateJson();
    };

    const unregValidateShiftAltV = registerShortcut({
      key: 'Shift+Alt+V',
      action: handleValidateAction,
      scope: 'global',
      description: '语法校验',
    });

    const unregValidateCtrlAltV = registerShortcut({
      key: 'Ctrl+Alt+V',
      action: handleValidateAction,
      scope: 'global',
      description: '语法校验',
    });

    return () => {
      unregCtrlS();
      unregExplorer();
      unregOutline();
      unregCtrlF();
      unregCtrlH();
      unregCtrlW();
      unregExpandShiftAltF();
      unregExpandCtrlAltL();
      unregMinifyShiftAltM();
      unregMinifyCtrlAltM();
      unregValidateShiftAltV();
      unregValidateCtrlAltV();
    };
  // 所有 action 都在触发时读取 store 中的活动标签，无需随文件切换反复注销和注册。
  }, []);

  const explorerPanel = useRememberedPanelSize(explorerWidth, explorerVisible && !isBoardPresentationMode);

  return (
    <div className="nb-app-shell" data-presentation={isBoardPresentationMode || undefined}>
      {/* 标题栏 */}
      {!isBoardPresentationMode && <TitleBar key="app-titlebar" referenceKey={referenceTab?.key ?? null} onOpenReference={openReference}
        onQuickOpen={() => launchQuickAccess('files')} />}

      {/* 主区域 */}
      <div
        key="app-main"
        className="nb-workspace"
      >
        <Group
          id="nb-layout"
          orientation="horizontal"
          elementRef={layoutElementRef}
          style={{ width: '100%', height: '100%' }}
          onLayoutChanged={(layout, { isUserInteraction }) => {
            // Publish once on pointer release / resize key. Mount, restore and
            // constraint changes must not overwrite the user's preferred width.
            const pct = layout['nb-explorer'], container = layoutElementRef.current;
            if (!isUserInteraction || !container || typeof pct !== 'number') return;
            // Library percentages exclude separators; use the same pixel basis
            // so releasing the handle does not add the separator back to the pane.
            const availableWidth = Array.from(container.children).reduce((total, child) =>
              total + (child.hasAttribute('data-panel') ? (child as HTMLElement).offsetWidth : 0), 0);
            if (!availableWidth) return;
            const width = Math.round(pct / 100 * availableWidth);
            const store = useLayoutStore.getState();
            if (Math.abs(width - store.explorerWidth) >= 1) store.setExplorerWidth(width);
          }}
        >
          {/* 资源管理器 */}
          {!isBoardPresentationMode && explorerVisible && (
            <>
              <Panel
                id="nb-explorer"
                {...explorerPanel}
                groupResizeBehavior="preserve-pixel-size"
                defaultSize={explorerWidth}
                minSize={EXPLORER_MIN}
                maxSize={EXPLORER_MAX}
                style={{
                  background: 'var(--explorer-bg)',
                  overflow: 'hidden',
                }}
              >
                <Explorer />
              </Panel>
              <PanelResizeHandle label="调整资源管理器宽度" />
            </>
          )}

          {/* 编辑区 */}
          <DocumentWorkspace
            key="nb-editor-panel"
            referenceTab={isBoardPresentationMode ? undefined : referenceTab}
            onCloseReference={closeReference}
          >
            <div
              className="nb-editor-area"
              onFocusCapture={() => {
                checkActiveDocumentStillExists().catch(() => {});
              }}
              onPointerDownCapture={() => {
                checkActiveDocumentStillExists().catch(() => {});
              }}
              style={{
                position: 'relative',
                width: '100%',
                height: '100%',
                display: 'flex',
                flexDirection: 'column',
                overflow: 'hidden',
                background: 'var(--editor-bg)',
              }}
            >
              {/* 编辑器内容 */}
              <div
                style={{
                  flex: 1,
                  overflow: 'hidden',
                  position: 'relative',
                  display: 'flex',
                  flexDirection: 'column',
                }}
              >
                {/* 顶部操作栏（针对 Markdown 与代码/纯文本格式，支持多级菜单与收起/悬浮恢复） */}
                {!isBoardPresentationMode && tabs.length > 0 && activeTab && (
                  <EditorToolbar
                    activeTab={activeTab}
                    activeEditor={activeEditor}
                  />
                )}

                {/* 🔴 N08：Home 与编辑器容器并存——显示 Home（无活动标签）不销毁 */}
                {/* 已打开文档的会话/实例；不可回收类型（Markdown/Board 等）的实例保持挂载。 */}
                {/* display:none 不卸载 React 组件，编辑器内核与撤销历史完整保留。 */}
                {tabs.length === 0 || !activeTab ? (
                  <Suspense fallback={null}>
                    <WelcomeScreen
                      onOpenFile={openFileDialog}
                      onOpenFolder={openFolderDialog}
                      onOpenStaging={openStagingArea}
                      onOpenFavorites={() => useFavoritesStore.getState().openFavoritesModal()}
                      onNewMarkdown={newMarkdown}
                      onNewNativeDocument={newNativeDocument}
                      onNewText={newText}
                      onNewBoard={newBoard}
                      onNewMindmap={newMindmap}
                      onTextDiff={newTextDiff}
                      onNewDrawio={newDrawio}
                      onNewBitable={newBitable}
                      onNewMermaid={newMermaid}
                      onNewPlantUml={newPlantUml}
                      onNewInfographic={newInfographic}
                      onNewJson={newJson}
                      onNewYaml={newYaml}
                      onNewSql={newSql}
                      onNewXml={newXml}
                    />
                  </Suspense>
                ) : null}
                {activeTab?.kind === 'noteboard' && <Suspense fallback={null}><LinkedMarkdownBanner docKey={activeTab.key} /></Suspense>}
                {tabs.length > 0 ? (
                  <div
                    className="nb-document-stage"
                    data-outline={!isBoardPresentationMode && practiceSessionKey !== activeKey && showOutline && outlineVisible || undefined}
                    data-navigation-mode={navigationPanelMode}
                    style={{
                      flex: 1,
                      position: 'relative',
                      width: '100%',
                      height: '100%',
                      overflow: 'hidden',
                      // 🔴 N08：Home 可见时隐藏编辑器容器（视觉隐藏而非卸载）
                      display: !activeTab ? 'none' : 'flex',
                    }}
                  >
                    <div className="nb-document-editors" data-file-drop-zone="insert">{tabs.map((tab) => {
                      const isTabActive = tab.key === activeKey;
                      const isTransferring = transferringKeys.includes(tab.key);

                      return (
                        <div
                          key={tab.key}
                          inert={!isTabActive}
                          aria-hidden={!isTabActive}
                          style={{
                            display: 'flex',
                            flexDirection: 'column',
                            width: '100%',
                            height: '100%',
                            overflow: 'hidden',
                            ...(isTransferring
                              ? { pointerEvents: 'none' as const, opacity: 0.55 }
                              : {}),
                            ...(isTabActive
                              ? { position: 'relative' }
                              : {
                                  position: 'absolute',
                                  top: -99999,
                                  left: -99999,
                                  opacity: 0,
                                  pointerEvents: 'none',
                                  visibility: 'hidden',
                                  zIndex: -1,
                                }),
                          }}
                        >
                          {tab.kind === 'unsupported' ? (
                            <Suspense fallback={null}><UnsupportedView
                              filePath={tab.path ?? tab.key}
                              fileName={tab.displayName}
                              exportNotice={tab.exportNotice}
                              encodingRequired={tab.encodingRequired}
                            /></Suspense>
                          ) : tab.lazySource ? (
                            // 🔴 S10：恢复标签正文加载中（点击标签触发；不挂载空编辑器）
                            <div
                              style={{
                                display: 'flex',
                                flexDirection: 'column',
                                alignItems: 'center',
                                justifyContent: 'center',
                                gap: 8,
                                height: '100%',
                                background: 'var(--editor-bg)',
                                color: 'var(--editor-text-muted, #64748b)',
                                fontFamily: 'var(--ui-font-family, sans-serif)',
                                fontSize: 13,
                              }}
                            >
                              <span>正在加载「{tab.displayName}」…</span>
                            </div>
                          ) : (
                            // 用户确认的保活策略：稳定宿主随标签关闭才卸载，后台只暂停展示性工作。
                            <EditorActivityContext.Provider value={isTabActive}>
                              <EditorHost
                                tab={tab}
                                onEditorReady={isRichDocument(tab.kind)
                                  ? getMarkdownEditorReadyHandler(tab.key)
                                  : undefined}
                                unsupportedView={null}
                              />
                            </EditorActivityContext.Provider>
                          )}
                        </div>
                      );
                    })}</div>
                    {/* Temporarily clear the target area; keep the saved outline preference. */}
                    {!isBoardPresentationMode && practiceSessionKey !== activeKey && showOutline && (outlineVisible ? (
                      <Suspense fallback={null}><OutlinePanel editor={activeEditor} /></Suspense>
                    ) : (
                      <Tooltip content="展开导航面板" shortcut="Ctrl+Alt+B" side="left">
                        <button type="button" className="nb-outline-toggle nb-outline-open" aria-label="展开导航面板" aria-expanded="false"
                          onClick={() => useLayoutStore.getState().toggleOutline()}><List size={19}/></button>
                      </Tooltip>
                    ))}
                    {!isBoardPresentationMode && practiceSessionKey && (
                      <Suspense fallback={null}>
                        <InteractivePracticePanel activeEditor={activeEditor} activeKey={activeKey} />
                      </Suspense>
                    )}
                  </div>
                ) : null}

                {/* 自研现代搜索与替换栏 */}
                {!isBoardPresentationMode && <SearchReplaceBar />}
              </div>
            </div>
          </DocumentWorkspace>

        </Group>
      </div>

      {/* 状态栏 */}
      {!isBoardPresentationMode && statusBarVisible && <StatusBar key="app-statusbar"
        referencePdfKey={referenceTab?.kind === 'pdf' ? referenceTab.key : undefined}/>}
      <UnsavedGuardDialog
        dirtyTabs={dirtyPendingTabs}
        visible={dirtyPendingTabs.length > 0}
        onSave={handleSaveAndClose}
        onStash={handleStashAndClose}
        onDiscard={handleDiscardAndClose}
        onCancel={handleCancelClose}
      />

      {/* 仅处理应用运行期间原文件被删除的活动标签；重启恢复缺失文件会直接跳过。 */}
      <MissingFileDialog />

      {quickAccess && <Suspense fallback={null}>
        <QuickAccessDialog request={quickAccess} visualEditor={showOutline && activeKey ? markdownEditorsRef.current.get(activeKey) ?? null : null}
          onClose={() => setQuickAccess(null)} />
      </Suspense>}

      {/* 全局 Toast 提示 */}
      <ToastContainer />

      {/* 全局文件拖拽释放提示 */}
      {!isBoardPresentationMode && <FileDropOverlay />}
    </div>
  );
}
import { isRichDocument } from '../core/docKind';
