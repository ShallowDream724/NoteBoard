use super::{attr, children, kind, text_of};
use crate::palette::Palette;
use cpui::{Input, Key, Ui};
use noteboard_document::{ContainerEdit, ContainerKind};
use noteboard_document::{
    Block, BlockEdit, NumberingEdit, RichBlockMove, RichFormat, SemanticAnchor, TableEdit,
    authored_block,
};
use serde_json::{Value, json};
use std::{ops::Range, path::Path};

pub(super) fn empty_editor_delete(input: &Input, allow_delete: bool) -> bool {
    let deletes = |key| key == Key::Backspace || (allow_delete && key == Key::Delete);
    input.preedit.is_empty()
        && input.text.is_empty()
        && !input.pressed
        && !input.secondary
        && input.keys.iter().all(|&key| deletes(key))
        && input.keys.iter().any(|&key| input.has_fresh_key_press(key))
}

pub(crate) enum RichAction {
    BeginSource(SemanticAnchor),
    FinishSource,
    BeginCaption(SemanticAnchor),
    History {
        redo: bool,
    },
    Edit(Range<usize>),
    MoveSelection(Range<usize>),
    InsertBelow(SemanticAnchor),
    JoinPreviousList(SemanticAnchor),
    TypeListMarker { at: SemanticAnchor, text: String },
    WriteText { from: SemanticAnchor, to: SemanticAnchor, text: String, continuing: bool },
    WritingEnter(SemanticAnchor),
    BreakSelection { from: SemanticAnchor, to: SemanticAnchor, soft: bool },
    RemoveBoundaryParagraph(SemanticAnchor),
    DeleteBoundaryNode { at: SemanticAnchor, from: Option<SemanticAnchor> },
    WriteAtBoundary { at: SemanticAnchor, after: bool, text: String, slash: bool },
    PasteAtBoundary { at: SemanticAnchor, after: bool, nodes: Vec<Value>, fallback: String },
    InsertCommandBlock { from: SemanticAnchor, to: SemanticAnchor, node: Value },
    BlockEdit {
        range: Range<usize>,
        operation: BlockEdit,
    },
    NestedBlockEdit {
        parent: SemanticAnchor,
        range: Range<usize>,
        operation: BlockEdit,
        selection: Option<(SemanticAnchor, SemanticAnchor)>,
    },
    MoveBlocks {
        plan: RichBlockMove,
        target: SemanticAnchor,
        after: bool,
    },
    /// Media already in hand, placed as one edit (see `rich::placement`).
    Place {
        source: noteboard_document::PlaceSource,
        target: noteboard_document::PlaceTarget,
        anchor: Option<super::placement::PlacementAnchor>,
    },
    /// Another target offered by the most recent placement.
    Rearrange(noteboard_document::PlaceTarget),
    /// Images the app reads and stages before placing them. With `confirm`,
    /// the note asks first (see `placement::confirm`).
    PlaceItems {
        items: Vec<crate::image_sources::ImageItem>,
        target: noteboard_document::PlaceTarget,
        confirm: bool,
    },
    /// Accepted on the confirmation card; `stop_asking` turns the card off.
    ConfirmPlace {
        source: noteboard_document::PlaceSource,
        target: noteboard_document::PlaceTarget,
        stop_asking: bool,
    },
    Navigate(super::navigation::NavigationAction),
    BookmarkBlock(SemanticAnchor),
    ToggleSelectionBookmark(Range<usize>),
    ToggleOrderedBlocks {
        blocks: Vec<SemanticAnchor>,
        selection: (SemanticAnchor, SemanticAnchor),
    },
    FollowLink(String),
    #[cfg(windows)]
    EditImage(crate::app::image_edit::Target),
    OpenAnnotation(super::annotations::Target),
    SaveAnnotation {
        target: super::annotations::Target,
        content: Vec<Value>,
    },
    SubmitAnnotation,
    RemoveAnnotation(String),
    FormatSelection {
        from: SemanticAnchor,
        to: SemanticAnchor,
        format: RichFormat,
    },
    BeginInsert {
        from: SemanticAnchor,
        to: SemanticAnchor,
        kind: super::commands::InsertKind,
    },
    Replace {
        range: Range<usize>,
        replacement: String,
    },
    RewriteBlock {
        range: Range<usize>,
        path: Vec<usize>,
        expected: Value,
        replacement: Option<Value>,
    },
    ReplaceSelection {
        from: SemanticAnchor,
        to: SemanticAnchor,
        text: String,
    },
    PasteSelection {
        from: SemanticAnchor,
        to: SemanticAnchor,
        nodes: Vec<Value>,
        fallback: String,
    },
    PreparedPaste(Box<super::selection::PreparedPaste>),
    Table {
        index: usize,
        path: Vec<usize>,
        operation: TableEdit,
    },
    InsertContainer { anchor: SemanticAnchor, kind: ContainerKind },
    WrapBlockInCallout(SemanticAnchor),
    CompleteCallout {
        anchor: SemanticAnchor,
        kind: noteboard_document::CalloutKind,
    },
    Container {
        index: usize,
        path: Vec<usize>,
        expected: ContainerKind,
        operation: ContainerEdit,
    },
    Numbering {
        from: SemanticAnchor,
        to: SemanticAnchor,
        operation: NumberingEdit,
    },
    Rejected(String),
}

pub(super) const FORM_DIALOG: &str = "noteboard-rich-edit";
pub(super) struct Form {
    range: Range<usize>,
    tree: Value,
    path: Vec<usize>,
    fields: Fields,
    initial: Fields,
    newline: &'static str,
    title: &'static str,
}

#[derive(Clone, PartialEq, Eq)]
enum Fields {
    Text(String),
    Runs(Vec<Run>),
    Code {
        text: String,
        field: Option<&'static str>,
    },
    Image {
        source: String,
        alt: String,
        caption: CaptionDraft,
        insert: bool,
        size: VisualSize,
    },
    ImageDescription(String),
    Disclosure(String),
    Collection {
        carousel: bool,
        columns: String,
        size: VisualSize,
    },
}

#[derive(Clone, PartialEq, Eq)]
enum CaptionDraft {
    Plain(String),
    Runs(Vec<Run>),
    Preserved,
}

#[derive(Clone, PartialEq, Eq)]
struct Run {
    index: usize,
    style: String,
    text: String,
}

#[derive(Clone, PartialEq, Eq)]
struct VisualSize {
    width: String,
    align: &'static str,
}

impl Form {
    pub fn for_block(block: &Block, raw: &str) -> Option<Self> {
        let root = block.node.as_ref()?;
        match kind(root) {
            "paragraph" | "heading" => Self::text(block, raw, vec![], "编辑文字"),
            "codeBlock" => Self::new(
                block,
                raw,
                vec![],
                "编辑代码",
                Fields::Code {
                    text: text_of(root),
                    field: None,
                },
            ),
            "mathBlock" => Self::new(
                block,
                raw,
                vec![],
                "编辑公式",
                Fields::Code {
                    text: attr(root, "latex").into(),
                    field: Some("latex"),
                },
            ),
            "mermaidBlock" | "plantumlBlock" | "infographicBlock" => Self::new(
                block,
                raw,
                vec![],
                "编辑图表源码",
                Fields::Code {
                    text: attr(root, "code").into(),
                    field: Some("code"),
                },
            ),
            "image" => Self::image(block, raw, vec![], false),
            "imageCollection" => Self::collection(block, raw, vec![]),
            "disclosure" => Self::new(
                block,
                raw,
                vec![],
                "编辑折叠标题",
                Fields::Disclosure(root["attrs"]["title"].as_str().unwrap_or("更多内容").into()),
            ),
            _ => None,
        }
    }

    pub fn text(block: &Block, raw: &str, path: Vec<usize>, title: &'static str) -> Option<Self> {
        let node = at(block.node.as_ref()?, &path)?;
        let field = match children(node) {
            [] => Fields::Text(String::new()),
            [text] if kind(text) == "text" => Fields::Text(text["text"].as_str()?.into()),
            nodes => Fields::Runs(runs(nodes)?),
        };
        Self::new(block, raw, path, title, field)
    }

    pub fn can_edit_text(node: &Value) -> bool {
        let nodes = children(node);
        nodes.is_empty() || nodes.len() <= 64 && nodes.iter().any(|leaf| kind(leaf) == "text")
    }

    pub fn image(block: &Block, raw: &str, path: Vec<usize>, insert: bool) -> Option<Self> {
        let node = at(block.node.as_ref()?, &path)?;
        let source = attr(node, "src").to_owned();
        let alt = attr(node, "alt").to_owned();
        Self::new(
            block,
            raw,
            path,
            if insert {
                "添加图片"
            } else {
                "编辑图片"
            },
            Fields::Image {
                source,
                alt,
                caption: CaptionDraft::from_node(node),
                insert,
                size: VisualSize::from_node(node),
            },
        )
    }

    pub(super) fn collection(block: &Block, raw: &str, path: Vec<usize>) -> Option<Self> {
        let node = at(block.node.as_ref()?, &path).filter(|node| kind(node) == "imageCollection")?;
        Self::new(
            block, raw, path, "编辑图片组合",
            Fields::Collection {
                carousel: attr(node, "layout") == "carousel",
                columns: node["attrs"]["columns"].as_u64().unwrap_or(2).to_string(),
                size: VisualSize::from_node(node),
            },
        )
    }

    pub(super) fn image_description(block: &Block, raw: &str, path: Vec<usize>) -> Option<Self> {
        let node = at(block.node.as_ref()?, &path).filter(|node| kind(node) == "image")?;
        Self::new(
            block, raw, path, "图片描述",
            Fields::ImageDescription(attr(node, "alt").to_owned()),
        )
    }

    fn new(
        block: &Block,
        raw: &str,
        path: Vec<usize>,
        title: &'static str,
        fields: Fields,
    ) -> Option<Self> {
        Some(Self {
            range: block.range.clone(),
            tree: block.node.as_ref()?.clone(),
            path,
            newline: newline(raw),
            title,
            initial: fields.clone(),
            fields,
        })
    }

    pub fn show(
        &mut self,
        ui: &mut Ui<'_>,
        palette: Palette,
        document_path: Option<&Path>,
    ) -> Option<RichAction> {
        if let Fields::ImageDescription(draft) = &mut self.fields {
            let save = description_dialog(ui, palette, self.title, draft)?;
            ui.close_dialog(FORM_DIALOG);
            if !save {
                return None;
            }
            *draft = draft.trim().to_owned();
            return self.patch();
        }
        let decision = ui
            .dialog(FORM_DIALOG)
            .title(self.title)
            .children(|ui| {
                let mut valid = true;
                ui.column()
                    .w_fill()
                    .gap(10)
                    .children(|ui| match &mut self.fields {
                        Fields::Text(draft) => {
                            ui.textarea(draft).aria_label(self.title).w_fill().multiline(6).autofocus();
                        }
                        Fields::Runs(runs) => show_runs(ui, runs, palette, true),
                        Fields::Code { text, .. } => {
                            ui.textarea(text).aria_label(self.title).w_fill().multiline(11).autofocus();
                        }
                        Fields::Image {
                            source,
                            alt,
                            caption,
                            size,
                            ..
                        } => {
                            field(ui, "图片路径或网址", source, palette, true);
                            if ui.button("选择本地图片…").outline().small().clicked() {
                                ui.show_file_dialog(
                                    "rich-photo",
                                    photo_picker(),
                                );
                            }
                            if let Some(path) = ui
                                .file_dialog_result("rich-photo")
                                .and_then(|paths| paths.first())
                            {
                                *source = photo_source(path, document_path);
                            }
                            field(ui, "替代文本", alt, palette, false);
                            caption.show(ui, palette, "图注", false);
                            size.show(ui, palette, false);
                            valid = !source.trim().is_empty() && size.valid(false);
                        }
                        Fields::ImageDescription(_) => unreachable!("description has its own dialog"),
                        Fields::Disclosure(draft) => {
                            ui.text_input(draft).aria_label(self.title).w_fill().autofocus();
                        }
                        Fields::Collection {
                            carousel,
                            columns,
                            size,
                        } => {
                            ui.checkbox(carousel, "轮播");
                            field(
                                ui,
                                if *carousel {
                                    "打印列数"
                                } else {
                                    "宫格列数"
                                },
                                columns,
                                palette,
                                true,
                            );
                            size.show(ui, palette, true);
                            valid = columns.parse::<u64>().is_ok_and(|n| (1..=32).contains(&n))
                                && size.valid(true);
                        }
                    });
                ui.row().w_fill().gap(7).justify_end().children(|ui| {
                    if ui.button("取消").ghost().clicked() {
                        return Some(false);
                    }
                    if ui.button("应用").primary().disabled(!valid).clicked() {
                        return Some(true);
                    }
                    None
                })
            })
            .flatten();
        if let Some(save) = decision {
            ui.close_dialog(FORM_DIALOG);
            if save {
                return self.patch();
            }
        }
        None
    }

    fn patch(&self) -> Option<RichAction> {
        if self.fields == self.initial {
            return None;
        }
        let mut tree = self.tree.clone();
        let target = at_mut(&mut tree, &self.path)?;
        match &self.fields {
            Fields::Text(text) => set_text(target, text),
            Fields::Runs(runs) => set_runs(target["content"].as_array_mut()?, runs),
            Fields::Code { text, field: None } => set_text(target, text),
            Fields::Code {
                text,
                field: Some(field),
            } => target["attrs"][field] = json!(text),
            Fields::Image {
                source,
                alt,
                caption,
                insert,
                size,
            } => {
                let mut new_image = json!({"type":"image"});
                let image = if *insert {
                    &mut new_image
                } else {
                    &mut *target
                };
                if let Fields::Image {
                    source: original_source,
                    alt: original_alt,
                    caption: original_caption,
                    size: original_size,
                    ..
                } = &self.initial
                {
                    if *insert || source != original_source {
                        image["attrs"]["src"] = json!(source.trim());
                    }
                    if alt != original_alt {
                        optional_attr(image, "alt", alt);
                    }
                    if caption != original_caption {
                        caption.apply(image);
                    }
                    size.apply(image, original_size);
                }
                if *insert {
                    if !target["content"].is_array() {
                        target["content"] = json!([]);
                    }
                    target["content"].as_array_mut()?.insert(0, new_image);
                }
            }
            Fields::ImageDescription(alt) => optional_attr(target, "alt", alt),
            Fields::Disclosure(title) => target["attrs"]["title"] = json!(title),
            Fields::Collection {
                carousel,
                columns,
                size,
            } => {
                if let Fields::Collection {
                    carousel: original_carousel,
                    columns: original_columns,
                    size: original_size,
                } = &self.initial
                {
                    if carousel != original_carousel {
                        target["attrs"]["layout"] =
                            json!(if *carousel { "carousel" } else { "grid" });
                    }
                    if columns != original_columns {
                        target["attrs"]["columns"] = json!(columns.parse::<u64>().ok()?);
                    }
                    size.apply(target, original_size);
                }
            }
        }
        (tree != self.tree).then(|| {
            if matches!(
                self.fields,
                Fields::Image { .. } | Fields::ImageDescription(_)
                    | Fields::Collection { .. } | Fields::Disclosure(_)
            ) {
                RichAction::RewriteBlock {
                    range: self.range.clone(),
                    path: self.path.clone(),
                    expected: self.tree.clone(),
                    replacement: Some(tree),
                }
            } else {
                replacement(self.range.clone(), &tree, self.newline)
            }
        })
    }
}

impl CaptionDraft {
    fn from_node(node: &Value) -> Self {
        match node["attrs"]["captionContent"]
            .as_array()
            .filter(|items| !items.is_empty())
        {
            Some(content) => runs(content).map_or(Self::Preserved, Self::Runs),
            None => Self::Plain(attr(node, "caption").to_owned()),
        }
    }

    fn show(&mut self, ui: &mut Ui<'_>, palette: Palette, label: &str, focus: bool) {
        match self {
            Self::Plain(text) => {
                ui.text(label).text_sm().text_color(palette.muted);
                let editor = ui.textarea(text).w_fill().multiline(4);
                if focus {
                    editor.autofocus();
                }
            }
            Self::Runs(runs) => {
                ui.text(label).font_semibold().text_color(palette.ink);
                show_runs(ui, runs, palette, focus);
            }
            Self::Preserved => {}
        }
    }

    fn apply(&self, node: &mut Value) {
        match self {
            Self::Plain(text) => optional_attr(node, "caption", text),
            Self::Runs(runs) => {
                if let Some(content) = node["attrs"]["captionContent"].as_array_mut() {
                    set_runs(content, runs);
                    let text: String = content
                        .iter()
                        .map(|leaf| {
                            if kind(leaf) == "hardBreak" {
                                "\n"
                            } else {
                                leaf["text"].as_str().unwrap_or_default()
                            }
                        })
                        .collect();
                    if text.trim().is_empty() {
                        node["attrs"]
                            .as_object_mut()
                            .expect("caption attrs")
                            .remove("captionContent");
                    }
                    optional_attr(node, "caption", text.trim());
                }
            }
            Self::Preserved => {}
        }
    }
}

impl VisualSize {
    fn from_node(node: &Value) -> Self {
        let width = node["attrs"]["width"]
            .as_str()
            .filter(|width| !width.is_empty())
            .map(str::to_owned)
            .or_else(|| {
                node["attrs"]["width"]
                    .as_u64()
                    .map(|width| format!("{width}px"))
            })
            .unwrap_or_else(|| "100%".to_owned());
        let align = match attr(node, "align") {
            "left" => "left",
            "right" => "right",
            _ => "center",
        };
        Self { width, align }
    }

    fn show(&mut self, ui: &mut Ui<'_>, palette: Palette, percent_only: bool) {
        ui.row().w_fill().gap(8).items_end().children(|ui| {
            ui.column().w_fill().gap(4).children(|ui| {
                ui.text("宽度").text_color(palette.muted).text_sm();
                ui.text_input(&mut self.width)
                    .w_fill()
                    .placeholder(if percent_only { "75%" } else { "75% 或 320px" });
            });
            ui.column().gap(4).children(|ui| {
                ui.text("对齐").text_color(palette.muted).text_sm();
                ui.select(
                    &mut self.align,
                    &[("left", "左对齐"), ("center", "居中"), ("right", "右对齐")],
                );
            });
        });
    }

    fn valid(&self, percent_only: bool) -> bool {
        let width = self.width.trim();
        if let Some(percent) = width.strip_suffix('%') {
            percent
                .parse::<f32>()
                .is_ok_and(|value| value > 0.0 && value <= 100.0)
        } else {
            !percent_only
                && width
                    .strip_suffix("px")
                    .unwrap_or(width)
                    .parse::<f32>()
                    .is_ok_and(|value| value.is_finite() && value > 0.0)
        }
    }

    fn apply(&self, node: &mut Value, initial: &Self) {
        if self.width != initial.width {
            node["attrs"]["width"] = json!(self.width.trim());
        }
        if self.align != initial.align {
            node["attrs"]["align"] = json!(self.align);
        }
    }
}

fn runs(nodes: &[Value]) -> Option<Vec<Run>> {
    if nodes.len() > 64 {
        return None;
    }
    let runs: Vec<_> = nodes
        .iter()
        .enumerate()
        .filter_map(|(index, node)| {
            let text = node["text"].as_str()?.to_owned();
            let style = node["marks"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|mark| match kind(mark) {
                    "bold" => Some("粗体"),
                    "italic" => Some("斜体"),
                    "underline" => Some("下划线"),
                    "strike" => Some("删除线"),
                    "highlight" => Some("高亮"),
                    "link" => Some("链接"),
                    "code" => Some("代码"),
                    "textColor" => Some("文字颜色"),
                    "conceal" => Some("隐藏文字"),
                    _ => None,
                })
                .collect::<Vec<_>>()
                .join(" · ");
            Some(Run { index, style, text })
        })
        .collect();
    (!runs.is_empty()).then_some(runs)
}

fn show_runs(ui: &mut Ui<'_>, runs: &mut [Run], palette: Palette, focus: bool) {
    for (index, run) in runs.iter_mut().enumerate() {
        ui.key(run.index, |ui| {
            let label = if run.style.is_empty() {
                "文字"
            } else {
                &run.style
            };
            field(ui, label, &mut run.text, palette, focus && index == 0);
        });
    }
}

fn set_runs(nodes: &mut Vec<Value>, runs: &[Run]) {
    for run in runs.iter().rev() {
        if run.text.is_empty() {
            nodes.remove(run.index);
        } else {
            nodes[run.index]["text"] = json!(run.text);
        }
    }
}

pub(super) fn task(block: &Block, path: &[usize], checked: bool) -> Option<RichAction> {
    rewrite_node(block, path, |item| item["attrs"]["checked"] = json!(checked))
}

fn newline(raw: &str) -> &'static str {
    if raw.contains("\r\n") { "\r\n" } else { "\n" }
}

fn replacement(range: Range<usize>, node: &Value, newline: &str) -> RichAction {
    let authored = authored_block(node);
    let replacement = if newline == "\r\n" {
        authored.replace('\n', newline)
    } else {
        authored
    };
    RichAction::Replace { range, replacement }
}

pub(super) fn rewrite_node(
    block: &Block, path: &[usize], change: impl FnOnce(&mut Value),
) -> Option<RichAction> {
    let original = block.node.as_ref()?;
    let mut tree = original.clone();
    change(at_mut(&mut tree, path)?);
    (tree != *original).then(|| RichAction::RewriteBlock {
        range: block.range.clone(),
        path: path.to_vec(),
        expected: original.clone(),
        replacement: Some(tree),
    })
}

pub(super) fn remove_node(block: &Block, path: &[usize]) -> Option<RichAction> {
    let Some((&index, parent)) = path.split_last() else {
        return Some(RichAction::RewriteBlock {
            range: block.range.clone(),
            path: Vec::new(),
            expected: block.node.clone()?,
            replacement: None,
        });
    };
    rewrite_node(block, parent, |node| {
        if let Some(items) = node["content"].as_array_mut().filter(|items| index < items.len()) {
            items.remove(index);
        }
    })
}

pub(super) fn photo_picker() -> cpui::FileDialog {
    cpui::FileDialog::open_file().filter(
        "图片",
        &["png", "jpg", "jpeg", "gif", "webp", "bmp", "ico", "svg"],
    )
}

pub(super) fn photo_source(path: &Path, document_path: Option<&Path>) -> String {
    let path = document_path
        .and_then(Path::parent)
        .and_then(|base| path.strip_prefix(base).ok())
        .unwrap_or(path);
    path.to_string_lossy().replace('\\', "/")
}

fn description_dialog(ui: &mut Ui<'_>, p: Palette, title: &str, draft: &mut String) -> Option<bool> {
    let help = "用于屏幕阅读器和图片无法显示时。可见图注可在图片下方编辑。";
    let font = ui.theme().font_size;
    let width = (ui.window_size().0 - 40.).clamp(1., 440.);
    let lines = (ui.measure_text(cpui::Font::ui(font), help) / (width - 50.).max(1.)).ceil();
    let height = 50. + 28. + 10. + lines * font * 1.6 + 18. + 38. + 18. + 35.;
    let mut theme = ui.theme();
    theme.scrim = cpui::Color::hex(0).alpha(0.30);
    theme.radius_lg = 12.;
    theme.border_strong = p.border;
    ui.with_theme(theme, |ui| {
        ui.dialog(FORM_DIALOG).title(title).frame(width, height).children(|ui| {
            ui.scroll().w_fill().h_fill().p(24).gap(18).children(|ui| {
                let close = ui.column().w_fill().gap(10).children(|ui| {
                    let close = ui.row().w_fill().h(28).items_center().children(|ui| {
                        ui.text(title).text_size(18).font_bold().w_fill();
                        ui.button("关闭").icon(cpui::IconName::Close).icon_only().ghost()
                            .metrics(26., 0., 4., 13., 18.).tooltip("关闭 (Esc)").clicked()
                    });
                    ui.text(help).text_color(p.muted).w_fill().line_height(font * 1.6);
                    close
                });
                let enter = ui.text_input(draft).aria_label(title).placeholder("描述图片内容")
                    .w_fill().h(38).autofocus().submitted();
                ui.row().w_fill().justify_end().gap(8).children(|ui| {
                    let cancel = ui.button("取消").outline().metrics(35., 15., 6., font, 14.).clicked();
                    let save = ui.button("保存").primary().metrics(35., 15., 6., font, 14.).clicked();
                    if close || cancel { Some(false) } else if enter || save { Some(true) } else { None }
                })
            })
        }).flatten()
    })
}

fn field(ui: &mut Ui<'_>, label: &str, value: &mut String, palette: Palette, focus: bool) {
    ui.text(label).text_sm().text_color(palette.muted);
    let input = ui.text_input(value).aria_label(label).w_fill();
    if focus {
        input.autofocus();
    }
}

pub(super) fn set_text(node: &mut Value, text: &str) {
    if text.is_empty() {
        if let Some(node) = node.as_object_mut() {
            node.remove("content");
        }
        return;
    }
    let is_code = kind(node) == "codeBlock";
    match node["content"]
        .as_array_mut()
        .and_then(|content| content.first_mut())
    {
        Some(first) if kind(first) == "text" && !is_code => first["text"] = json!(text),
        _ => node["content"] = json!([{"type":"text","text":text}]),
    }
}

fn optional_attr(node: &mut Value, name: &str, value: &str) {
    if value.is_empty() {
        if let Some(attrs) = node["attrs"].as_object_mut() {
            attrs.remove(name);
        }
    } else {
        node["attrs"][name] = json!(value);
    }
}

fn at<'a>(mut node: &'a Value, path: &[usize]) -> Option<&'a Value> {
    for index in path {
        node = children(node).get(*index)?;
    }
    Some(node)
}

fn at_mut<'a>(mut node: &'a mut Value, path: &[usize]) -> Option<&'a mut Value> {
    for index in path {
        node = node["content"].as_array_mut()?.get_mut(*index)?;
    }
    Some(node)
}

#[cfg(test)]
mod tests {
    use super::*;
    use noteboard_document::{Document, Format};

    fn apply(doc: &mut Document, patch: Option<RichAction>) {
        match patch {
            Some(RichAction::Replace { range, replacement }) => {
                doc.replace(range, &replacement).unwrap();
            }
            Some(RichAction::RewriteBlock { range, expected, replacement, .. }) => {
                doc.rewrite_rich_block(range, &expected, replacement).unwrap();
            }
            _ => panic!("expected semantic replacement"),
        }
    }

    #[test]
    fn mixed_inline_edit_preserves_marks_formula_and_adjacent_blocks() {
        let source = "上方\r\n\r\n开头 **加粗** 与 $x^2$\r\n\r\n下方\r\n";
        let mut doc = Document::open(Format::Markdown, source);
        let block = &doc.block_slice()[1];
        let mut edit = Form::for_block(block, &source[block.range.clone()]).unwrap();
        let Fields::Runs(runs) = &mut edit.fields else {
            panic!("expected separate text runs")
        };
        runs.iter_mut().find(|run| run.text == "加粗").unwrap().text = "改动".into();
        apply(&mut doc, edit.patch());
        let node = doc.block_slice()[1].node.as_ref().unwrap();
        let changed = children(node)
            .iter()
            .find(|node| node["text"] == "改动")
            .unwrap();
        assert_eq!(changed["marks"][0]["type"], "bold");
        assert!(
            children(node)
                .iter()
                .any(|node| kind(node) == "mathInline" && node["attrs"]["latex"] == "x^2")
        );
        let inline = children(node)
            .iter()
            .position(|node| kind(node) == "mathInline")
            .unwrap();
        let block = &doc.block_slice()[1];
        let formula = rewrite_node(block, &[inline], |node| node["attrs"]["latex"] = json!("x^3"));
        apply(&mut doc, formula);
        let edited = doc.block_slice()[1].node.as_ref().unwrap();
        assert_eq!(children(edited)[inline]["attrs"]["latex"], "x^3");
        assert!(
            children(edited)
                .iter()
                .any(|child| child["text"] == "改动" && child["marks"][0]["type"] == "bold")
        );
        assert!(
            doc.source().starts_with("上方\r\n\r\n") && doc.source().ends_with("\r\n\r\n下方\r\n")
        );
    }

    #[test]
    fn image_description_submits_from_the_focused_field_and_keeps_the_caption() {
        use crate::palette::ThemeName;
        use cpui::{App, Context, Key, Offscreen};
        struct Editor(Form, Option<RichAction>);
        impl App for Editor {
            fn ui(&mut self, ui: &mut Ui<'_>) {
                if self.1.is_none() {
                    if !ui.is_dialog_open(FORM_DIALOG) { ui.open_dialog(FORM_DIALOG); }
                    self.1 = self.0.show(ui, ThemeName::ChenGuang.palette(), None);
                }
            }
        }
        let source = authored_block(&json!({"type":"image","attrs":{"src":"photo.png","caption":"图 1"}}));
        let mut doc = Document::open(Format::Markdown, &source);
        let form = Form::image_description(&doc.block_slice()[0], &source, vec![]).unwrap();
        let mut app = Editor(form, None);
        let mut context = Context::new(ThemeName::ChenGuang.theme());
        let mut target = Offscreen::new(720., 520., 1.).unwrap();
        for _ in 0..3 { context.frame(&mut target, &mut app); }
        context.input.text = "  清晨的山谷  ".into();
        context.frame(&mut target, &mut app);
        context.input.keys.push(Key::Enter);
        context.frame(&mut target, &mut app);
        apply(&mut doc, app.1);
        let attrs = &doc.block_slice()[0].node.as_ref().unwrap()["attrs"];
        assert_eq!(attrs["alt"], "清晨的山谷");
        assert_eq!(attrs["caption"], "图 1");
    }

    #[test]
    fn image_path_edit_preserves_styled_caption_and_display_attributes() {
        let original = json!({"type":"image","attrs":{
            "src":"a.webp", "alt":"观测", "width":"80%", "align":"right", "caption":"原说明",
            "captionContent":[{"type":"text","text":"原说明","marks":[{"type":"italic"}]}]
        }});
        let source = authored_block(&original);
        let mut doc = Document::open(Format::Markdown, &source);
        let block = &doc.block_slice()[0];
        let mut edit = Form::for_block(block, &source).unwrap();
        let Fields::Image { source, .. } = &mut edit.fields else {
            panic!("expected image fields")
        };
        *source = "图像资料/现状.webp".into();
        apply(&mut doc, edit.patch());
        let attrs = &doc.block_slice()[0].node.as_ref().unwrap()["attrs"];
        assert_eq!(attrs["src"], "图像资料/现状.webp");
        for field in ["width", "align", "alt", "caption", "captionContent"] {
            assert_eq!(attrs[field], original["attrs"][field]);
        }
    }

    #[test]
    fn task_toggle_keeps_nested_labels_and_link_targets() {
        let source = "- [ ] [任务描述](https://example.test)\n  - [x] 已完成的子项\n\n下段";
        let mut doc = Document::open(Format::Markdown, source);
        let original = doc.block_slice()[0].clone();
        let mut wanted = original.node.clone().unwrap();
        let item = &mut wanted["content"][0];
        item["attrs"]["checked"] = json!(true);
        apply(&mut doc, task(&original, &[0], true));
        let node = doc.block_slice()[0].node.as_ref().unwrap();
        assert_eq!(node, &wanted);
        assert!(doc.source().ends_with("\n\n下段"));
    }
}
