// NoteBoard 前端入口
// 防首屏闪烁：render 前同步读 localStorage 缓存写 data-theme

import React from 'react';
import { createRoot } from 'react-dom/client';
import { invoke, isTauri } from '@tauri-apps/api/core';
import type { PrintSource } from './features/specialty/PrintPreview';
import { getCurrentWindow } from '@tauri-apps/api/window';
import { loadCanvasImage, notifyImagePainted } from './features/specialty/imageStartup';
import './styles/globals.css';
import './styles/scrollbar.css';
import { applyCachedTheme, applyCachedTypography } from './core/theme/applyTheme';
import { perfMark } from './core/perf/perfMarks';
import { installMediaGestureBoundary } from './core/mediaGestures';

// 🔴 性能诊断：js_entry 是模块体首行执行的代理标记（静态依赖已求值完毕）；
// head 中 __nbHtmlTs 记录了 HTML 解析的更早点，两者差值可估算入口依赖求值开销。
perfMark('js_entry', { htmlTs: (window as unknown as { __nbHtmlTs?: number }).__nbHtmlTs ?? -1 });

// 🔴 防首屏闪烁：在 React 渲染之前同步注入主题
if (!applyCachedTheme()) {
  // 没有缓存，默认使用系统主题
  const prefersDark = window.matchMedia('(prefers-color-scheme: dark)').matches;
  document.documentElement.dataset.theme = prefersDark ? 'mo-ye' : 'chen-guang';
}

// 🔴 防首屏闪烁：同步注入排版变量
applyCachedTypography();
const disposeMediaGestures = installMediaGestureBoundary(document);
if (import.meta.hot) import.meta.hot.dispose(disposeMediaGestures);

const root = createRoot(document.getElementById('root')!);
const specialty = isTauri() && getCurrentWindow().label === 'nb-native-specialty';
const imageOnly = specialty && (window as Window & { __NB_IMAGE_CANVAS__?: boolean }).__NB_IMAGE_CANVAS__ === true;
async function start() {
  if (imageOnly) {
    // Read the original while the browser loads the canvas and its styles.
    const launch = loadCanvasImage();
    const { NativeImageCanvas } = await import('./features/specialty/ImageCanvasWindow');
    root.render(<NativeImageCanvas launch={launch} />);
  } else if (specialty && (window as Window & { __NB_PRINT_PREVIEW__?: boolean }).__NB_PRINT_PREVIEW__) {
    // Avoid loading editor state and waiting for a React effect before requesting the snapshot.
    const [payload, { default: PrintPreview }] = await Promise.all([
      invoke<{ mode: 'print'; snapshot: PrintSource }>('native_specialty_payload'),
      import('./features/specialty/PrintPreview'),
      import('./stores/settingsStore').then(({ useSettingsStore }) => useSettingsStore.getState().init({ syncDocumentPolicies: false })),
    ]);
    if (payload.mode !== 'print') throw new Error('无法取得导出文档');
    root.render(<PrintPreview snapshot={payload.snapshot} />);
  } else if (specialty) {
    const { default: SpecialtyWindow } = await import('./features/specialty/SpecialtyWindow');
    root.render(<SpecialtyWindow />);
  } else {
    const { default: App } = await import('./App');
    root.render(<React.StrictMode><App /></React.StrictMode>);
  }

  requestAnimationFrame(() => perfMark('root_first_frame_raf'));
}

void start().catch((reason: unknown) => {
  root.render(<div role="alert" ref={node => { if (node && imageOnly) notifyImagePainted(); }}>
    加载失败：{String(reason)}
    {specialty && <button onClick={() => void getCurrentWindow().destroy()}>关闭</button>}
  </div>);
});
