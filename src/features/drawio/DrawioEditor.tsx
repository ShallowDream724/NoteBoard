// NoteBoard Draw.io 深度集成编辑器
// 基于 Diagrams.net Embed 协议 + postMessage 双向通信 + 主题联动与自动保存 + Ctrl+S 统一保存
// 详见 docs/09-开发路线图.md

import React, { useState, useEffect, useRef } from 'react';
import { Download, FileCode, RefreshCw, WifiOff, Globe } from 'lucide-react';
import { useDocumentStore } from '../../stores/documentStore';
import { useWindowStore } from '../../stores/windowStore';
import { showToast } from '../../stores/toastStore';
import { saveDocument } from '../editor-code/orchestration/saveDocument';
import { buildExportFileName, exportBlobWithDialog } from '../export/chartExport';
import { Tooltip } from '../../components/Tooltip';
// 🔴 S12：回收接入——能力注册表（flush 经导出回包确认）与内容版本
import {
  registerEditorCapabilities,
  getDocumentRevision,
  bumpDocumentRevision,
} from '../../core/editor/editorRegistry';
import { getSessionGeneration, submitCapturedContent } from '../session/documentSession';
import type { EditorCapabilities, FlushReason } from '../../core/editor/editorTypes';
import { perfMarkEditorInstanceReady } from '../../core/perf/editorReadyMark';

interface DrawioEditorProps {
  docKey: string;
  onSave?: () => Promise<boolean>;
}

/** 🔴 S12：实例代际序号（同 docKey 重挂载递增；注册表删除保护） */
let nextDrawioInstanceId = 0;
const DRAWIO_ORIGIN = 'https://embed.diagrams.net';
const PNG_SIGNATURE = [0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a];

type ImageExportFormat = 'svg' | 'png';

async function decodeImageExport(data: unknown, format: ImageExportFormat): Promise<Blob | null> {
  if (typeof data !== 'string' || !data.trim()) return null;

  if (format === 'png') {
    if (!/^data:image\/png[;,]/i.test(data)) return null;
    const response = await fetch(data);
    if (!response.ok) return null;
    const blob = await response.blob();
    const signature = new Uint8Array(await blob.slice(0, PNG_SIGNATURE.length).arrayBuffer());
    return PNG_SIGNATURE.every((byte, index) => signature[index] === byte) ? blob : null;
  }

  let svg = data.trimStart();
  if (/^data:/i.test(svg)) {
    if (!/^data:image\/svg\+xml[;,]/i.test(svg)) return null;
    const response = await fetch(svg);
    if (!response.ok) return null;
    svg = await response.text();
  }
  const root = new DOMParser().parseFromString(svg, 'image/svg+xml').documentElement;
  const svgNamespace = 'http://www.w3.org/2000/svg';
  if (root.localName !== 'svg' || (root.namespaceURI && root.namespaceURI !== svgNamespace)) return null;
  if (!root.namespaceURI) {
    root.setAttribute('xmlns', svgNamespace);
    svg = new XMLSerializer().serializeToString(root);
  }
  return new Blob([svg], { type: 'image/svg+xml;charset=utf-8' });
}

const DEFAULT_DRAWIO_XML = `<mxfile host="NoteBoard" modified="${new Date().toISOString()}" agent="NoteBoard" version="0.1.3" etag="noteboard">
  <diagram id="diagram_1" name="第 1 页">
    <mxGraphModel dx="1000" dy="800" grid="1" gridSize="10" guides="1" tooltips="1" connect="1" arrows="1" fold="1" page="1" pageScale="1" pageWidth="1169" pageHeight="827" background="none" math="0" shadow="0">
      <root>
        <mxCell id="0" />
        <mxCell id="1" parent="0" />
        <mxCell id="2" value="开始绘图" style="rounded=1;whiteSpace=wrap;html=1;fillColor=#dae8fc;strokeColor=#6c8ebf;" vertex="1" parent="1">
          <mxGeometry x="340" y="240" width="120" height="60" as="geometry" />
        </mxCell>
      </root>
    </mxGraphModel>
  </diagram>
</mxfile>`;

export function DrawioEditor({ docKey, onSave }: DrawioEditorProps) {
  // Consent, iframe identity and asynchronous requests belong to one document
  // view. A different key mounts a fresh session before any message is handled.
  return <DrawioSession key={docKey} docKey={docKey} onSave={onSave} />;
}

function DrawioSession({ docKey, onSave }: DrawioEditorProps) {
  const setContent = useDocumentStore((s) => s.setContent);
  const setTabDirty = useWindowStore((s) => s.setTabDirty);

  const iframeRef = useRef<HTMLIFrameElement>(null);
  const [onlineEnabled, setOnlineEnabled] = useState(false);
  const onlineEnabledRef = useRef(false);
  const [reloadAttempt, setReloadAttempt] = useState(0);
  const generation = useRef(getSessionGeneration(docKey));
  const [isLoaded, setIsLoaded] = useState(false);
  const [loadError, setLoadError] = useState<string | null>(null);
  // 🔴 S12：能力对象（canSuspend/flush 回包判断）需要的同步镜像
  const isLoadedRef = useRef(false);
  const loadErrorRef = useRef<string | null>(null);
  /**
   * 🔴 S12/R3-06：向 iframe 发起 xml 导出请求并等待回包（串行 + 3 秒超时）。
   * 🔴 R3-06 请求标识匹配：在途请求持有 requestId；回包只被当前在途请求消费——
   *    超时后的迟到回包（请求已结束）不再写正文（C11）；超时返回 null（C10：
   *    没有最新内容证明即失败，调用方不回退旧镜像当成功）。
   */
  const pendingExportRef = useRef<{
    requestId: string;
    resolve: (xml: string | null) => void;
    timer: ReturnType<typeof setTimeout>;
  } | null>(null);
  const pendingImageExportRef = useRef<{ requestId: string; format: ImageExportFormat; timer: ReturnType<typeof setTimeout> } | null>(null);
  /** 导出请求序号（单调递增；每个请求持有唯一 ID） */
  const nextExportRequestIdRef = useRef(0);
  const docKeyRef = useRef(docKey);
  docKeyRef.current = docKey;
  /** 🔴 N10.2：当前实例代际的镜像（init 事件处的就绪标记读取，不依赖渲染闭包） */
  const drawioInstanceIdRef = useRef<string>('drawio-0');

  /**
   * 🔴 S12/R3-06：向 iframe 发起 xml 导出请求并等待回包（串行 + 3 秒超时）。
   * 收到对应 format==='xml' 的 export 回包即确认引擎当前权威 XML——
   * flush 据此确认"恢复能力"（挂载重新 load 该 XML 即完整恢复）；
   * 超时/未就绪返回 null（🔴 C10：不回退旧镜像——没有最新内容证明即失败，
   * 调用方保守不回收）。🔴 C11：超时后请求即作废——迟到回包与新请求不匹配
   * 时丢弃（回包处理器按 requestId 匹配当前在途请求）。
   */
  const requestExportXml = (): Promise<string | null> => {
    const win = iframeRef.current?.contentWindow ?? null;
    if (!isLoadedRef.current || !win) return Promise.resolve(null);
    // 单实例保持一个权威捕获在途；请求标识由官方 export 回包的 message 原样带回。
    if (pendingExportRef.current) return Promise.resolve(null);
    const requestId = `${drawioInstanceIdRef.current}:${++nextExportRequestIdRef.current}`;
    return new Promise((resolve) => {
      const timer = setTimeout(() => {
        // 🔴 C11：超时即作废请求（pending 清空）——之后到达的回包将无人消费
        if (pendingExportRef.current?.requestId === requestId) {
          pendingExportRef.current = null;
        }
        resolve(null);
      }, 3000);
      pendingExportRef.current = {
        requestId,
        timer,
        resolve: (xml) => {
          clearTimeout(timer);
          if (pendingExportRef.current?.requestId === requestId) {
            pendingExportRef.current = null;
          }
          resolve(xml);
        },
      };
      // 导出从图模型读取数据。先提交仍在就地编辑的单元格，再捕获文件正文。
      win.postMessage(JSON.stringify({ action: 'resetEditor' }), DRAWIO_ORIGIN);
      // 官方 XML 导出在 msg.message 回传该对象，在 msg.xml 回传正文；不能假定响应按序到达。
      win.postMessage(JSON.stringify({ action: 'export', format: 'xml', requestId }), DRAWIO_ORIGIN);
    });
  };

  // 🔴 S12：注册能力对象（回收调度/保存/暂存统一走 core 注册表）
  useEffect(() => {
    const instanceId = `drawio-${(nextDrawioInstanceId += 1)}`;
    drawioInstanceIdRef.current = instanceId;
    const capabilities: EditorCapabilities = {
      docKey,
      instanceId,
      getRevision: () => getDocumentRevision(docKey),
      flush: async (reason: FlushReason) => {
        const key = docKeyRef.current;
        if (getSessionGeneration(key) !== generation.current) return null;
        const current = useDocumentStore.getState().getDocument(key)?.content;
        // close：iframe 即将销毁，不再等待回包——直接以最近 autosave 镜像为权威
        if (reason === 'close' || !onlineEnabledRef.current) {
          if (current == null) return null;
          return { docKey: key, instanceId, revision: getDocumentRevision(key), content: current };
        }
        // 🔴 R3-06/C10：导出回包确认（计划 I 节：收到对应导出请求的有效回包并确认
        //    恢复能力才允许回收）——超时/未就绪返回 **null**（失败：没有最新内容
        //    证明不回退旧镜像当成功，调用方保守不回收/保留实例）
        const xml = await requestExportXml();
        if (xml === null || getSessionGeneration(key) !== generation.current) {
          return null;
        }
        submitCapturedContent(key, { instanceId, revision: getDocumentRevision(key), content: xml });
        return { docKey: key, instanceId, revision: getDocumentRevision(key), content: xml };
      },
      focus: () => {
        // Drawio 无独立键盘焦点入口，焦点由 iframe 自身接管
      },
      getSelectedText: () => '',
      // 🔴 S12：引擎加载成功且无错误时可回收（内容经 autosave 同步 store +
      //    flush 导出回包双重确认；挂载时从 store XML 重新 load 完整恢复）
      canSuspend: () => !onlineEnabledRef.current || (isLoadedRef.current && !loadErrorRef.current),
      hasUnconfirmedInput: () => onlineEnabledRef.current && isLoadedRef.current,
    };
    return registerEditorCapabilities(capabilities);
  }, [docKey]);

  // 获取当前主题
  const isDark = document.documentElement.getAttribute('data-theme') === 'dark';

  // 构建 Diagrams.net 嵌入 URL（添加 saveAndExit=0&noSaveBtn=1&noExitBtn=1 隐藏内置保存与退出按钮）
  const embedUrl = `${DRAWIO_ORIGIN}/?embed=1&ui=min&spin=1&proto=json&libraries=1&saveAndExit=0&noSaveBtn=1&noExitBtn=1${isDark ? '&dark=1' : '&dark=0'}`;

  // 监听 Draw.io postMessage 事件
  useEffect(() => {
    if (!onlineEnabled) return;
    let active = true;
    const isCurrent = () => active && getSessionGeneration(docKey) === generation.current;
    let timeoutTimer: ReturnType<typeof setTimeout> | null = setTimeout(() => {
      if (isCurrent() && !isLoadedRef.current) {
        setLoadError('加载 Diagrams.net 引擎耗时较长，请检查网络或点击重新加载');
        // 🔴 S12：能力对象同步镜像（canSuspend 立即感知错误态）
        loadErrorRef.current = '加载 Diagrams.net 引擎耗时较长，请检查网络或点击重新加载';
      }
    }, 15000);
    const frame = iframeRef.current;
    const handleFrameError = () => {
      if (!isCurrent()) return;
      setIsLoaded(false);
      isLoadedRef.current = false;
      setLoadError('无法加载 Draw.io 绘图引擎，请检查网络连接');
      loadErrorRef.current = '无法加载 Draw.io 绘图引擎，请检查网络连接';
    };
    frame?.addEventListener('error', handleFrameError);

    const handleMessage = async (e: MessageEvent) => {
      // 过滤非目标 iframe 消息
      if (!isCurrent() || e.origin !== DRAWIO_ORIGIN || !iframeRef.current || e.source !== iframeRef.current.contentWindow) {
        return;
      }

      try {
        const msg = typeof e.data === 'string' ? JSON.parse(e.data) : e.data;
        if (!msg || typeof msg !== 'object') return;

        // 1. 处理配置请求 (若服务端发送 configure)
        if (msg.event === 'configure') {
          iframeRef.current?.contentWindow?.postMessage(
            JSON.stringify({
              action: 'configure',
              config: {},
            }),
            DRAWIO_ORIGIN,
          );
        }

        // 2. Draw.io 初始化就绪事件
        if (msg.event === 'init') {
          if (timeoutTimer) {
            clearTimeout(timeoutTimer);
            timeoutTimer = null;
          }
          setIsLoaded(true);
          setLoadError(null);
          // 🔴 S12：能力对象的同步镜像（canSuspend/flush 回包判断）
          isLoadedRef.current = true;
          loadErrorRef.current = null;
          // 🔴 N10.2：Drawio 实例就绪终点（引擎 init + 能力注册完成；requestId 与打开请求对齐）
          perfMarkEditorInstanceReady(docKey, drawioInstanceIdRef.current);
          // 🔴 R3-06：init 的初始 XML 经 ref 读取（doc.content 变化不重启消息订阅——
          //    每次内容更新 cleanup 会终结正在等待的导出请求）
          const currentContent = useDocumentStore.getState().getDocument(docKey)?.content;
          const xml = currentContent?.trim() ? currentContent : DEFAULT_DRAWIO_XML;
          iframeRef.current?.contentWindow?.postMessage(
            JSON.stringify({
              action: 'load',
              autosave: 1,
              xml,
            }),
            DRAWIO_ORIGIN,
          );
        }

        // 3. 自动保存与手动保存事件
        if (msg.event === 'autosave' || msg.event === 'save') {
          if (typeof msg.xml === 'string' && useDocumentStore.getState().getDocument(docKey)?.content !== msg.xml) {
            // 🔴 S12：引擎推送的真实内容变化推进 revision（会话屏障校验用）
            bumpDocumentRevision(docKey);
            setContent(docKey, msg.xml);
            setTabDirty(docKey, useDocumentStore.getState().getDocument(docKey)?.isDirty ?? true);
          }
          if (msg.event === 'save') {
            const saved = await (onSave ? onSave() : saveDocument(docKey));
            if (saved && isCurrent()) showToast('Draw.io 图表已保存');
          }
        }

        // 4. 导出事件
        if (msg.event === 'export') {
          if (msg.format === 'xml') {
            // 请求关联以官方回传 message 为准，缺失/乱序/重复回包不会污染后续请求。
            const request = typeof msg.message === 'string' ? JSON.parse(msg.message) : msg.message;
            const pending = pendingExportRef.current;
            if (!pending || request?.action !== 'export' || request?.format !== 'xml'
              || request?.requestId !== pending.requestId) return;
            // 当前官方实现只回 xml；兼容旧服务的 data，但两种字段都必须经过同一请求身份校验。
            const xml = typeof msg.xml === 'string' ? msg.xml : typeof msg.data === 'string' ? msg.data : null;
            pending.resolve(msg.error ? null : xml);
          } else {
            const request = typeof msg.message === 'string' ? JSON.parse(msg.message) : msg.message;
            const pending = pendingImageExportRef.current;
            if (!pending || (msg.format !== pending.format && !(msg.error && msg.format == null)) || request?.action !== 'export'
              || request?.format !== pending.format || request?.requestId !== pending.requestId) return;
            clearTimeout(pending.timer);
            pendingImageExportRef.current = null;
            const format = pending.format;
            const label = format.toUpperCase();
            if (msg.error) {
              showToast(`导出 ${label} 失败，绘图引擎未能生成图片`, 'error');
              return;
            }

            const blob = await decodeImageExport(msg.data, format).catch(() => null);
            if (!isCurrent()) return;
            if (!blob) {
              showToast(`导出 ${label} 失败，绘图引擎返回的图片无效`, 'error');
              return;
            }

            const baseName = buildExportFileName(useDocumentStore.getState().getDocument(docKey)?.displayName, 'drawio');
            const filters = [
              { name: format === 'svg' ? 'SVG 矢量图 (*.svg)' : 'PNG 图片 (*.png)', extensions: [format] },
              { name: '全部文件 (*.*)', extensions: ['*'] },
            ];
            try {
              const saved = await exportBlobWithDialog(blob, `${baseName}.${format}`, filters);
              if (saved && isCurrent()) showToast(`绘图已成功导出为 ${label}`, 'success');
            } catch (error) {
              if (!isCurrent()) return;
              const detail = error instanceof Error && error.message ? error.message : '无法保存文件';
              showToast(`导出 ${label} 失败，${detail}`, 'error');
            }
          }
        }
      } catch (err) {
        console.error('解析 Draw.io 消息失败:', err);
      }
    };

    window.addEventListener('message', handleMessage);
    return () => {
      active = false;
      isLoadedRef.current = false;
      if (timeoutTimer) clearTimeout(timeoutTimer);
      window.removeEventListener('message', handleMessage);
      frame?.removeEventListener('error', handleFrameError);
      // 🔴 S12：卸载时终结在途导出请求（不再有回包）
      const pending = pendingExportRef.current;
      if (pending) {
        clearTimeout(pending.timer);
        pendingExportRef.current = null;
        pending.resolve(null);
      }
      const imageExport = pendingImageExportRef.current;
      if (imageExport) { clearTimeout(imageExport.timer); pendingImageExportRef.current = null; }
    };
    // 🔴 R3-06：订阅稳定——doc.content/isLoaded 变化不重建消息监听
    //    （此前每次 autosave 都会 cleanup 终结在途导出请求；内容读取改经 getState）
  }, [docKey, onlineEnabled, reloadAttempt, setContent, setTabDirty, onSave]);

  // 触发导出请求 (SVG 或 PNG)
  const handleRequestExport = (format: ImageExportFormat) => {
    const frameWindow = iframeRef.current?.contentWindow;
    if (!onlineEnabled || !isLoadedRef.current || !frameWindow || pendingImageExportRef.current) return;
    const requestId = `${drawioInstanceIdRef.current}:${++nextExportRequestIdRef.current}`;
    const label = format.toUpperCase();
    const timer = setTimeout(() => {
      if (pendingImageExportRef.current?.requestId !== requestId) return;
      pendingImageExportRef.current = null;
      if (getSessionGeneration(docKey) === generation.current) showToast(`导出 ${label} 超时，请重试`, 'error');
    }, 30000);
    pendingImageExportRef.current = { requestId, format, timer };

    try {
      frameWindow.postMessage(JSON.stringify({ action: 'export', format, requestId }), DRAWIO_ORIGIN);
    } catch {
      clearTimeout(timer);
      pendingImageExportRef.current = null;
      showToast(`导出 ${label} 失败，无法联系绘图引擎`, 'error');
    }
  };

  return (
    <div
      style={{
        width: '100%',
        height: '100%',
        display: 'flex',
        flexDirection: 'column',
        background: 'var(--editor-bg, #ffffff)',
        position: 'relative',
        overflow: 'hidden',
      }}
    >
      {/* 顶部操作条 */}
      <div
        style={{
          height: 36,
          minHeight: 36,
          display: 'flex',
          alignItems: 'center',
          justifyContent: 'space-between',
          padding: '0 12px',
          borderBottom: '1px solid var(--editor-border, #e2e8f0)',
          background: 'var(--editor-surface, #f8fafc)',
          fontSize: 12,
          userSelect: 'none',
        }}
      >
        <div style={{ display: 'flex', alignItems: 'center', gap: 8, fontWeight: 600 }}>
          <FileCode size={15} color="var(--editor-accent, #3b82f6)" />
          <span>Draw.io 绘图编辑器</span>
          {onlineEnabled && !isLoaded && !loadError && (
            <span style={{ fontSize: 11, color: 'var(--editor-text-muted)', fontWeight: 400 }}>
              加载引擎中
            </span>
          )}
        </div>

        <div style={{ display: 'flex', alignItems: 'center', gap: 6 }}>
          {/* 导出 SVG 按钮 */}
          <Tooltip content="导出为 SVG 矢量图" side="bottom" sideOffset={4}>
            <button
              type="button"
              onClick={() => handleRequestExport('svg')}
              aria-label="导出为 SVG 矢量图"
              disabled={!onlineEnabled || !isLoaded}
              style={{
                display: 'flex',
                alignItems: 'center',
                gap: 4,
                padding: '3px 8px',
                borderRadius: 4,
                border: '1px solid var(--editor-border, #e2e8f0)',
                background: 'var(--editor-bg, #ffffff)',
                color: 'var(--editor-text, #1e293b)',
                cursor: isLoaded ? 'pointer' : 'default',
                opacity: isLoaded ? 1 : 0.5,
                fontSize: 11,
              }}
            >
              <Download size={12} />
              <span>导出 SVG</span>
            </button>
          </Tooltip>
          {/* 导出 PNG 按钮 */}
          <Tooltip content="导出为 PNG 图片" side="bottom" sideOffset={4}>
            <button
              type="button"
              onClick={() => handleRequestExport('png')}
              aria-label="导出为 PNG 图片"
              disabled={!onlineEnabled || !isLoaded}
              style={{
                display: 'flex',
                alignItems: 'center',
                gap: 4,
                padding: '3px 8px',
                borderRadius: 4,
                border: '1px solid var(--editor-border, #e2e8f0)',
                background: 'var(--editor-bg, #ffffff)',
                color: 'var(--editor-text, #1e293b)',
                cursor: isLoaded ? 'pointer' : 'default',
                opacity: isLoaded ? 1 : 0.5,
                fontSize: 11,
              }}
            >
              <Download size={12} />
              <span>导出 PNG</span>
            </button>
          </Tooltip>
        </div>
      </div>

      {/* Draw.io iframe 嵌入容器 */}
      <div style={{ flex: 1, position: 'relative', width: '100%', height: '100%' }}>
        {!onlineEnabled && <div style={{ height: '100%', display: 'flex', flexDirection: 'column', alignItems: 'center', justifyContent: 'center', gap: 12, padding: 24, textAlign: 'center', color: 'var(--editor-text)' }}>
          <Globe size={32} color="var(--editor-text-muted)" />
          <strong>启用在线绘图编辑器</strong>
          <p style={{ maxWidth: 430, margin: 0, lineHeight: 1.7, color: 'var(--editor-text-muted)', fontSize: 13 }}>绘图由 diagrams.net 提供。启用后，当前图表内容会传入其在线页面。重新打开时需再次启用。</p>
          <button type="button" className="nb-btn-primary" onClick={() => { onlineEnabledRef.current = true; setOnlineEnabled(true); }}>启用在线编辑</button>
        </div>}
        {onlineEnabled && <iframe
          key={reloadAttempt}
          ref={iframeRef}
          src={embedUrl}
          title="Draw.io Editor"
          sandbox="allow-scripts allow-same-origin"
          allow="clipboard-write"
          referrerPolicy="no-referrer"
          style={{
            width: '100%',
            height: '100%',
            border: 'none',
            display: 'block',
          }}
        />}

        {/* 离线/异常提示 */}
        {loadError && (
          <div
            style={{
              position: 'absolute',
              inset: 0,
              display: 'flex',
              flexDirection: 'column',
              alignItems: 'center',
              justifyContent: 'center',
              background: 'var(--editor-bg, #ffffff)',
              color: 'var(--editor-text, #1e293b)',
              padding: 24,
              gap: 12,
              zIndex: 10,
            }}
          >
            <WifiOff size={40} color="var(--editor-text-muted, #94a3b8)" />
            <span style={{ fontSize: 14, fontWeight: 500 }}>{loadError}</span>
            <button
              type="button"
              onClick={() => {
                setLoadError(null);
                setIsLoaded(false);
                // 🔴 S12：同步镜像（重连期间不可回收）
                loadErrorRef.current = null;
                isLoadedRef.current = false;
                setReloadAttempt(attempt => attempt + 1);
              }}
              style={{
                padding: '6px 14px',
                borderRadius: 6,
                background: 'var(--editor-accent, #3b82f6)',
                color: '#ffffff',
                border: 'none',
                cursor: 'pointer',
                fontSize: 13,
                display: 'flex',
                alignItems: 'center',
                gap: 6,
              }}
            >
              <RefreshCw size={14} />
              <span>重新连接</span>
            </button>
          </div>
        )}
      </div>
    </div>
  );
}
