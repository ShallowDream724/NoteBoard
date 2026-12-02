# CPUI 迁移规划

2026-12-02。CPUI 承载 NoteBoard 的桌面界面、普通 NB 与 Markdown 的阅读和编辑，以及冷开的内嵌 Mermaid 和 TeX 渲染。HTML 预览、独立专用编辑器和打印按需启动 WebView。完整功能、三个主题及旧文件兼容按[正式版验收条件](cpui-windows-probe.md#下一版的发布条件)执行，已验证结果与待验项见[桌面功能对照](cpui-parity.md)。

## 应用与参考项目

在 NoteBoard 内保留文档身份、NB 与 Markdown 文件契约、工作区行为以及保存与恢复语义。Winc 是可见区布局、长文件读取与键鼠交互的参考项目。实现以 NoteBoard 和 CPUI 为基础，独立选择适合各项能力的库。[Winc 模块清单](https://github.com/DEEIX-AI/Winc/blob/31c1ca496bdf4966210d62f3d6d13f54f173fa59/Cargo.toml)

## 使用过程中哪些操作需要浏览器

| 用户操作 | 实现与启动时机 |
| --- | --- |
| 启动、浏览目录、恢复后台标签、打开源码 | 原生工作区与文本编辑器。后台标签先恢复身份及阅读位置，等用户打开特定内容时再加载对应引擎。 |
| 阅读、编写 NB / MD，编辑表格、注释、书签和醒目块，在源码和可视化间切换 | 一套原生结构编辑器负责输入法、选区、剪贴、撤销和保存。两种视图共享文档与位置映射。粘贴网页解析剪贴板里的 HTML 和文本，常规富文本粘贴无需显示网页。 |
| 给图片写图注，操作宫格或轮播 | 按图片资源和布局信息原生绘制。切换幻灯片属于阅读状态。保留裁剪或标注时，通过专用图片编辑器处理，确认后写回文档历史。拖动排序、图注编辑及打印页的列布局各自对照。 |
| 编辑公式或 Mermaid，复制图表 | 源码一直可编辑。原生排版或渲染器返回带尺寸的图形，源码、适用主题或 DPI 改变后重新取图。内嵌 Mermaid 的 Windows 样例验证了放大查看和 SVG/PNG 导出。对照现版验收深色箭头、复制到外部应用和导出配色。[现版图表行为](../diagram-runtime-loading.md) |
| 阅读信息图、PlantUML，或从网页粘贴图文 | 信息图复用既有语法与模板，在原生视图排版。PlantUML 维持缓存及用户启用在线预览的语义，网络响应中的 SVG 经原生图形层显示。剪贴板导入解析 HTML、图片和表格并转成文档节点。这些操作都纳入普通笔记零 WebView 的验收。 |
| 看 HTML 源码或进入应用内网页预览 | 源码由文本编辑器承担。HTML 默认打开预览，所用 WebView2 读取未保存的编辑缓冲区并解析获准的本地相对资源。普通 HTML 禁用作者脚本，对依赖脚本的页面提供系统浏览器入口。[HTML 行为](html-source.md) |
| 使用 Draw.io 或 Excalidraw | 允许在独立画板标签使用 WebView，接入全局快捷键、保存和关闭流程。Draw.io 在线编辑沿用用户启用后加载 diagrams.net 的行为；Excalidraw 沿用本地、可离线的引擎。 |
| 浏览 PDF、Office、CSV，使用思维导图或多维表格 | PDFium 按页绘制 PDF，CSV/TSV 原生表格只解码可见单元格，Office 文件沿用文件信息与系统应用入口。思维导图和多维表格按需启动稳定版专用编辑器，并经 CPUI 宿主核对保存、焦点和关闭。 |
| 打印或导出笔记 | 从完整文档快照输出。打印与打印预览允许按需调用 WebView，分别验证中文断行、宽表、矢量图与可选文字。保存 NB、写出 Markdown 等序列化操作直接使用文档模型。 |

允许使用 WebView 的场景按需创建内容视图。切到别的标签时保留有编辑状态的视图，最后一个依赖它的标签与输出任务关闭后释放本应用持有的运行时资源。普通正文统一持有光标与撤销。干净会话打开含图笔记时已观察到零 WebView2 子进程。已打开画板再读写含图笔记的场景，以进程和任务归属复核普通笔记仍走原生路径。

## 实施与发布

原生 Windows 入口在 `native/crates/desktop`。仓库根目录执行 `npm run build:native -- --debug` 生成可联测的原生主程序、网页专用程序及 PDFium。`npm run build:native -- --bundle` 生成 NSIS 安装包。安装包保留 `noteboard.exe` 作为系统文件关联的目标，按需启动同目录 `noteboard-web.exe`。开发目录里的两个对应文件分别叫 `noteboard-cpui.exe` 和 `noteboard.exe`。候选安装包与原有桌面的构建目录分开。

普通 NB、Markdown 和图片使用原生视图。Windows 独立桌面在空配置和 200% 显示缩放下冷开 NB 样本，显示了中文流程图、行内根式及块级积分，八秒采样内仅出现调试控制台宿主。晨光、琥珀和墨夜另有正文样例。Windows x64 发行构建已对比 1.0.5 与 `89c5303` 打开 Markdown、JavaScript 及本地 HTML 的可读时间和进程树内存。两组构建的样本与测量方法见[发行构建性能报告](../benchmarks/README.md)。

专用视图使用真实 Windows 子窗口。将原始 NSIS 候选解出后，以安装后的名称启动，已验证同目录画板宿主保存矩形以及 HTML 读取同级中文图片。另用隔离 NSIS 模板从 1.0.5 覆盖升级并自动启动 CPUI，恢复两个标签及原 NB 正文。真实安装环境和线上更新链路的待验项见[设置与更新](settings-and-updates.md#cpui-桌面端)。

1. 已用隔离会话验证长源码末尾编辑、保存及光标恢复。整页网页粘贴已在 NB 和 MD 中重放来自 Edge DOM 的 3,000 行样本，结构与顺序经序列化后核对。
2. 已验证异常退出后的文本和未命名草稿恢复，以及带未保存内容的 PDF、HTML、Markdown、NB、Word、LaTeX 实际产物。前台中文候选输入、实体出纸、复杂图表和旧文件交互按[功能对照](cpui-parity.md)中的剩余范围补验。
3. 整合后的候选版按稳定版逐项验收快捷键、焦点、拖放、剪贴、保存、恢复和导出。发布图使用与待发布安装包对应的候选版本，沿用同机发行构建测量方式。

## Mermaid 兼容基线

NoteBoard 的锁文件解析到 Mermaid **11.16.1**。以这个版本实际加载的图种、别名和配置作为基线，依赖升级时更新清单。流程图的多个渲染后端、C4 的多种入口和诊断图应分别标明，避免重复计算或漏测语法入口。[上游注册表](https://github.com/mermaid-js/mermaid/blob/mermaid%4011.16.1/packages/mermaid/src/diagram-api/diagram-orchestration.ts)

本机初始化锁定包后调用 `getRegisteredDiagramsMetadata()`，得到 40 个 ID。去掉错误处理项 `error` 和 `---`，其余 38 个注册项如下，含版本信息项 `info`。这是注册表的计数，渲染后端、语法变体和图种并非一一对应。

| 分组 | 实际注册 ID |
| --- | --- |
| 流程与系统建模 | `flowchart`、`flowchart-v2`、`flowchart-elk`、`swimlane`、`sequence`、`class`、`classDiagram`、`state`、`stateDiagram`、`er`、`requirement`、`architecture`、`c4`、`block`、`eventmodeling` |
| 工作与时间 | `gantt`、`gitGraph`、`journey`、`kanban`、`timeline`、`wardley`、`cynefin` |
| 数据与结构 | `pie`、`quadrantChart`、`sankey`、`packet`、`xychart`、`radar`、`treemap`、`mindmap`、`treeView`、`ishikawa`、`venn` |
| 文法与信息 | `railroad`、`railroadEbnf`、`railroadAbnf`、`railroadPeg`、`info` |

注册 ID 与笔记中的首行写法有区别。例如 `swimlane-beta` 对应 `swimlane`；C4Context、C4Container、C4Component、C4Dynamic 和 C4Deployment 都对应 `c4`，验收时分别取样。

原生 Rust 渲染器锁定 Merman 0.8.0-alpha.5。38 个注册 ID 各有基础样例，断言识别到的 ID 以及 SVG 栅格化后的可见像素。RaTeX 另以 NoteBoard 公式语料验证 115 个已支持公式和 227 组行内或块级组合。Windows CPUI 的三主题桌面抽样使用中文流程图和 TeX 样例。版本、测试命令和渲染边界见[原生预览渲染](../../native/crates/render/README.md)。

以稳定版实际输出比较复杂嵌套、长中文标签、节点连线、透明背景、主题与局部样式，检查文字边界、箭头、错误提示，以及源码修改后的重绘。逐项核对复制、导出、首次绘制耗时、内存和安装包增量。独立图表文件包含新建、源码/预览切换、模板、保存和重开，另按[桌面功能对照](cpui-parity.md#文件入口与行为)验收。
