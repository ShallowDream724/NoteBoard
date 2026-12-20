---
name: noteboard-authoring
description: Generate, read, or edit NoteBoard documents using Markdown, declarative authoring syntax, or the NB v1 file format. Use when preparing content for the source editor or working directly with .nb and .nbdoc files.
---

# NoteBoard 编写

根据交付方式选择格式，编辑已有文件时保留原格式。

- **交付可粘贴的正文或 `.md` 文件**。优先写 Markdown。面向通用阅读器时保留标准写法，目标为 NoteBoard 且需要合并表格、图片布局或补充说明时再用下文的扩展。要在应用内生成 NB，创建 NB 文档，用 Ctrl+/ 进入源码模式并粘贴正文，再切回预览并保存。
- **直接读写 `.nb` 或 `.nbdoc` 文件**。按下文的 [NB v1 文件格式](#nb-v1-文件格式) 解析或输出磁盘记录。交付可直接打开的文件时，从 `#!noteboard 1` 开始写入完整记录。

交付正文或文件时，直接输出目标内容，外面无需额外包一层代码围栏。

## 声明式正文

用普通 Markdown 写标题、段落、列表、任务列表、链接、图片、表格、引用和代码。行内和独立公式可分别用 `$…$` 和 `$$…$$`。图表按需用 `mermaid`、`plantuml`、`infographic` 代码围栏。需要布局、精确样式或补充说明时再使用扩展。

扩展语法的参数用 `[]`，内容用 `{}`；块使用独立行的 `:::` 围栏。不要生成任意 HTML、CSS、脚本或未列出的命令。未知、错误或未闭合的扩展保留原文，不应依赖错误写法产生效果。

## 行内语法

命令名与第一个括号相邻；无参数时省略 `[]`。内容组必须在同一段落内闭合，不能包含空白行或块。组内可用 Markdown 行内内容和嵌套显示效果；不要让强调或链接从组外跨进组内配对。

| 写法 | 效果 |
| --- | --- |
| `\b{内容}`、`\i{内容}`、`\s{内容}` | 加粗、斜体、删除线的精确边界 |
| `\u{内容}` | 下划线 |
| `\blur{内容}` | 模糊隐藏 |
| `\color[#2563eb]{内容}` | 文字颜色 |
| `\bg[rgb(254, 240, 138)]{内容}` | 文字底色 |
| `\note{锚点}{短说明}` | 附在文字上的短说明 |
| `\note[ref=term]{锚点}` | 引用命名说明 |

普通粗体用 `**内容**`。粗体以标点结尾又紧接汉字时，写成 `\b{添加与整理：}空行` 可明确结束位置。下划线用 `\u{内容}`。普通加号直接写，如 `C++`、`Ctrl+S` 和 `a+b`。行首的 `+ ` 会开启列表，需要保留字面加号时写 `\+ `。

颜色接受 HEX `#RGB`、`#RRGGBB`、`#RGBA`、`#RRGGBBAA`（透明度在最后），以及 `rgb(37, 99, 235)`、`rgba(37, 99, 235, 0.5)`。RGB 使用三个 0–255 整数，透明度 0–1。可用常见色名 black、white、gray、grey、red、green、blue、yellow、orange、purple、teal；生成时优先 HEX 或 RGB。

不同效果可以嵌套：`\blur{\bg[#fef08a]{\color[#9a3412]{答案}}}`。相同效果的内层覆盖外层，内容组结束后恢复外层。代码、数学和链接地址内不执行命令。字面反斜杠命令写成 `\\blur{答案}`；内容中的字面花括号保持配平，孤立括号写 `\{` 或 `\}`。

## 块与参数

起始行写 `::: 名称 参数`，正文后用独立一行 `:::` 关闭。参数按空格分开；带空格的标题用 ASCII 双引号。生成时写 `name=value`，不要把分号当分隔符。同层可以嵌套，含内层块时建议外层用四个冒号并用相同长度结束。

| 块 | 参数及含义 |
| --- | --- |
| `pic` | `grid=行*列`、`align=left/center/right`、`width=50%`；省略 grid 为单图 |
| `slide` | `align`、`width`、`print-cols=2`；按顺序轮播，静态展开默认两列 |
| `table` | `size=行*列`、`align`、`widths=[130,160]`；首行表头计入行数 |
| `fold` | `title="推导过程"` 必填非空，`open=true` 可选，默认收起 |
| `note`、`tip`、`important`、`warning`、`caution` | `title`、`icon`、`bg`、`border`；省略标题用默认标题，`title=""` 隐藏标题 |
| `left`、`center`、`right` | 设置对齐。跨版本编写时每块包一个段落、标题或独立公式 |
| `bg` | `bg=#eff6ff`，设置块底色。跨版本编写时每块包一个段落、标题或独立公式 |
| `annotation` | `id=term`，文档顶层的命名说明定义 |
| `explain` | 可选 `ref=term`，给紧邻前一个完整块附说明 |

常用短写有 `::: pic 2*3 center 50%`、`::: fold "推导过程" open`、`::: annotation term`、`::: bg #eff6ff`。尺寸按行数乘列数写。对齐值 `l`、`m`、`r` 分别等价于 `left`、`center`、`right`。同一字段只写一次。图片宽度大于 0 且不超过 100%。表格的 widths 按列给出正数像素宽度。

图片、宫格、轮播的 align 移动整个对象；table 的 align 移动整张表，单元格文字对齐仍由 Markdown 表格分隔行控制。不要生成任意 CSS 字段、表达式、变量或循环。

```noteboard
:::: fold "学习要点" open
::: tip "先记住这个" bg=#f0fdf4 border=#bbf7d0
普通 **Markdown** 与 \color[rgb(37, 99, 235)]{彩色文字} 可以并用。
:::

::: right
这一段靠右。
:::
::::

::: table center widths=[130,160]
| 项目 | 结论 |
| :--- | ---: |
| 速度 | 42 |

测量结果。
:::
```

## Windows 原生版的扩展写法

以下写法可用于 Windows 原生版的 MD 和 NB 源码。普通表格用 Markdown 管道表，已有表体时可省略尺寸。需要空表时写 `::: table 2*3` 再另起一行写 `:::`。列宽中用 `auto` 表示自动宽度，例如 `widths=[130,auto]`。表注放在表体后，空一行再写。

### 高亮与分段

MD 和 NB 都用 `==重点==` 表示黄色高亮。连续的黄色文字共用一对标记。需要其他颜色时在 NB 用 `\bg[#dceee1]{文字}`。段落间留一空行，分隔线单独写 `---`、`***` 或 `___`，上下各留一空行，以免前一行变成标题。MD 用空行分段。不要向正文插入 `@block`、`::: native` 或 JSON 来表示空段落。

### 多级表头与合并单元格

给 `::: table` 加 `layout=grid`，每行写一排单元格，省略 Markdown 表头分隔线。先数最底层的列数，每列给一个宽度。用 `head-rows` 指定表头行数，默认一行，取消表头用 `header=false`。用 `cell-align=center` 统一居中。

```noteboard-windows
::: table center layout=grid head-rows=3 cell-align=center widths=[84,84,72,72,72,72,88]
| {rowspan=3 valign=middle} 区域 | {rowspan=3 valign=middle} 站点 | {colspan=4} 观测时段 | {rowspan=3 valign=middle} 总计 |
| {colspan=2} 上午 | {colspan=2} 下午 |
| 成鸟 | 幼鸟 | 成鸟 | 幼鸟 |
| {rowspan=2 valign=middle} 河口 | 浅滩 | 12 | 3 | 16 | 4 | {bg=#dceee1} **35** |
| 沙洲 | 8 | 2 | 9 | 3 | 22 |
| {colspan=2} **合计** | 20 | 5 | 25 | 7 | **57** |

表 1　各站点观测记录（模拟数据，单位为只次）。
:::
```

合并格只写左上角。逐行检查，前面各行的跨行占位数加本行各格的 `colspan` 之和应等于总列数，普通格算一列。上例第二行已占三列，只需再写两个各占两列的格。真正的空格写 `|  |`，整行都被上方覆盖时写 `||`。

行首可写 `{height=48}`，格首可组合 `{colspan=2 rowspan=2 bg=#eff6ff align=right valign=bottom header=true}`，再留一个空格写内容。字面 `|` 写 `\|`，格首的字面 `{` 写 `\{`。一格需要多段或列表时，使用独立闭合的 `::: row` 和 `::: cell`，并在各自的开头围栏后写参数。

### 其他原生写法

连续行内代码后紧接正文时，可写 `\code{甲}\code{乙}正文` 来明确每段的边界。原生 NB 源码里已有的 `::: preserved id=…` 块引用当前文档内的完整保留记录，编辑其他内容时原样保留。

用 `::: blur` 包住一个完整块可模糊该块。对齐块可用 `indent=0` 至 `indent=8` 设置段落或标题的缩进，例如 `::: right indent=1`。NB 源码需要明确保留空段落时写空的 `::: blank` 块。单图块可加 `caption-style=figure` 使用题注样式。

## 图片布局

单图块放一张标准 Markdown 图片，之后空一行再写一段图注。宫格和轮播用顶层列表项表示图片项，单项图注用两个空格缩进；Windows 原生版支持在列表后隔一个空行写整组图注。单独的 `-` 表示空位。宫格按源码顺序逐行从左到右排列，空余位置自动补齐。宫格最多 32 列、1024 格，轮播的 `print-cols` 为 1–32。

```noteboard
::: pic center 50%
![暮色](images/evening.png)

傍晚的天空。
:::

::: pic 2*2 center
- ![春](images/spring.png)
  春季记录。
-
- ![秋](images/autumn.png)
  秋季记录。
- ![冬](images/winter.png)
:::

::: slide right print-cols=2
- ![第一步](images/step-1.png)
  准备材料。
- ![第二步](images/step-2.png)
  开始操作。
:::
```

只使用用户提供或真实可用的图片路径与 HTTP(S) URL。相对路径以文档所在目录为基准，移动或交付文档时连同依赖图片一起处理。图片按正文指定的次序排列，留空位时可以只写 `-`。

## 说明与引用

短说明用 `\note{词}{解释}`。给一张图或一张表加说明时，在它后面写 `::: explain` 块，直接写解释。多处共用时用 `::: annotation term` 定义，可放在文首、引用附近或文末，保持在文档顶层。名称为 1–128 个 ASCII 字母、数字、下划线或连字符，整篇唯一，区分大小写。定义在阅读时隐藏。

note 锚点只能含文字、公式和显示效果；不要把链接、图片或另一个 note 放入锚点，也不要把 note 放入链接。说明正文可有普通链接，但不能再创建说明或 annotation。需要链接和说明时并列放置两个入口。

把 `::: explain` 写在文档顶层，紧跟目标块，允许隔空行。每个目标只附一份 explain。直接写说明正文，或写 `::: explain ref=term` 并留空块体。

```noteboard
这里的\note{梯度}{函数在当前位置变化最快的方向。}是短说明。

参见\note[ref=method]{实验方法}，另一处也可引用\note[ref=method]{同一方法}。

::: annotation method
先记录环境，再测量结果。

- 固定输入规模。
- 记录耗时与误差。
:::

::: warning "温度偏高"
本次读数需要复测。
:::
::: explain
传感器尚未达到稳定温度，等待后重新测量。
:::

这一段也附有共享说明。
::: explain ref=method
:::
```

编辑源码时，复制定义需分配新名称并同步修改副本引用；仅复制引用可继续共享原定义。不要产生重名定义、缺失引用或递归说明。

## NB v1 文件格式

`.nb` 和 `.nbdoc` 使用相同的 UTF-8 文本格式。第一行是 `#!noteboard 1`。每个顶层块使用 `@block ` 加一个 JSON 对象；可分行或分项的大块用 `@block` 声明容器，再写 `@child` 记录。每条记录独占一个物理行；正文中的换行、双引号和反斜杠分别用 JSON 的 `\n`、`\"` 和 `\\` 表示。空白行可用于分隔记录。

下面是一份可直接保存并打开的完整 NB 文件。

```nb
#!noteboard 1
@block {"type":"heading","attrs":{"level":1},"content":[{"type":"text","text":"观察记录"}]}
@block {"type":"paragraph","content":[{"type":"text","text":"复测","marks":[{"type":"bold"}]},{"type":"text","text":"结果如下。"}]}
@block {"type":"table","attrs":{"tableAlign":"center"}}
@child {"type":"tableRow","content":[{"type":"tableHeader","content":[{"type":"paragraph","content":[{"type":"text","text":"项目"}]}]}]}
@child {"type":"tableRow","content":[{"type":"tableCell","content":[{"type":"paragraph","content":[{"type":"text","text":"温度"}]}]}]}
```

- 节点用 `type` 指定类型、`attrs` 放属性、`content` 放子节点；文本节点用 `text` 和可选的 `marks`。`marks` 由 `{"type":"bold"}` 或 `{"type":"link","attrs":{"href":"https://example.com"}}` 这样的对象组成。`text` 是实际文字，格式用节点和标记表达。空段落写 `@block {"type":"paragraph"}`。
- 顶层可分片容器的 `@block` 只写类型和需要的属性，子项依顺序紧随其后。表格 `table` 接 `tableRow`，`bulletList`/`orderedList` 接 `listItem`，`taskList` 接 `taskItem`，`imageCollection` 接 `imageSlot`，`annotationStore` 接 `annotationBody`。表格行内的 `tableHeader`/`tableCell`、列表项内的段落等仍放在该子项的 `content`，与同一子项一起写在一行。
- 常用节点包括 `heading`（`level` 为 1–6）、`paragraph`、`blockquote`、`horizontalRule`、`image`（`attrs.src`、`alt`）、`mathInline` / `mathBlock`（`attrs.latex`）、`codeBlock`（可选 `attrs.language`，代码放文本节点）和 `disclosure`（`attrs.title` 及可选 `open`）。常用文字标记有 `bold`、`italic`、`strike`、`underline`、`code`、`link`、`conceal`、`textColor`、`highlight`。`textColor` 和 `highlight` 的 `attrs.color` 用六位或八位 HEX。
- 补充说明集中存入一个顶层 `annotationStore`，每条 `annotationBody` 用 `attrs.id` 标识并在 `content` 放说明正文。文字锚点用 `annotationReference` 标记，`attrs.id` 指向正文。块说明用目标块的 `attrs.annotationId`。同一个 ID 可被多处引用，每个引用都应能找到唯一的定义。
- 可选的 `@meta ` 加 JSON 对象放在文档头之后、首个正文块之前，元数据各字段的值均为 JSON 对象。独立新文件可以省略它。读取正文以块记录为准，`authoring` 是应用维护的源码快照。直接编辑已有文件时只改必须变动的记录，保留元数据、未知字段和未知记录，保持图片路径及补充说明引用有效。遇到损坏记录时可从下一条 `@block` 继续读取，保留损坏记录供修复。通过 NoteBoard 保存有 Markdown 关联的 NB，可同步更新关联文件。

## 输出检查

声明式正文应检查括号、块围栏、图片路径和说明引用。编辑已有源码时，原样保留无法用公开语法表达的 `::: native version=1` 块和 `\native[version=1]{…}` 片段。直接交付 NB 文件时，检查文件头、每行 JSON、容器与子项类型和顺序，再用 NoteBoard 打开验证内容。

本指南的扩展是 NoteBoard 语法；通用 Markdown 阅读器不保证呈现布局、颜色和说明。保存源码与导出通用 Markdown 分开处理，导出时可能降级扩展效果。
