use super::super::annotations::Index;
use super::{Buffer, Choice, Command, Cow, Icon, Suggestions};

const ALIGN: &[(&str, &str)] = &[
    ("left", "靠左 · l"),
    ("center", "居中 · m"),
    ("right", "靠右 · r"),
    ("l", "靠左 · left"),
    ("m", "居中 · center"),
    ("r", "靠右 · right"),
    ("middle", "居中 · center"),
    ("centre", "居中 · center"),
];
const COLORS: &[(&str, &str)] = &[
    ("#eff6ff", "浅蓝"),
    ("#fef08a", "浅黄"),
    ("#2563eb", "蓝色"),
    ("red", "红色"),
    ("green", "绿色"),
];
const SIZES: &[(&str, &str)] = &[
    ("2*3", "2 行 3 列"),
    ("2*2", "2 行 2 列"),
    ("1*2", "1 行 2 列"),
];
const WIDTH: &[(&str, &str)] = &[("50%", "半宽"), ("75%", "四分之三宽"), ("100%", "整行宽度")];

fn values(field: &str) -> &'static [(&'static str, &'static str)] {
    match field {
        "align" | "cell-align" => ALIGN,
        "grid" | "size" => SIZES,
        "width" => WIDTH,
        "bg" | "border" | "color" => COLORS,
        "print-cols" => &[("2", "打印为两列"), ("3", "打印为三列"), ("1", "单列打印")],
        "open" => &[("true", "默认展开"), ("false", "默认折叠")],
        "header" => &[("true", "设为表头"), ("false", "普通单元格")],
        "layout" => &[("grid", "支持合并单元格的表格")],
        "head-rows" => &[
            ("0", "无表头"),
            ("1", "首行为表头"),
            ("2", "前两行为表头"),
            ("3", "前三行为表头"),
        ],
        "height" => &[("48", "行高 48 像素"), ("64", "行高 64 像素")],
        "colspan" => &[("2", "横跨两列"), ("3", "横跨三列")],
        "rowspan" => &[("2", "纵跨两行"), ("3", "纵跨三行")],
        "indent" => &[("1", "缩进一级"), ("2", "缩进两级")],
        "valign" => &[
            ("top", "顶端对齐"),
            ("middle", "垂直居中"),
            ("bottom", "底端对齐"),
        ],
        "widths" => &[
            ("[220,180]", "两列的像素宽度"),
            ("[120,120,120]", "三列等宽"),
        ],
        "title" => &[("\"详情\"", "标题示例")],
        "icon" => &[("💡", "提示图标"), ("⚠️", "警告图标")],
        _ => &[],
    }
}

fn detail(field: &str) -> &'static str {
    match field {
        "align" => "对齐 · left / center / right",
        "grid" => "图片宫格 · 2*3",
        "size" => "表格行列数 · 2*3",
        "width" => "显示宽度 · 50%",
        "widths" => "各列宽度 · [220,180]",
        "ref" => "引用本文定义的说明",
        "id" => "说明名称 · scene",
        "title" => "标题 · \"详情\"",
        "open" => "默认展开 · true / false",
        "print-cols" => "打印列数 · 2",
        "bg" => "底色 · #eff6ff",
        "color" => "文字颜色 · #2563eb",
        "border" => "边框颜色 · #2563eb",
        "icon" => "图标 · 💡",
        "header" => "表头 · true / false",
        "layout" => "表格布局 · grid",
        "head-rows" => "表头行数 · 1",
        "cell-align" => "单元格文字对齐 · left / center / right",
        "height" => "行高 · 48",
        "colspan" => "跨列数 · 2",
        "rowspan" => "跨行数 · 2",
        "indent" => "缩进级数 · 1",
        "valign" => "垂直对齐 · top / middle",
        _ => "参数",
    }
}

fn field_of<'a>(name: &str, token: &'a str) -> &'a str {
    if let Some((key, _)) = token.split_once('=') {
        return key;
    }
    if name == "annotation" {
        return "id";
    }
    if token.starts_with('"') {
        return "title";
    }
    if token.ends_with('%') {
        return "width";
    }
    if token.contains(['*', '×', 'x']) {
        return if name == "table" { "size" } else { "grid" };
    }
    if ALIGN.iter().any(|(value, _)| *value == token) || token == "justify" {
        return "align";
    }
    token
}

// Split only on whitespace outside JSON strings and column-width arrays.
pub(super) fn tokens(s: &str) -> impl Iterator<Item = &str> {
    let (mut quote, mut escape, mut array) = (false, false, false);
    s.split(move |c: char| {
        if escape {
            escape = false;
        } else if quote && c == '\\' {
            escape = true;
        } else if c == '"' {
            quote = !quote;
        } else if !quote && c == '[' {
            array = true;
        } else if !quote && c == ']' {
            array = false;
        }
        !quote && !array && c.is_whitespace()
    })
}

pub(super) fn suggest(
    buffer: &Buffer,
    notes: &Index,
    cmd: &Command,
    args: &str,
    inline: bool,
) -> Option<Suggestions> {
    let caret = buffer.caret();
    let line = buffer.line(caret);
    let suffix = Cow::from(buffer.rope().byte_slice(caret..buffer.line_end(line)));
    let mut tokens_before = tokens(args).collect::<Vec<_>>();
    let current = tokens_before.pop()?;
    if current.contains(['"', '[', ']', '{', '}']) || (inline && args.contains(']')) {
        return None;
    }
    let (named, prefix) = current
        .split_once('=')
        .map_or((None, current), |(k, v)| (Some(k), v));
    let tail = if inline {
        suffix.split(']').next()?
    } else {
        &suffix
    };
    let right = tail
        .split_whitespace()
        .next()
        .filter(|_| !tail.starts_with(char::is_whitespace))
        .unwrap_or("");
    let has_equals = named.is_none() && right.contains('=');
    let end = caret + right.split('=').next()?.len();
    let mut grid_layout = false;
    let mut table_rows = None;
    let used: Vec<_> = tokens_before
        .into_iter()
        .chain(tokens(&tail[right.len()..]))
        .filter(|s| !s.is_empty())
        .map(|token| {
            let field = field_of(&cmd.name, token);
            if cmd.name == "table" {
                match field {
                    "layout" => grid_layout |= token == "layout=grid",
                    "size" => {
                        let size = token.strip_prefix("size=").unwrap_or(token);
                        table_rows = size.split_once(['*', '×', 'x'])
                            .and_then(|(rows, _)| rows.parse::<usize>().ok());
                    }
                    _ => {}
                }
            }
            field
        })
        .collect();
    let allowed = |key: &str| {
        cmd.fields.iter().any(|s| s == key)
            && !used.contains(&key)
            && match (cmd.name.as_str(), key) {
                ("table", "head-rows") => grid_layout && !used.contains(&"header"),
                ("table", "cell-align") => grid_layout,
                ("table", "header") => !used.contains(&"head-rows"),
                _ => true,
            }
    };
    let mut choices = Vec::new();
    let mut push = |label: &str, detail: &'static str, field: &str, equals: bool| {
        if !label.starts_with(prefix) {
            return;
        }
        let mut text = label.to_string();
        if equals && !has_equals {
            text.push('=');
        }
        let at = text.len();
        choices.push(Choice {
            label: label.into(),
            detail,
            text,
            icon: Icon::argument(field, (!equals).then_some(label)),
            select: at..at,
        });
    };
    if let Some(field) = named {
        if !allowed(field) {
            return None;
        }
        if field == "ref" {
            for name in notes.definitions(prefix) {
                push(name, "共享说明 · F12 跳转", field, false);
            }
        } else {
            for &(label, info) in values(field) {
                if field == "head-rows"
                    && let Some(rows) = table_rows
                    && label.parse::<usize>().is_ok_and(|count| count > rows)
                {
                    continue;
                }
                push(label, info, field, false);
            }
            if field == "align" && cmd.name == "cell" {
                push("justify", "两端对齐", field, false);
            }
        }
    } else {
        let color = matches!(cmd.name.as_str(), "color" | "bg");
        if color && !has_equals {
            for &(label, info) in COLORS {
                push(label, info, &cmd.name, false);
            }
        }
        for field in &cmd.fields {
            if allowed(field) {
                push(field, detail(field), field, true);
            }
        }
        if !inline && !has_equals {
            for key in ["align", "size", "grid", "width"] {
                if !allowed(key) {
                    continue;
                }
                for &(label, info) in values(key) {
                    push(label, info, key, false);
                }
            }
        }
    }
    if choices.len() == 1 && end == caret && choices[0].text == prefix {
        return None;
    }
    (!choices.is_empty()).then_some(Suggestions {
        replace: caret - prefix.len()..end,
        choices,
        selected: 0,
        numbered: false,
        scroll: 0.,
        block: None,
    })
}
