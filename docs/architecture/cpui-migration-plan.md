# CPUI 迁移规划

2026-12-02。迁移目标是以 CPUI 承载 NoteBoard 的桌面界面。普通 NB 和 Markdown 的阅读与编辑，包括首次遇到尚无缓存的 Mermaid 图，目标为全程原生。独立画板、HTML 预览和打印允许按需启动 WebView。完整功能、三个主题及旧文件兼容按[正式版验收条件](cpui-windows-probe.md#下一版的发布条件)执行。

## 应用与参考项目

在 NoteBoard 内保留文档身份、NB 与 Markdown 文件契约、工作区行为以及保存与恢复语义。Winc 是可见区布局、长文件读取与键鼠交互的参考项目。实现以 NoteBoard 和 CPUI 为基础，独立选择适合各项能力的库。[Winc 模块清单](https://github.com/DEEIX-AI/Winc/blob/31c1ca496bdf4966210d62f3d6d13f54f173fa59/Cargo.toml)

## 使用过程中哪些操作需要浏览器

| 用户操作 | 建议的实现与启动时机 |
| --- | --- |
| 启动、浏览目录、恢复后台标签、打开源码 | 原生工作区与文本编辑器。后台标签先恢复身份及阅读位置，等用户打开特定内容时再加载对应引擎。 |
| 阅读、编写 NB / MD，编辑表格、注释、书签和醒目块，在源码和可视化间切换 | 一套原生结构编辑器负责输入法、选区、剪贴、撤销和保存。两种视图共享文档与位置映射。粘贴网页解析剪贴板里的 HTML 和文本，常规富文本粘贴无需显示网页。 |
| 给图片写图注，操作宫格或轮播 | 按图片资源和布局信息原生绘制。保留拖动排序、缩放、图注编辑及轮播放入打印页后的列数。切换幻灯片属于阅读状态。 |
| 编辑公式或 Mermaid，复制图表 | 源码一直可编辑。原生排版或渲染器返回带尺寸的图形；源码、主题或可用宽度改变后更新结果。对照现版验收三主题、深色箭头、全屏、复制 SVG/PNG 和导出配色。[现版图表行为](../diagram-runtime-loading.md) |
| 阅读信息图、PlantUML，或从网页粘贴图文 | 信息图复用既有语法与模板，在原生视图排版。PlantUML 维持缓存及用户启用在线预览的语义，网络响应中的 SVG 经原生图形层显示。剪贴板导入解析 HTML、图片和表格并转成文档节点。这些操作都纳入普通笔记零 WebView 的验收。 |
| 看 HTML 源码或进入应用内网页预览 | 源码由文本编辑器承担。HTML 文件当前默认打开预览，因此直接打开这样的文件就可能启动 WebView；保留相对资源、未保存修改预览、普通 HTML 的禁脚本策略和系统浏览器入口。[HTML 行为](html-source.md) |
| 使用 Draw.io 或 Excalidraw | 允许在独立画板标签使用 WebView，接入全局快捷键、保存和关闭流程。Draw.io 在线编辑沿用用户启用后加载 diagrams.net 的行为；Excalidraw 沿用本地、可离线的引擎。 |
| 浏览 PDF、Office、CSV，使用思维导图或多维表格 | 优先评估专用文档引擎、原生树形视图和虚拟表格。PDF 要验连续滚动、选字、缩放与阅读位置；多维表格要验看板与甘特图。Office 文件按现版实际支持范围比较。 |
| 打印或导出笔记 | 从完整文档快照输出。打印与打印预览允许按需调用 WebView，分别验证中文断行、宽表、矢量图与可选文字。保存 NB、写出 Markdown 等序列化操作直接使用文档模型。 |

允许使用 WebView 的场景在同一环境按需创建内容视图。切到别的标签时保留有编辑状态的视图，最后一个依赖它的标签与输出任务关闭后释放本应用持有的运行时资源。普通正文统一持有光标与撤销。验收分别覆盖全新进程与已有活动画板两种情况：在干净会话打开含图笔记时，WebView 创建数为零；画板已打开时，读取或修改笔记不申请浏览器渲染任务。

## 实施与发布

原生 Windows 入口在 `native/crates/desktop`。仓库根目录执行 `npm run build:native -- --debug` 生成可联测的原生主程序、网页专用程序及 PDFium。`npm run build:native -- --bundle` 生成 NSIS 安装包。安装包保留 `noteboard.exe` 作为系统文件关联的目标，按需启动同目录 `noteboard-web.exe`。开发目录里的两个对应文件分别叫 `noteboard-cpui.exe` 和 `noteboard.exe`。候选安装包与原有桌面的构建目录分开。

普通 NB、Markdown 和图片使用原生视图。用独立 Windows 桌面、空配置和 200% 显示缩放实测，一份同时包含中文流程图、行内根式及块级积分的 NB 确实画出了三项内容。从启动起采样八秒，进程树中只出现调试控制台宿主。该次调试构建首次可见窗口耗时 346 ms，八秒时主进程工作集 68.1 MiB、私有提交 18.5 MiB。工作集和私有提交采用不同计量口径；正式发布比较需在相同工作负载下重测完整发行构建。

专用视图使用真实 Windows 子窗口。独立桌面也测过从 NSIS 中解出的应用：以安装后的名称启动原生主程序，成功加载同目录画板宿主并保存矩形，HTML 同级中文图片可见。对一份含未保存内容的笔记，PDF、HTML、Markdown、NB、Word 和 LaTeX 六种产物均已实际读回。普通笔记保持原生渲染。大 PDF 阅读、长源码、异常退出恢复及其他逐项结果见[桌面功能对照](cpui-parity.md)。

1. 以当前稳定版建立对照工作区，覆盖 1.0.4 旧 NB、原样保存的 MD、真实网页粘贴、复杂 Mermaid、公式与轮播、HTML 相对图片、画板以及打印输出。分别记录应用冷启动、恢复到可输入和打开首个网页后的进程树成本。
2. 在内部开发版验证两条完整流程：工作区打开、搜索、编辑与保存长源码；在含表格、图表和轮播的 NB 中用中文写作，切源码、撤销、保存、重开及打印。两条都与稳定版比较，为替换工作提供依据。
3. 接入其余编辑器和文件能力，在整合后的候选版复核快捷键、焦点、拖放、剪贴、保存、恢复和导出。正式发布统一按全功能验收；发布图使用完整候选版与上版的同机实测。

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

第一候选为原生 Rust 渲染库 Merman。其上游发布记录有针对 Mermaid 11.16.1 的解析、布局与 SVG 覆盖，按其项目口径为 35 个家族。采用稳定版进行选型对照，原生渲染、字体测量和 SVG 显示都需在 Windows 的 CPUI 宿主中验证。Winc 的实现可参考，但它只解析九类图，且忽略样式设置，不能直接代替 NoteBoard 的兼容基线。[Merman 发布记录](https://github.com/Latias94/merman/blob/v0.11.0/CHANGELOG.md#L640-L668) · [Winc 实现](https://github.com/DEEIX-AI/Winc/blob/31c1ca496bdf4966210d62f3d6d13f54f173fa59/crates/winc-preview/src/markdown/mermaid.rs#L1-L6)

用稳定版的实际图表输出建立参照：每种图覆盖语法入口与一份有效样例，对复杂图另测嵌套、长中文标签、节点连线、透明背景、主题和局部样式。核对图形内容、文字边界、箭头与标签，以及复制、导出、错误提示和修改后重绘。对照同时记录首次绘制耗时、内存和安装包增量。官方 JS 渲染器可用于开发阶段生成对照图；正式版本中，普通笔记的渲染差异在原生实现补齐后再发布。
