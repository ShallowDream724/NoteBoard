//! Slash commands, shared with the empty-block and insertion menus.
use super::{Command, InsertKind};
use crate::glyphs::Glyph;
use noteboard_document::{CalloutKind, ContainerKind, Document, Format, RichFormat};
use serde_json::json;
use std::sync::LazyLock;

#[derive(Clone)]
pub struct Item {
    pub label: String,
    pub group: &'static str,
    pub aliases: String,
    pub hint: String,
    pub description: String,
    pub command: Command,
    pub icon: Glyph,
}

fn item(
    group: &'static str,
    label: &str,
    hint: &str,
    aliases: &str,
    description: &str,
    icon: Glyph,
    command: Command,
) -> Item {
    Item {
        group,
        label: label.into(),
        hint: format!("/{hint}"),
        aliases: format!("{hint} {aliases}"),
        description: description.into(),
        icon,
        command,
    }
}

pub fn items() -> &'static [Item] {
    static ITEMS: LazyLock<Vec<Item>> = LazyLock::new(build);
    &ITEMS
}

pub fn empty_block_menu(ui: &mut cpui::Ui<'_>) -> Option<Command> {
    let ink = ui.theme().foreground;
    let mut selected = None;
    let mut groups = Vec::new();
    for item in items() {
        if matches!(
            item.command,
            Command::Format(RichFormat::ClearText | RichFormat::Paragraph)
        ) {
            continue;
        }
        if item.group.is_empty() {
            if ui
                .menu_item(&item.label)
                .icon(&item.icon.bitmap(ink))
                .clicked()
            {
                selected = Some(item.command.clone());
            }
        } else if !groups.contains(&item.group) {
            groups.push(item.group);
            ui.submenu(item.group)
                .icon(&item.icon.bitmap(ink))
                .children(|ui| {
                    for choice in items()
                        .iter()
                        .filter(|candidate| candidate.group == item.group)
                    {
                        if ui
                            .menu_item(&choice.label)
                            .icon(&choice.icon.bitmap(ink))
                            .clicked()
                        {
                            selected = Some(choice.command.clone());
                        }
                    }
                });
        }
    }
    selected
}

fn build() -> Vec<Item> {
    let mut entries = Vec::new();
    for (kind, hint, aliases, description, glyph) in [
        (
            CalloutKind::Note,
            "note",
            "tishi ts info alert callout highlight 提示",
            "用于补充说明或背景信息",
            Glyph::Info,
        ),
        (
            CalloutKind::Tip,
            "tip",
            "jianyi jy jiqiao jq alert 建议 技巧",
            "提供操作技巧与最佳实践",
            Glyph::Lightbulb,
        ),
        (
            CalloutKind::Important,
            "important",
            "zhongyao zy point alert 重要 关键",
            "用户不应忽视的核心要点",
            Glyph::CircleAlert,
        ),
        (
            CalloutKind::Warning,
            "warn",
            "warning jinggao jg alert 警告 注意",
            "需要特别警惕的注意事项",
            Glyph::TriangleAlert,
        ),
        (
            CalloutKind::Caution,
            "caution",
            "weixian wx danger alert 危险 高危",
            "高风险操作或破坏性后果警示",
            Glyph::Flame,
        ),
    ] {
        entries.push(item(
            "Callouts 提示块",
            kind.title(),
            hint,
            aliases,
            description,
            glyph,
            Command::callout(kind),
        ));
    }
    for (size, hint, aliases, name) in [
        (3, "table", "biaoge bg tbl", "标准数据表格"),
        (2, "table2", "biaoge2 bg2 small", "紧凑表格"),
        (4, "table4", "biaoge4 bg4 large", "宽表格"),
    ] {
        entries.push(item(
            "表格数据",
            &format!("表格 ({size}x{size})"),
            hint,
            &format!("{aliases} {size}x{size} {size}×{size}"),
            &format!("插入 {size} 行 {size} 列{name}"),
            Glyph::Table,
            Command::Table(size),
        ));
    }
    let infographic = |code: &str| {
        Command::Block(json!({"type":"infographicBlock","attrs":{"code":code}}).into())
    };
    let templates = crate::diagram_templates::templates();
    let math = "公式与图表";
    entries.extend([
        item(math, "行内公式 ($...$)", "math", "gongshi gs latex inline katex formula 数学公式", "嵌入行内的数学公式", Glyph::InlineFormula, Command::Insert(InsertKind::InlineMath)),
        item(math, "块级公式 ($$...$$)", "blockmath", "mathblock kuaijigongshi kjgs math latex block katex formula 数学公式 块公式", "独立成段居中的数学公式块", Glyph::BlockFormula, Command::Insert(InsertKind::Math)),
        item(math, "Mermaid 图表", "mermaid", "tubiao tb diagram chart flowchart tu 流程图", "流程图、时序图、状态图与类图等", Glyph::Workflow,
             Command::Block(json!({"type":"mermaidBlock","attrs":{"code":"graph TD\n  A[开始] --> B[处理]\n  B --> C[完成]"}}).into())),
        item(math, "Infographic 信息图", "info", "infographic xinxitu xxt kpi timeline funnel comparison chart 指标 看板 时间线 流程 对比 漏斗 象限",
             "指标看板、时间线、流程步骤、对比表与图表", Glyph::BarChart3,
             templates.first().map_or(Command::Insert(InsertKind::Infographic), |t| infographic(&t.source))),
    ]);
    let images = "图片与相册";
    entries.extend([
        item(
            images,
            "插入本地图片",
            "img",
            "tupian tp image photo picture bendi 插入图片",
            "从电脑选择图片插入文档",
            Glyph::Image,
            Command::Insert(InsertKind::LocalImage),
        ),
        item(
            images,
            "插入网络图片",
            "urlimg",
            "urltp wangluotp imgurl imageurl wangluo 图片链接",
            "通过网络地址插入图片",
            Glyph::Image,
            Command::Insert(InsertKind::Image),
        ),
    ]);
    for (label, hint, columns, count, glyph) in [
        ("两宫格 · 左右", "grid2", 2, 2, Glyph::Columns2),
        ("两宫格 · 上下", "gridvertical2", 1, 2, Glyph::Rows2),
        ("四宫格", "grid4", 2, 4, Glyph::Grid2X2),
        ("六宫格", "grid6", 3, 6, Glyph::Grid3X2),
        ("九宫格", "grid9", 3, 9, Glyph::Grid3X3),
    ] {
        entries.push(item(
            images,
            label,
            hint,
            &format!("gongge{} pic grid 拼图 gallery image", &hint[4..]),
            "并排展示多张图片",
            glyph,
            Command::images(columns, count, "grid"),
        ));
    }
    entries.extend([
        item(
            images,
            "图片轮播",
            "carousel",
            "slide lunbo lb gallery image",
            "逐张展示图片",
            Glyph::GalleryHorizontalEnd,
            Command::images(2, 3, "carousel"),
        ),
        item(
            images,
            "图片组合",
            "collection",
            "image gallery",
            "从多个图片路径或网址建立相册",
            Glyph::Grid2X2,
            Command::Insert(InsertKind::Collection),
        ),
        item(
            "",
            "插入超链接",
            "link",
            "url lianjie lj chaolianjie clj http https",
            "插入网页链接或文档相对链接",
            Glyph::Link2,
            Command::Insert(InsertKind::Link),
        ),
        item(
            "日期时间",
            "插入当前日期",
            "date",
            "riqi rq today jinri 今天",
            "插入当前日期（年-月-日）",
            Glyph::Calendar,
            Command::DateTime("%Y-%m-%d"),
        ),
        item(
            "日期时间",
            "插入当前时间",
            "time",
            "shijian sj now xiansi 时刻",
            "插入当前时刻（时分秒）",
            Glyph::Clock,
            Command::DateTime("%H:%M:%S"),
        ),
        item(
            "日期时间",
            "插入日期与时间",
            "now",
            "riqishijian rqsj datetime dt",
            "插入完整日期和时刻",
            Glyph::Calendar,
            Command::DateTime("%Y-%m-%d %H:%M:%S"),
        ),
        item(
            "列表类型",
            "任务待办列表",
            "todo",
            "renwu rw task checkbox daiban db",
            "带有可勾选框的任务清单",
            Glyph::SquareCheck,
            Command::Task,
        ),
        item(
            "",
            "代码块",
            "code",
            "daima daimakuai dm codeblock pre js ts py sql json cpp",
            "带语法高亮与语言切换的多行代码框",
            Glyph::CodeXml,
            Command::Code,
        ),
        item(
            "",
            "折叠块",
            "fold",
            "details collapse disclosure disclose zhedie 展开",
            "可展开的内容区域",
            Glyph::PanelTopClose,
            Command::Container(ContainerKind::Disclosure),
        ),
        item(
            "",
            "引用块 (Quote)",
            "quote",
            "yinyong yy blockquote",
            "插入引述文字或要点摘录",
            Glyph::Quote,
            Command::Container(ContainerKind::Quote),
        ),
    ]);
    for (index, (number, description, aliases, icon)) in [
        ("一", "最高层级大标题", "title yjbt", Glyph::Heading1),
        ("二", "主要章节标题", "subtitle ejbt", Glyph::Heading2),
        ("三", "小节与子要点标题", "sjbt", Glyph::Heading3),
        ("四", "子小节标题", "", Glyph::Heading4),
        ("五", "细分内容标题", "", Glyph::Heading5),
        ("六", "最低层级标题", "", Glyph::Heading6),
    ]
    .into_iter()
    .enumerate()
    {
        let n = index + 1;
        entries.push(item(
            "标题层级 (H1~H6)",
            &format!("{number}级标题 (H{n})"),
            &format!("h{n}"),
            &format!("{n} biaoti{n} bt{n} heading{n} heading biaoti {aliases}"),
            description,
            icon,
            Command::Format(RichFormat::Heading(n as u8)),
        ));
    }
    entries.extend([
        item(
            "列表类型",
            "无序列表",
            "list",
            "wuxu wx bullet ul liebiao lb",
            "实心圆点项目符号列表",
            Glyph::List,
            Command::Bullet,
        ),
        item(
            "列表类型",
            "有序列表",
            "ol",
            "youxu yx list ordered shuzi 编号",
            "数字递增编号列表",
            Glyph::OrderedList,
            Command::Ordered,
        ),
    ]);
    for template in templates {
        let hint = format!("info-{}", template.id.chars().take(4).collect::<String>());
        entries.push(item(
            "信息图模板",
            &template.label,
            &hint,
            &format!("info infographic xxt {} info-{}", template.id, template.id),
            &template.description,
            Glyph::BarChart3,
            infographic(&template.source),
        ));
    }
    entries.extend([
        item(
            "",
            "正文段落",
            "p",
            "zw zhengwen paragraph text",
            "普通纯文本段落",
            Glyph::Pilcrow,
            Command::Format(RichFormat::Paragraph),
        ),
        item(
            "",
            "水平分割线",
            "hr",
            "rule fengexian fgx fg divider horizontal line 分隔线",
            "插入横向分隔线",
            Glyph::Minus,
            Command::Rule,
        ),
        item(
            "",
            "清除文字样式",
            "clear",
            "qingchu qc clean plain format 清除格式 清空样式",
            "清除加粗、颜色等文字样式，保留链接和列表",
            Glyph::RemoveFormatting,
            Command::Format(RichFormat::ClearText),
        ),
        item(
            "",
            "添加说明",
            "annotation",
            "note explain comment",
            "为所选内容添加说明",
            Glyph::CircleHelp,
            Command::Annotation,
        ),
    ]);
    entries
}

/// Only aliases understood by the block parser can start a parameter list.
fn parameter_kind(name: &str) -> Option<(&str, &'static str, &'static str, Glyph)> {
    Some(match name {
        "table" | "tbl" => ("table", "表格", "table", Glyph::Table),
        "img" | "grid" | "pic" => ("pic", "图片或宫格", "imageCollection", Glyph::Grid2X2),
        "slide" | "carousel" => (
            "slide",
            "图片轮播",
            "imageCollection",
            Glyph::GalleryHorizontalEnd,
        ),
        "fold" | "details" => ("fold", "折叠内容", "disclosure", Glyph::PanelTopClose),
        name => (
            name,
            "醒目块",
            "githubAlert",
            super::super::containers::callout_icon_name(CalloutKind::from_name(name)?),
        ),
    })
}

pub fn accepts_parameters(name: &str) -> bool {
    parameter_kind(&name.to_ascii_lowercase()).is_some()
}

/// Only complete declarations may become a command. A malformed query stays literal.
pub fn parameterized(query: &str) -> Option<Item> {
    let query = query.trim();
    if query.contains(['\r', '\n']) {
        return None;
    }
    let (command, parameters) = query.split_once(char::is_whitespace)?;
    let parameters = parameters.trim();
    let command = command.to_ascii_lowercase();
    let (name, label, expected, icon) = parameter_kind(&command)?;
    let doc = Document::open(Format::Markdown, &format!("::: {name} {parameters}\n\n:::"));
    let [block] = doc.block_slice() else {
        return None;
    };
    let node = block.node.as_ref()?;
    if node["type"] != expected {
        return None;
    }
    if let Some(icon) = node["attrs"]["icon"].as_str()
        && !noteboard_document::valid_callout_icon(icon)
    {
        return None;
    }
    if let Some(title) = node["attrs"]["title"].as_str()
        && (title.encode_utf16().count() > 500 || title.chars().any(char::is_control))
    {
        return None;
    }
    Some(item(
        "",
        &format!("{label} · {parameters}"),
        query,
        "",
        &format!("插入{label}"),
        icon,
        Command::Block(node.clone().into()),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rich::RichAction;
    use noteboard_document::SemanticAnchor;

    #[test]
    fn parameterized_commands_keep_dimensions_and_reject_unsupported_shapes() {
        let action = |query| {
            let at = SemanticAnchor {
                block_index: 0,
                path: vec![],
                byte_in_value: 0,
            };
            parameterized(query)
                .unwrap()
                .command
                .action((at.clone(), at))
        };
        let RichAction::InsertCommandBlock { node, .. } = action("tbl 2*3 right") else {
            panic!()
        };
        assert_eq!(node["content"].as_array().unwrap().len(), 2);
        assert_eq!(node["content"][0]["content"].as_array().unwrap().len(), 3);
        assert_eq!(node["attrs"]["tableAlign"], "right");
        let RichAction::PasteSelection { nodes, .. } = action("img 1*2") else {
            panic!()
        };
        assert_eq!(nodes[0]["attrs"]["columns"], 2);
        assert_eq!(nodes[0]["content"].as_array().unwrap().len(), 2);
        let RichAction::PasteSelection { nodes, .. } = action("details \"产品说明\" open")
        else {
            panic!()
        };
        assert_eq!(nodes[0]["attrs"]["title"], "产品说明");
        assert_eq!(nodes[0]["attrs"]["open"], true);
        for query in [
            "grid 1*0",
            "table 101*100",
            "img 1*33",
            "annotation id",
            "fold open",
            "tip icon=invalid",
        ] {
            assert!(parameterized(query).is_none(), "{query}");
        }
    }
}
