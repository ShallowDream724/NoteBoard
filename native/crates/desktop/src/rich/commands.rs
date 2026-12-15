use super::{AnnotationTarget, RichAction, RichView};
use crate::Palette;
use cpui::Ui;
use noteboard_document::{ContainerKind, Document, NumberingEdit, RichFormat, SemanticAnchor};
use serde_json::{Value, json};
use std::path::Path;

const INSERT_DIALOG: &str = "noteboard-insert-content";
mod link_dialog;
pub(super) mod catalog;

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
    Block(std::sync::Arc<Value>),
    DateTime(&'static str),
    Rule,
    Annotation,
    Insert(InsertKind),
}

type Selection = (SemanticAnchor, SemanticAnchor);

impl Command {
    pub(super) fn callout(kind: noteboard_document::CalloutKind) -> Self {
        Self::Block(json!({"type":"githubAlert","attrs":{"kind":kind.name()},
            "content":[{"type":"paragraph"}]}).into())
    }

    pub(super) fn images(columns: usize, count: usize, layout: &str) -> Self {
        Self::Block(json!({"type":"imageCollection","attrs":{"layout":layout,"columns":columns},
            "content":vec![json!({"type":"imageSlot"}); count]}).into())
    }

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
            Self::Block(block) if block["type"] == "table" => RichAction::InsertCommandBlock {
                from, to, node: std::sync::Arc::unwrap_or_clone(block),
            },
            Self::DateTime(pattern) => RichAction::ReplaceSelection {
                from, to, text: jiff::Zoned::now().strftime(pattern).to_string(),
            },
            Self::Insert(kind) => RichAction::BeginInsert { from, to, kind },
            Self::Annotation => RichAction::OpenAnnotation(AnnotationTarget::Selection(from, to)),
            command => {
                let nodes = match command {
                    Self::Code => vec![json!({"type":"codeBlock"})],
                    Self::Rule => vec![json!({"type":"horizontalRule"})],
                    Self::Block(block) => vec![std::sync::Arc::unwrap_or_clone(block)],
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
    use cpui::Key;
    use crate::{format::{FileFormat, FileKind}, tab::{Tab, TabContent}};

    #[test]
    fn slash_table_sizes_and_formulas_restore_the_inserted_editor() {
        for (query, expected, size) in [
            ("table", "table", 3), ("table2", "table", 2), ("table4", "table", 4),
            ("math", "mathInline", 0), ("blockmath", "mathBlock", 0),
        ] {
            let TabContent::Ready(mut tab) = Tab::draft(0, FileFormat::draft(FileKind::Markdown)).content else { unreachable!() };
            let start = SemanticAnchor { block_index: 0, path: vec![], byte_in_value: 0 };
            let mut slash = Slash::new((start.clone(), start), true, "");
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

mod slash;
pub(super) use slash::{Slash, SlashOutcome};

impl RichView {
    pub(crate) fn queue_insert(
        &mut self,
        document: &Document,
        from: SemanticAnchor,
        to: SemanticAnchor,
        kind: InsertKind,
    ) {
        self.insert = Some(InsertDraft::new(document, from, to, kind));
    }
}

impl InsertDraft {
    pub(super) fn new(
        document: &Document,
        from: SemanticAnchor,
        to: SemanticAnchor,
        kind: InsertKind,
    ) -> Self {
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
        let title = if matches!(kind, InsertKind::Link) && target.0 != target.1 {
            document.rich_selection_text(&target.0, &target.1).unwrap_or_default()
        } else {
            String::new()
        };
        Self {
            kind,
            target,
            open: false,
            source,
            initial_title: title.clone(),
            focus_link: matches!(kind, InsertKind::Link),
            title,
            replace_link,
        }
    }
}

pub(super) struct InsertDraft {
    kind: InsertKind,
    target: Selection,
    open: bool,
    source: String,
    title: String,
    initial_title: String,
    focus_link: bool,
    replace_link: bool,
}

impl InsertDraft {
    pub(super) fn showing(&self, ui: &Ui<'_>) -> bool {
        if matches!(self.kind, InsertKind::LocalImage) {
            return !self.open || ui.file_dialog_result("rich-insert-local-image").is_none();
        }
        !self.open || ui.is_dialog_open(INSERT_DIALOG)
    }

    pub(super) fn show(&mut self, ui: &mut Ui<'_>, path: Option<&Path>, palette: Palette) -> Option<RichAction> {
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
            return self.show_link(ui, palette);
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
