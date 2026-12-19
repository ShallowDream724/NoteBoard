# NoteBoard 原生预览渲染

本 crate 负责 Mermaid 和 TeX 预览。Rust 渲染器输出 SVG 和直通 alpha 的 sRGB RGBA 像素。桌面调用方在后台执行排版，以选中的浅色、琥珀或深色主题为每次请求提供默认配色，并把像素交给 CPUI。

## Mermaid 标签与手绘样式

普通图表按正文西文、正文中文、界面西文、界面中文的顺序选字，最后回退到 Segoe UI、Microsoft YaHei 和 sans-serif。原生端使用系统字体库，网页端通过 `--mermaid-font-family` 向预览和导出传递同一顺序。网页预览和单图导出缓存随字体设置变化而失效。

原生端为简单的中西文标签逐段选字。每个 `<text>` 内的文本沿用最近的 `<text>` 或 `<tspan>` 声明的字体列表。遇到组合标记、复杂文字、CDATA、指定排版长度或对节点数敏感的空格时，保留整段 SVG，交给 usvg 排版。超过 1,024 个字符、48 个字体分段或 32 KiB 的标签也走这条路径。每个 SVG 的改写增量上限为 1 MiB。

手绘样式读取 YAML 的 `config.look` 和 `init`、`initialize` 指令的顶层 `look`，后面的指令可覆盖前面的设置。手绘图使用加深的排线颜色、手写字体和固定种子。两端共用[样式识别用例](../../../test/diagram-preview/mermaidLookCases.json)。

## 验证范围

- Mermaid 路径锁定 Merman 0.8.0-alpha.5，对应现版 Mermaid 11.16.1。测试覆盖原版 38 个非错误注册 ID，每个 ID 检查识别结果并验证 SVG 可栅格化出可见像素。不同布局入口、四种 railroad 语法及 swimlane 各有独立样例。此覆盖以每种入口的基础样例为单位，语法分支、浏览器交互、字体与像素逐项等价仍需分别验证。[Merman 0.8.0-alpha.5](https://github.com/Latias94/merman/releases/tag/v0.8.0-alpha.5) · [Mermaid 11.16.1 注册逻辑](https://github.com/mermaid-js/mermaid/blob/v11.16.1/packages/mermaid/src/diagram-api/diagram-orchestration.ts)
- TeX 路径由 RaTeX 0.1.16 解析并排版，内嵌 KaTeX 字体轮廓，保留显式公式颜色。测试直接读取 [NoteBoard 学术公式语料](../../../test/fixtures/math/academic-math.json)，覆盖标记为已支持的 115 个公式和 227 组行内或块级组合，包括标签、化学式、单位和中文。该语料检查能生成可见像素，跨平台字体和完整 KaTeX 语法仍需分别验证。[RaTeX 0.1.16](https://github.com/erweixin/RaTeX/releases/tag/v0.1.16)
- 调用方可以为请求提供取消谓词。取消在解析、排版、SVG 生成与栅格化之间生效。SVG 上限 8 MiB，预览上限每边 4096 像素、总面积 8 Mi 像素。渲染器重用主题配置和系统字体索引。桌面缓存负责按文档内容去重和回收预览。

在仓库根目录运行验证。

```sh
cargo test --manifest-path native/Cargo.toml --locked -p noteboard-render -- --nocapture
```

## 上游许可与依赖清单

- Merman facade、解析和渲染 crates 为 MIT 或 Apache-2.0。布局依赖包括 Dagre 的 `dugong` 和 `dugong-graphlib`、Cytoscape 的 `manatee`、ELK 适配器 `merman-layout-elk`。这些 crate 固定至同一 0.8.0-alpha.5 发布。[Merman MIT](https://github.com/Latias94/merman/blob/fb1dd48e4612e20c47673c0268f88aab02afd26c/LICENSE-MIT) · [Merman Apache-2.0](https://github.com/Latias94/merman/blob/fb1dd48e4612e20c47673c0268f88aab02afd26c/LICENSE-APACHE)
- `merman-elk-layered` 是 EPL-2.0 的 Eclipse ELK Rust 源码移植。上游列明移植源与分发材料。[ELK 源码及出处](https://github.com/Latias94/merman/tree/fb1dd48e4612e20c47673c0268f88aab02afd26c/crates/merman-elk-layered) · [EPL-2.0.txt](https://github.com/Latias94/merman/blob/fb1dd48e4612e20c47673c0268f88aab02afd26c/crates/merman-elk-layered/LICENSES/EPL-2.0.txt) · [Merman 分发说明](https://github.com/Latias94/merman/blob/main/docs/releasing/CLI.md)
- RaTeX 代码为 MIT。随 `ratex-katex-fonts` 打包的 KaTeX 字体为 OFL-1.1，crate 包内带 `fonts/OFL.txt` 和 `fonts/FONT_NOTICE.txt`。[RaTeX MIT](https://github.com/erweixin/RaTeX/blob/9085bdd60c67d5fa1efeb1f46e9b3dcebebf7e54/LICENSE) · [字体声明](https://github.com/erweixin/RaTeX/tree/9085bdd60c67d5fa1efeb1f46e9b3dcebebf7e54/crates/ratex-katex-fonts/fonts)
- resvg 和 usvg 为 MIT 或 Apache-2.0。[resvg MIT](https://github.com/linebender/resvg/blob/3a0fdba53ccf2d346b54cc53ba7adf0ee60d0707/LICENSE-MIT) · [resvg Apache-2.0](https://github.com/linebender/resvg/blob/3a0fdba53ccf2d346b54cc53ba7adf0ee60d0707/LICENSE-APACHE)

在仓库根目录按目标平台生成实际启用的运行时依赖树，并保存 Cargo 的许可与源码元数据。

```sh
cargo tree --manifest-path native/Cargo.toml --locked -p noteboard-render --target x86_64-pc-windows-msvc -e normal > native/target/noteboard-render-dependencies.txt
cargo metadata --manifest-path native/Cargo.toml --locked --format-version 1 --filter-platform x86_64-pc-windows-msvc > native/target/noteboard-render-cargo-metadata.json
```
