# 图表运行时加载边界

`manualChunks` 必须按真实所属包判断，不能用路径 `includes('mermaid')`：pnpm 路径和 `@excalidraw/mermaid-to-excalidraw` 都会误中。过去把转换器与 Mermaid 合包后，转换器的文字处理依赖又静态引入包含整个画板引擎的 Excalidraw chunk，普通图表渲染因此加载了无关编辑器。

现在仅显式归组 React 客户端/服务端与 KaTeX。Excalidraw 和 Mermaid 由 Rollup 按真实模块图分块，转换器只在真正请求画板转换时加载。强行把整个 `@excalidraw/excalidraw` 包聚合成单块，会让其入口和包含 open-color、jotai、roughjs 的共享模块互相静态依赖，在正式产物中触发 `Cannot access … before initialization`。开发服务器不经过同一分块过程，因此开发环境可打开不能替代生产回归。

画板的唯一懒载入口是 `editorLoaderFactories.board`。`BoardEditor` 在这个动态入口内部静态导入 Excalidraw，引擎初始化结束前，宿主资源保持 `loading`；导入失败直接进入宿主 `error`，显式重试由 `retryEditorLoad('board')` 重建失败资源。成功资源跨宿主共享。画板内部不再保留第二份加载 Promise 或吞掉导入异常，避免界面永久停留在加载占位。重试不刷新页面、不修改文档内容，也不启动后台自动重试。渲染异常继续由画板错误边界处理。

嵌入原生工作区的 Excalidraw 由所属画板标签请求演示。宿主窗口进入系统全屏，隐藏标签栏、资源管理器、状态栏和画板专用保存栏，画布使用整个客户区。Esc、关闭和切换标签都会结束该画板的演示，恢复进入演示前的窗口全屏状态。演示中的 Ctrl+Page Up 和 Ctrl+Page Down 仍可切换原生标签。独立 Tauri 窗口沿用自己的全屏切换，退出演示时恢复原先状态。演示只修改临时窗口布局和编辑器显示状态，场景保存与撤销历史独立。

宿主重建资源不能清除浏览器原生 ESM 模块映射中的失败记录。Chromium 中同 URL 的动态模块抓取/求值失败可能在显式重试后继续失败；此时保留可见错误、文档和关闭入口，沿用界面的保存后安全重启提示。不会为此创建不断变化的模块 URL 或重复引擎实例。

生产回归：先 `pnpm exec vite build --outDir .tmp/board-loading-dist`，再运行 `node scripts/check-board-loading.mjs --dist .tmp/board-loading-dist` 和 `node scripts/check-budget.mjs --check --dist .tmp/board-loading-dist`。浏览器脚本使用已安装的 Playwright（可由 `PLAYWRIGHT_MODULE` 指定）与 Edge（可由 `BROWSER_CHANNEL` 指定），关闭外网请求，验证新建画板、绘制、撤销/重做、引擎请求失败的可见错误与显式重试，以及思维导图/多维表格入口。预热后再完成 5 轮画板绘制与关闭，以 CDP 全 GC 后 JavaScript 堆、DOM 节点和 JS 事件监听数检查关闭后的保留情况，并核验引擎不重复抓取。结果保存在 `test-results/board/loading-production.json`；该堆数据不代表原生窗口或整个渲染进程的内存。启动预算从构建模块来源清单核验，不能依赖 chunk 名称。此测试模拟 Tauri IPC，不覆盖原生窗口或真实文件写入。

构建图对比：Mermaid 引擎的增量静态依赖从 7,252,700 字节降至 623,051 字节；实际图种仍会按需加载自己的渲染模块。此数字是 JavaScript 文件大小，不是运行内存。内存需在相同文档、窗口、DPI、操作和采样时点另行测量，不能换算为已经减少 100 MB。

Mermaid 编辑器和独立图表预览共享 `mermaidTheme`，使用真实主题 ID `chen-guang` / `hu-po` / `mo-ye`，不将墨夜误判为不存在的 `dark`。墨夜与赤陶分别指定节点、描边、连线、箭头、边标签和时序信号颜色。渲染缓存签名包含主题；所有图表共用一个根主题 MutationObserver，最后一个订阅者卸载时断开。切换主题取消过期排队任务，非活动或源码编辑状态继续保持视口门控；PlantUML 不因 Mermaid 配色变化重新发起网络预览。串行 Mermaid 渲染 host 在成功、失败和取消后都释放，默认文档导出显式使用 `default` 配色，独立于界面主题。

`scripts/check-dark-containers.mjs` 在真实 Edge 中验证三主题与返回墨夜、流程和时序箭头/线/标记、醒目块预设与自定义底色、文字对比度、原始 HTML/剪贴板及渲染 host 清理，并保存截图；`check-readable-ink.mjs` 覆盖文字高亮、行内代码、表格、图注与配色预览。

单图复制/导出同样固定为浅色：块内、全屏和独立 Mermaid 预览仅在用户选择 SVG/PNG 后通过 `prepareSource` 惰性请求 `default` 渲染，不改变屏幕 SVG。每份当前源码最多缓存一个不超过 2,000,000 字符的成功结果；源码/文档变化或菜单宿主卸载取消未完成准备并释放缓存闭包，失败不缓存。PlantUML/Infographic 保持原出口。
