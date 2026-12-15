use super::{AnnotationTarget, RichAction, RichView};
use crate::Palette;
use cpui::{Key, Place, Rect, Ui};
use noteboard_document::{ContainerKind, Document, NumberingEdit, RichFormat, SemanticAnchor};
use serde_json::{Value, json};
use std::path::Path;

const INSERT_DIALOG: &str = "noteboard-insert-content";

#[derive(Clone, Copy)]
pub(crate) enum InsertKind {
    Math,
    InlineMath,
    Image,
    LocalImage,
    Collection,
    Mermaid,
    Infographic,
    Link,
}

impl InsertKind {
    fn label(self) -> &'static str {
        match self {
            Self::Math => "块公式",
            Self::InlineMath => "行内公式",
            Self::Image | Self::LocalImage => "图片",
            Self::Collection => "图片组合",
            Self::Mermaid => "Mermaid 图表",
            Self::Infographic => "信息图",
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
    Container(ContainerKind),
    Code,
    Table(usize),
    Rule,
    Annotation,
    Insert(InsertKind),
}

pub(super) const COMMANDS: [(&str, &str, Command); 25] = [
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
    (
        "引用",
        "quote blockquote",
        Command::Container(ContainerKind::Quote),
    ),
    (
        "提示块",
        "callout alert highlight",
        Command::Container(ContainerKind::Callout),
    ),
    ("代码块", "code pre", Command::Code),
    ("表格 (3×3)", "table tbl biaoge bg 3x3", Command::Table(3)),
    ("表格 (2×2)", "table2 biaoge2 bg2 2x2", Command::Table(2)),
    ("表格 (4×4)", "table4 biaoge4 bg4 4x4", Command::Table(4)),
    ("分割线", "rule hr", Command::Rule),
    (
        "行内公式",
        "math latex inline formula gongshi gs katex",
        Command::Insert(InsertKind::InlineMath),
    ),
    (
        "块公式",
        "blockmath mathblock latex block formula kuaijigongshi kjgs katex",
        Command::Insert(InsertKind::Math),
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
        Command::Container(ContainerKind::Disclosure),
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
            Self::Container(kind) => RichAction::InsertContainer { anchor: from, kind },
            Self::Insert(InsertKind::Math) => RichAction::InsertCommandBlock {
                from, to, node: json!({"type":"mathBlock","attrs":{"latex":""}}),
            },
            Self::Insert(InsertKind::InlineMath) => RichAction::InsertCommandBlock {
                from, to, node: json!({"type":"paragraph","content":[{"type":"mathInline","attrs":{"latex":"","delimiter":"\\("}}]}),
            },
            Self::Table(size) => RichAction::InsertCommandBlock { from, to, node: table(size) },
            Self::Insert(kind) => RichAction::BeginInsert { from, to, kind },
            Self::Annotation => RichAction::OpenAnnotation(AnnotationTarget::Selection(from, to)),
            command => {
                let nodes = match command {
                    Self::Code => vec![json!({"type":"codeBlock"})],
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

fn table(size: usize) -> Value {
    let rows: Vec<_> = (0..size).map(|row| {
        let kind = if row == 0 { "tableHeader" } else { "tableCell" };
        let cell = json!({"type":kind,"content":[{"type":"paragraph"}]});
        json!({"type":"tableRow","content":vec![cell; size]})
    }).collect();
    json!({"type":"table","content":rows})
}

#[cfg(test)]
mod insertion_tests {
    use super::*;
    use crate::{format::{FileFormat, FileKind}, tab::{Tab, TabContent}};

    #[test]
    fn slash_table_sizes_and_formulas_restore_the_inserted_editor() {
        for (query, expected, size) in [
            ("table", "table", 3), ("table2", "table", 2), ("table4", "table", 4),
            ("math", "mathInline", 0), ("blockmath", "mathBlock", 0),
        ] {
            let TabContent::Ready(mut tab) = Tab::draft(0, FileFormat::draft(FileKind::Markdown)).content else { unreachable!() };
            let start = SemanticAnchor { block_index: 0, path: vec![], byte_in_value: 0 };
            let mut slash = Slash::new((start.clone(), start), true);
            slash.update(query, &[]);
            let SlashOutcome::Apply(action) = slash.update("", &[Key::Enter]) else { panic!("missing /{query}") };
            crate::rich::handle_rich_action(&mut tab, action).unwrap();
            tab.sync_note().unwrap();
            let note = tab.note.as_mut().unwrap();
            assert_eq!(note.document.block_slice().len(), 1, "/{query}");
            let (_, caret) = note.view.editor.selection().unwrap();
            let block = &note.document.block_slice()[0];
            if size > 0 {
                assert_eq!(caret.path, [0, 0, 0], "/{query}");
                let rows = super::super::children(block.node.as_ref().unwrap());
                assert_eq!(rows.len(), size);
                assert!(rows.iter().all(|row| super::super::children(row).len() == size));
            } else {
                let draft = note.view.source_draft.as_mut().unwrap();
                assert!(draft.acknowledge(note.document.block_slice()), "/{query}");
                assert_eq!(draft.inline.is_some(), expected == "mathInline");
                let node = note.document.rich_subtree_node(caret).unwrap();
                assert_eq!(node["type"], expected);
            }
        }
    }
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
            let count = self.matches().count();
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
                for (index, (label, command)) in self.matches().enumerate().skip(self.index.saturating_sub(9)).take(10) {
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
        if matches!(self.kind, InsertKind::LocalImage) {
            return !self.open || ui.file_dialog_result("rich-insert-local-image").is_none();
        }
        !self.open || ui.is_dialog_open(INSERT_DIALOG)
    }

    pub(super) fn show(&mut self, ui: &mut Ui<'_>, path: Option<&Path>) -> Option<RichAction> {
        if matches!(self.kind, InsertKind::LocalImage) {
            if !self.open {
                self.open = true;
                ui.show_file_dialog("rich-insert-local-image", image_picker());
            }
            let chosen = ui.file_dialog_result("rich-insert-local-image")?.first()?;
            self.source = image_reference(path, chosen);
            let (from, to) = self.target.clone();
            return Some(RichAction::PasteSelection { from, to, nodes: self.nodes(), fallback: String::new() });
        }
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
                                    image_picker(),
                                );
                            }
                            if let Some(chosen) = ui
                                .file_dialog_result("insert-image-source")
                                .and_then(|paths| paths.first())
                            {
                                let display = image_reference(path, chosen);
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
                            .disabled(self.source.trim().is_empty())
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
                    let valid = super::links::valid_href(href);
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
            InsertKind::Image | InsertKind::LocalImage => {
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
            InsertKind::Link => unreachable!("links have their own dialog"),
        };
        vec![node]
    }
}

fn image_picker() -> cpui::FileDialog {
    cpui::FileDialog::open_file().filter("图片", &["png", "jpg", "jpeg", "gif", "svg", "webp"])
}

fn image_reference(document: Option<&Path>, chosen: &Path) -> String {
    document.and_then(Path::parent).and_then(|root| chosen.strip_prefix(root).ok())
        .unwrap_or(chosen).to_string_lossy().replace('\\', "/")
}
