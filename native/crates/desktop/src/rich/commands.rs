use super::{AnnotationTarget, RichAction, RichView};
use crate::Palette;
use cpui::{Key, Place, Rect, Ui};
use noteboard_document::{Document, NumberingEdit, RichFormat, SemanticAnchor};
use serde_json::{Value, json};
use std::path::Path;

const INSERT_DIALOG: &str = "noteboard-insert-content";

#[derive(Clone, Copy)]
pub(crate) enum InsertKind {
    Math,
    InlineMath,
    Image,
    Collection,
    Mermaid,
    Infographic,
    Disclosure,
    Link,
}

impl InsertKind {
    fn label(self) -> &'static str {
        match self {
            Self::Math => "块公式",
            Self::InlineMath => "行内公式",
            Self::Image => "图片",
            Self::Collection => "图片组合",
            Self::Mermaid => "Mermaid 图表",
            Self::Infographic => "信息图",
            Self::Disclosure => "折叠块",
            Self::Link => "链接",
        }
    }

    fn initial(self) -> &'static str {
        match self {
            Self::Math | Self::InlineMath => "",
            Self::Mermaid => "flowchart LR\n  A --> B",
            Self::Infographic => "type: metrics\nitems:\n  - label: 指标\n    value: 0",
            _ => "",
        }
    }
}

#[derive(Clone)]
pub(super) enum Command {
    Format(RichFormat),
    Ordered,
    Bullet,
    Task,
    Quote,
    Code,
    Table,
    Rule,
    Annotation,
    Insert(InsertKind),
}

pub(super) const COMMANDS: [(&str, &str, Command); 22] = [
    (
        "正文段落",
        "paragraph p",
        Command::Format(RichFormat::Paragraph),
    ),
    (
        "一级标题",
        "heading h1 title",
        Command::Format(RichFormat::Heading(1)),
    ),
    (
        "二级标题",
        "heading h2",
        Command::Format(RichFormat::Heading(2)),
    ),
    (
        "三级标题",
        "heading h3",
        Command::Format(RichFormat::Heading(3)),
    ),
    (
        "四级标题",
        "heading h4",
        Command::Format(RichFormat::Heading(4)),
    ),
    (
        "五级标题",
        "heading h5",
        Command::Format(RichFormat::Heading(5)),
    ),
    (
        "六级标题",
        "heading h6",
        Command::Format(RichFormat::Heading(6)),
    ),
    ("有序列表", "ordered ol", Command::Ordered),
    ("无序列表", "bullet ul", Command::Bullet),
    ("待办列表", "task todo", Command::Task),
    ("引用", "quote blockquote", Command::Quote),
    ("代码块", "code pre", Command::Code),
    ("表格", "table", Command::Table),
    ("分割线", "rule hr", Command::Rule),
    (
        "块公式",
        "latex math formula",
        Command::Insert(InsertKind::Math),
    ),
    (
        "行内公式",
        "latex inline math formula",
        Command::Insert(InsertKind::InlineMath),
    ),
    (
        "图片",
        "picture image photo",
        Command::Insert(InsertKind::Image),
    ),
    (
        "图片组合",
        "image collection carousel gallery",
        Command::Insert(InsertKind::Collection),
    ),
    (
        "Mermaid 图表",
        "mermaid diagram",
        Command::Insert(InsertKind::Mermaid),
    ),
    (
        "信息图",
        "infographic chart",
        Command::Insert(InsertKind::Infographic),
    ),
    (
        "折叠块",
        "fold disclose disclosure",
        Command::Insert(InsertKind::Disclosure),
    ),
    (
        "添加说明",
        "note annotation explain comment",
        Command::Annotation,
    ),
];

type Selection = (SemanticAnchor, SemanticAnchor);

impl Command {
    pub(super) fn action(self, (from, to): Selection) -> RichAction {
        match self {
            Self::Format(format) => RichAction::FormatSelection { from, to, format },
            Self::Ordered => RichAction::Numbering {
                from,
                to,
                operation: NumberingEdit::Toggle,
            },
            Self::Bullet => RichAction::FormatSelection {
                from,
                to,
                format: RichFormat::BulletList,
            },
            Self::Task => RichAction::FormatSelection {
                from,
                to,
                format: RichFormat::TaskList,
            },
            Self::Insert(kind) => RichAction::BeginInsert { from, to, kind },
            Self::Annotation => RichAction::OpenAnnotation(AnnotationTarget::Selection(from, to)),
            command => {
                let paragraph = || json!({"type":"paragraph"});
                let nodes = match command {
                    Self::Quote => vec![json!({"type":"blockquote","content":[paragraph()]})],
                    Self::Code => vec![json!({"type":"codeBlock"})],
                    Self::Table => vec![table()],
                    Self::Rule => vec![json!({"type":"horizontalRule"})],
                    _ => unreachable!(),
                };
                RichAction::PasteSelection {
                    from,
                    to,
                    nodes,
                    fallback: String::new(),
                }
            }
        }
    }
}

fn table() -> Value {
    let row = |cell: &str| {
        json!({"type":"tableRow","content":[
            {"type":cell,"content":[{"type":"paragraph"}]},
            {"type":cell,"content":[{"type":"paragraph"}]},
        ]})
    };
    json!({"type":"table","content":[row("tableHeader"),row("tableRow")]})
}

pub(super) struct Slash {
    target: Selection,
    query: String,
    index: usize,
    allow_annotations: bool,
}

impl Slash {
    pub(super) fn new(target: Selection, allow_annotations: bool) -> Self {
        Self {
            target,
            query: String::new(),
            index: 0,
            allow_annotations,
        }
    }

    fn matches(&self) -> impl Iterator<Item = (&'static str, Command)> + '_ {
        let query = self.query.to_ascii_lowercase();
        COMMANDS
            .into_iter()
            .filter_map(move |(label, aliases, command)| {
                ((self.allow_annotations || !matches!(command, Command::Annotation))
                    && (label.contains(&query) || aliases.contains(&query)))
                .then_some((label, command))
            })
    }

    pub(super) fn update(&mut self, text: &str, keys: &[Key]) -> SlashOutcome {
        if keys.contains(&Key::Escape) {
            return SlashOutcome::Apply(self.literal());
        }
        if keys.contains(&Key::Backspace) {
            if self.query.is_empty() {
                return SlashOutcome::Cancel;
            }
            self.query.pop();
            self.index = 0;
        }
        if keys.contains(&Key::Down) || keys.contains(&Key::Up) {
            let count = self.matches().count().min(10);
            if count > 0 {
                let step = if keys.contains(&Key::Down) {
                    1
                } else {
                    count - 1
                };
                self.index = (self.index + step) % count;
            }
        }
        if !text.is_empty() && text.chars().count() <= 60 && self.query.chars().count() < 60 {
            self.query.push_str(text.trim_end_matches(['\r', '\n']));
            self.index = 0;
            return SlashOutcome::Active;
        }
        if keys.contains(&Key::Enter) {
            let action = self.matches().nth(self.index).map_or_else(
                || self.literal(),
                |(_, command)| command.action(self.target.clone()),
            );
            return SlashOutcome::Apply(action);
        }
        SlashOutcome::Active
    }

    pub(super) fn literal(&self) -> RichAction {
        let (from, to) = self.target.clone();
        RichAction::ReplaceSelection {
            from,
            to,
            text: format!("/{}", self.query),
        }
    }

    pub(super) fn show(
        &self,
        ui: &mut Ui<'_>,
        caret: Rect,
        palette: Palette,
    ) -> Option<RichAction> {
        ui.overlay(Place::Below(caret))
            .w(214.0)
            .p(6)
            .gap(2)
            .bg(palette.bar)
            .border(1, palette.border)
            .rounded(8)
            .children(|ui| {
                ui.text(format!("/{}", self.query))
                    .text_size(13)
                    .text_color(palette.muted);
                let mut choice = None;
                for (index, (label, command)) in self.matches().take(10).enumerate() {
                    let btn = ui.button(label).small().w_fill();
                    let btn = if index == self.index {
                        btn.outline()
                    } else {
                        btn.ghost()
                    };
                    if btn.clicked() {
                        choice = Some(command.action(self.target.clone()));
                    }
                }
                if self.matches().next().is_none() {
                    ui.text("无匹配命令")
                        .text_size(13)
                        .text_color(palette.muted);
                }
                choice
            })
    }
}

pub(super) enum SlashOutcome {
    Active,
    Cancel,
    Apply(RichAction),
}

impl RichView {
    pub(crate) fn queue_insert(
        &mut self,
        document: &Document,
        from: SemanticAnchor,
        to: SemanticAnchor,
        kind: InsertKind,
    ) {
        let existing_link = matches!(kind, InsertKind::Link)
            .then(|| document.rich_link_at(&to))
            .flatten();
        let (target, source, replace_link) = match existing_link {
            Some((href, start, end)) => {
                let target = if from == to { (start, end) } else { (from, to) };
                (target, href, true)
            }
            None => ((from, to), kind.initial().into(), false),
        };
        self.insert = Some(InsertDraft {
            kind,
            target,
            open: false,
            source,
            title: String::new(),
            replace_link,
        });
    }
}

pub(super) struct InsertDraft {
    kind: InsertKind,
    target: Selection,
    open: bool,
    source: String,
    title: String,
    replace_link: bool,
}

impl InsertDraft {
    pub(super) fn showing(&self, ui: &Ui<'_>) -> bool {
        !self.open || ui.is_dialog_open(INSERT_DIALOG)
    }

    pub(super) fn show(&mut self, ui: &mut Ui<'_>, path: Option<&Path>) -> Option<RichAction> {
        if !self.open {
            self.open = true;
            ui.open_dialog(INSERT_DIALOG);
        }
        if matches!(self.kind, InsertKind::Link) {
            return self.show_link(ui);
        }
        let clicked = ui
            .dialog(INSERT_DIALOG)
            .title(self.kind.label())
            .children(|ui| {
                ui.column().w_fill().gap(8).children(|ui| {
                    match self.kind {
                        InsertKind::Image | InsertKind::Collection => {
                            let label = if matches!(self.kind, InsertKind::Collection) {
                                "每行填一个图片路径或网址"
                            } else {
                                "图片路径或网址"
                            };
                            if matches!(self.kind, InsertKind::Collection) {
                                ui.text(label).text_sm();
                                ui.textarea(&mut self.source)
                                    .w_fill()
                                    .multiline(5)
                                    .autofocus();
                            } else {
                                ui.text_input(&mut self.source)
                                    .placeholder(label)
                                    .w_fill()
                                    .autofocus();
                            }
                            if ui.button("选择本地图片…").small().outline().clicked() {
                                ui.show_file_dialog(
                                    "insert-image-source",
                                    cpui::FileDialog::open_file().filter(
                                        "图片",
                                        &["png", "jpg", "jpeg", "gif", "svg", "webp"],
                                    ),
                                );
                            }
                            if let Some(chosen) = ui
                                .file_dialog_result("insert-image-source")
                                .and_then(|paths| paths.first())
                            {
                                let display = path
                                    .and_then(Path::parent)
                                    .and_then(|root| chosen.strip_prefix(root).ok())
                                    .unwrap_or(chosen);
                                let display = display.to_string_lossy().replace('\\', "/");
                                if matches!(self.kind, InsertKind::Collection)
                                    && !self.source.is_empty()
                                {
                                    self.source.push('\n');
                                    self.source.push_str(&display);
                                } else {
                                    self.source = display;
                                }
                            }
                            ui.text_input(&mut self.title)
                                .placeholder("图注（可选）")
                                .w_fill();
                        }
                        InsertKind::Disclosure => {
                            ui.text_input(&mut self.title)
                                .placeholder("折叠标题")
                                .w_fill()
                                .autofocus();
                            ui.textarea(&mut self.source)
                                .placeholder("正文")
                                .w_fill()
                                .multiline(4);
                        }
                        _ => {
                            let label =
                                if matches!(self.kind, InsertKind::Math | InsertKind::InlineMath) {
                                    "LaTeX"
                                } else {
                                    "源码"
                                };
                            ui.text(label).text_sm();
                            ui.textarea(&mut self.source)
                                .w_fill()
                                .multiline(6)
                                .autofocus();
                        }
                    }
                    ui.row().justify_end().gap(6).children(|ui| {
                        if ui.button("取消").ghost().clicked() {
                            ui.close_dialog(INSERT_DIALOG);
                        }
                        ui.button("插入")
                            .primary()
                            .disabled(
                                self.source.trim().is_empty()
                                    && !matches!(self.kind, InsertKind::Disclosure),
                            )
                            .clicked()
                    })
                })
            })
            .unwrap_or(false);
        if !clicked {
            return None;
        }
        ui.close_dialog(INSERT_DIALOG);
        let (from, to) = self.target.clone();
        Some(RichAction::PasteSelection {
            from,
            to,
            nodes: self.nodes(),
            fallback: String::new(),
        })
    }

    fn show_link(&mut self, ui: &mut Ui<'_>) -> Option<RichAction> {
        let collapsed = self.target.0 == self.target.1;
        let apply = ui
            .dialog(INSERT_DIALOG)
            .title("链接")
            .children(|ui| {
                ui.column().w_fill().gap(8).children(|ui| {
                    if collapsed {
                        ui.text_input(&mut self.title)
                            .w_fill()
                            .placeholder("显示文字（可选）");
                    }
                    let url = ui
                        .text_input(&mut self.source)
                        .w_fill()
                        .placeholder("链接地址或相对路径")
                        .autofocus()
                        .response();
                    let href = self.source.trim();
                    let valid = valid_link(href);
                    ui.row().justify_end().gap(6).children(|ui| {
                        if self.replace_link && ui.button("移除链接").ghost().clicked() {
                            return Some(None);
                        }
                        if ui.button("取消").ghost().clicked() {
                            ui.close_dialog(INSERT_DIALOG);
                        }
                        let clicked = ui.button("应用").primary().disabled(!valid).clicked();
                        (valid && (url.submitted() || clicked)).then(|| Some(href.to_owned()))
                    })
                })
            })
            .flatten()?;
        ui.close_dialog(INSERT_DIALOG);
        let (from, to) = self.target.clone();
        if !collapsed {
            return Some(RichAction::FormatSelection {
                from,
                to,
                format: RichFormat::Link(apply),
            });
        }
        let href = apply?;
        let title = self.title.trim();
        let label = if title.is_empty() {
            href.as_str()
        } else {
            title
        };
        Some(RichAction::PasteSelection {
            from,
            to,
            nodes: vec![
                json!({"type":"paragraph","content":[{"type":"text","text":label,"marks":[{"type":"link","attrs":{"href":href}}]}]}),
            ],
            fallback: String::new(),
        })
    }

    fn nodes(&self) -> Vec<Value> {
        let source = self.source.trim();
        let title = self.title.trim();
        let node = match self.kind {
            InsertKind::Math => json!({"type":"mathBlock","attrs":{"latex":source}}),
            InsertKind::InlineMath => json!({"type":"paragraph","content":[
                {"type":"mathInline","attrs":{"latex":source,"delimiter":"\\("}}
            ]}),
            InsertKind::Image => {
                json!({"type":"image","attrs":{"src":source,"alt":"","captionStyle":"figure","caption":title}})
            }
            InsertKind::Collection => {
                let content: Vec<_> = source.lines().map(str::trim).filter(|line| !line.is_empty()).map(|line| {
                    json!({"type":"imageSlot","content":[{"type":"image","attrs":{"src":line,"alt":""}}]})
                }).collect();
                json!({"type":"imageCollection","attrs":{"layout":"grid","columns":2,"caption":title},"content":content})
            }
            InsertKind::Mermaid => json!({"type":"mermaidBlock","attrs":{"code":source}}),
            InsertKind::Infographic => json!({"type":"infographicBlock","attrs":{"code":source}}),
            InsertKind::Disclosure => {
                let content: Vec<_> = self
                    .source
                    .lines()
                    .map(|line| json!({"type":"paragraph","content":[{"type":"text","text":line}]}))
                    .collect();
                let title = if title.is_empty() {
                    "更多内容"
                } else {
                    title
                };
                json!({"type":"disclosure","attrs":{"title":title},"content":if content.is_empty() { vec![json!({"type":"paragraph"})] } else { content }})
            }
            InsertKind::Link => unreachable!("links have their own dialog"),
        };
        vec![node]
    }
}

fn valid_link(href: &str) -> bool {
    if href.is_empty() || href.chars().any(char::is_control) {
        return false;
    }
    let separator = href.find(['/', '?', '#']).unwrap_or(href.len());
    href[..separator].split_once(':').is_none_or(|(scheme, _)| {
        ["http", "https", "mailto"]
            .iter()
            .any(|value| scheme.eq_ignore_ascii_case(value))
    })
}
