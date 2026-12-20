# 原生文档模型

Markdown 与 NoteBoard v1 共用一个 UTF-8 正文缓冲区。桌面端通过 `Document::open` 读取磁盘正文，通过 `Document::empty` 新建。扩展名的识别和磁盘提交由调用方负责。

## 编辑与视图

- `source` 返回作者源码。MD 保留输入字节；NB 从帧生成可编辑投影，已有 `authoring.source` 通过语义对照后优先恢复。
- `replace` 使用 UTF-8 字节范围，记录被删与插入的文本，撤销、重做和已保存的版本共用这条历史。底层连续字符串在中间插入时可能移动后缀。按键不解析 Markdown、复制整篇历史或编码 NB。
- 已有 Rope 与原生输入法历史的编辑器在预览或保存时调用 `sync_source`。这个屏障只应用首尾对照后的改动，并使模型自己的旧撤销记录失效。已拥有历史的编辑器自行判断撤销回保存点。
- `blocks` 返回独立的显示块；`block_slice` 缓存并借用当前版本的语义树。每块含原生节点、可读正文和作者源码范围；`block_at`、`anchor_at`、`resolve_anchor` 使用同一套字节坐标。块内锚点属于当前版本。源码分隔空行可用原光标偏移定位。
- 可视操作只改目标节点，并以重读验证后等价的源码替换该块。Windows 原生 NB 源码以 `::: preserved id=…` 表示暂时无法用作者语法表达的记录。原生磁盘帧和恢复草稿保留完整记录，旧 `::: native version=1` 继续可读。
- `semantic_anchor_at` 与 `source_byte_at` 在源位置和语义节点之间换算。锚点记录顶层块序号、从该块沿 `content` 下行的路径及叶子内容内的 UTF-8 字节。重复文本、JSON Unicode 转义与代理对、表格单元格、声明式命令和说明正文按各自的语法范围定位。标记本身映射到邻近内容边界。新版本中结构有变化时，应从编辑器已变换的源码选区重新求锚点。
- `replace_rich_selection` 和 `replace_rich_selection_with_nodes` 接受当前版本的可视选区。替换按行或块插入，保留选区外的行内标记，并返回提交后的语义光标。在行内公式两侧输入正文时，保留原公式的 `\(...\)` 或 `$...$` 分隔符。`rich_selection_text` 按块读取所选可见文本。跨单元格文字替换保留行和格的结构。
- `edit_table` 按可视网格坐标插删行列、合并矩形区域和拆分单元格。操作在写入前校验结构，共用正文的单步撤销和重做。原行列跨度、列宽和合并单元格的正文随结构变换。持有输入法历史的视图可通过 `take_latest_edit` 接收本次已经验证的源码补丁。
- 工具栏对光标所在项或选区覆盖的条目切换无序、有序和待办，保留相邻项和子列表。标题、段落和不同列表可混选。再次点同一类型可取消列表。前一块为同级有序列表时，新加入的有序项沿用它的编号和样式。列表内的真实标题沿用旧版要求的空首段，`list_item_body_start` 返回首个可见块的下标。
- `break_rich_selection` 区分 Enter 拆项、空项退出和 Shift+Enter 项内换行，普通粘贴仍使用原有的文本替换接口。`recognizes_list_input`、`complete_rich_list_marker` 仅用于键盘输入，自动转换和原始字面文字各有一条历史。`join_previous_list` 用于退出标记后再次向前合并。操作细节见[列表编号](../../../docs/architecture/list-numbering.md)。
- `numbering_context` 以语义光标定位有序列表项，提供起点、上一项和续编预览。`edit_numbering` 单步更新目标项或接续组，支持切换、继续、从指定数字重起和九种编号样式。光标修改样式时涵盖同父容器的接续组，文字选区只处理相交的条目，嵌套接续组独立。含额外编号属性的列表沿用现行声明式 Markdown 的原生保留块语法。

NB 磁盘投影和可视化编辑按文档格式选择生成器。`markdown::project_native` 将图片、组合、表格、布局和说明转成可读正文，并使用同一语法重读后核对。普通 Markdown 文件及便携导出继续使用原先的生成器。欢迎文档在 `tests/welcome_authoring.rs` 中核对原始字节、保留块数量、改表格和图注后的重开结果。语法及样例如[声明式编写](../../../docs/architecture/declarative-authoring.md)所示。

## 文件兼容性

`try_serialize` 负责保存前物化，失败时返回诊断。确认磁盘写入成功后再调用 `mark_saved`。损坏的原始文件仍可打开、查看与无修改往返；修改了保留块中的 JSON 后，必须恢复有效语法才能写回 NB。

未改变的 NB 文件逐字节往返。改动时复用未改块及可定位的容器子帧，保留元数据、原始记录拼写、混合行尾和损坏的行；新增帧采用文档头的行尾。现有复杂 NB 节点仍携带属性、子项与标记。读取和保存屏障允许顺序扫描全文。

显示模型覆盖 CommonMark 段落、标题、引用、强调、链接、代码、GFM 表格、任务清单、块和行内公式、Mermaid/PlantUML/Infographic 源码、图片，以及声明式折叠、提示、带图注的单图、宫格、轮播、带表注或列宽的表格。其他声明式块可以用 `authoringRaw` 保留。此层只提供语义与引用，不解析相对文件路径或执行图表渲染。

声明式行内语法支持 `\b`、`\i`、`\s`、`\u` 及其长名、`\blur`、`\color`、`\bg`、`\native[version=1]`、直接说明与共享说明引用。嵌套命令、Markdown 强调、代码、TeX 与转义分隔符按各自语法解析；无法解析的命令保留原文。直接说明、`::: annotation` 定义及 `::: explain` 块更新 v1 的 `annotationStore`、引用标记与 `annotationId`，命名定义和既有说明 ID 优先保留。编码前会核对引用对应的帧语义。

## 验证

从仓库根运行 `cargo test --manifest-path native/Cargo.toml -p noteboard-document`。已安装原 Web 项目的 Node 依赖时，运行 `node native/crates/document/tests/check-legacy.mjs`，将 Rust 实际编辑保存的示例送入现有 TypeScript 帧解码器与 TipTap schema，检查诊断、内容与再次序列化。
