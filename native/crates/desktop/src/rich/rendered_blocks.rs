use super::{
    Draw, RichAction,
    assets::{self, Key, Preview, Rendition},
    attr,
    diagram_look::{self, Look},
    diagrams, editing, infographic, parse_color, theme, viewer,
};
use crate::{Palette, diagram_templates, file_preview::Viewport, source::embedded::Decorations};
use cpui::{CursorIcon, IconName, Key as InputKey, Style, Ui};
use noteboard_document::{Document, SemanticAnchor};
use serde_json::{Value, json};
use std::sync::Arc;

const HEADER: f32 = 34.0;
/// Rendered diagrams share the code block's frame: one surface, a 10 px outline and a header
/// that sits inside it, so the outline and corners stay visible all the way round.
const FRAME_RADIUS: f32 = 10.0;

pub(super) struct Draft {
    pub(super) block: usize,
    pub(super) path: Vec<usize>,
    pub(super) text: String,
    pub(super) inline: Option<super::selection::FormulaEditor>,
    pub(super) was_focused: bool,
    pub(super) input_handoff: bool,
    composing: bool,
    kind: Source,
    pending: Option<(usize, bool)>,
    height: f32,
    resize: Option<(f32, f32)>,
    decorations: Option<Box<Decorations>>,
    preview: Option<Arc<Rendition>>,
}

impl Draft {
    fn new(at: &SemanticAnchor, start: usize, kind: Source, source: &str) -> Self {
        Self {
            block: at.block_index,
            path: at.path.clone(),
            text: source.into(),
            inline: None,
            was_focused: false,
            input_handoff: false,
            composing: false,
            kind,
            pending: Some((start, false)),
            height: 0.0,
            resize: None,
            decorations: None,
            preview: None,
        }
    }

    pub(super) fn inserted_math(at: &SemanticAnchor, start: usize) -> Self {
        Self::new(at, start, Source::Math, "")
    }

    pub(super) fn is_diagram(&self) -> bool {
        self.kind != Source::Math
    }

    pub(super) fn changed(&self, document: &Document) -> bool {
        document.block_slice().get(self.block).and_then(|block| self.node(block))
            .is_none_or(|node| attr(node, self.kind.field()) != self.text)
    }

    pub(super) fn open(document: &Document, at: &SemanticAnchor) -> Option<Self> {
        let node = document.rich_subtree_node(at)?;
        let kind = Source::of(node)?;
        let source = attr(node, kind.field());
        let mut draft = Self::new(at, document.block_slice()[at.block_index].range.start, kind, source);
        if super::kind(node) == "mathInline" {
            draft.inline = Some(super::selection::FormulaEditor::new(source));
        }
        Some(draft)
    }

    fn node<'a>(&self, block: &'a noteboard_document::Block) -> Option<&'a Value> {
        block.node.as_ref()
            .and_then(|root| self.path.iter().try_fold(root, |node, &i| super::children(node).get(i)))
            .filter(|node| Source::of(node) == Some(self.kind)
                && self.inline.is_some() == (super::kind(node) == "mathInline"))
    }

    pub(super) fn commit(&self, document: &Document) -> Result<Option<RichAction>, String> {
        let block = document.block_slice().get(self.block).ok_or("编辑中的块已变化")?;
        let node = self.node(block).ok_or("编辑中的块已变化")?;
        if attr(node, self.kind.field()) == self.text {
            return Ok(None);
        }
        self.rewrite(block, self.kind.field()).map(Some).ok_or_else(|| "无法更新块源码".into())
    }

    // Markdown may normalize default attributes on a successful rewrite. Resolve the same
    // positioned node and verify the committed source rather than the serialized tree.
    pub(super) fn acknowledge(&mut self, blocks: &[noteboard_document::Block]) -> bool {
        let Some((start, history)) = self.pending.take() else {
            return false;
        };
        let Some(node) = blocks
            .get(self.block)
            .filter(|block| block.range.start == start)
            .and_then(|block| self.node(block))
        else {
            return false;
        };
        let source = attr(node, self.kind.field());
        if history && self.text != source {
            self.text = source.into();
            if let Some(editor) = &mut self.inline {
                *editor = super::selection::FormulaEditor::new(source);
            }
        }
        self.text == source
    }

    pub(super) fn publish(&mut self, block: &noteboard_document::Block) -> Option<RichAction> {
        let action = self.rewrite(block, "latex")?;
        self.pending = Some((block.range.start, false));
        Some(action)
    }

    pub(super) fn track_history(&mut self, block: &noteboard_document::Block) {
        self.pending = Some((block.range.start, true));
    }

    fn rewrite(&self, block: &noteboard_document::Block, field: &str) -> Option<RichAction> {
        editing::rewrite_node(block, &self.path, |node| {
            if attr(node, field) != self.text {
                node["attrs"][field] = json!(self.text);
            }
        })
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Source {
    Math,
    Mermaid,
    PlantUml,
    Infographic,
}

impl Source {
    fn of(node: &Value) -> Option<Self> {
        match super::kind(node) {
            "mathBlock" | "mathInline" => Some(Self::Math),
            "mermaidBlock" => Some(Self::Mermaid),
            "plantumlBlock" => Some(Self::PlantUml),
            "infographicBlock" => Some(Self::Infographic),
            _ => None,
        }
    }

    fn language(self) -> &'static str {
        match self {
            Self::Math => "latex",
            Self::Mermaid => "mermaid",
            Self::PlantUml => "plantuml",
            Self::Infographic => "infographic",
        }
    }

    fn field(self) -> &'static str {
        match self {
            Self::Math => "latex",
            _ => "code",
        }
    }

    fn edit_label(self) -> &'static str {
        match self {
            Self::Math => "编辑公式",
            Self::Mermaid => "编辑 Mermaid 图表源码",
            Self::PlantUml => "编辑 PlantUML 图表源码",
            Self::Infographic => "编辑信息图源码",
        }
    }

    fn rows(self) -> u32 {
        match self {
            Self::Math => 4,
            Self::Infographic => 9,
            _ => 7,
        }
    }
}

impl Draw<'_, '_> {
    pub(super) fn math(&mut self, ui: &mut Ui<'_>, formula: &str, node: Option<&Value>) {
        let palette = self.content.palette;
        let alignment = node.map_or("", |node| attr(node, "textAlign"));
        let background = node.and_then(|node| parse_color(attr(node, "background")));
        let editing = self.is_editing_source();
        let block = ui.column().w_fill().px(10).py(8).rounded(4);
        let block = if let Some(background) = background {
            block.bg(background)
        } else {
            block
        };
        let (image_response, block) = block.children_with_response(|ui| {
            if editing {
                self.edit_source(ui, Source::Math);
            }
            let draft = self.source_draft.as_mut().filter(|_| editing);
            let (source, mut previous) = match draft {
                Some(draft) => (draft.text.as_str(), Some(&mut draft.preview)),
                None => (formula, None),
            };
            // The display-math raster includes two logical pixels of transparent padding.
            let display_margin = if self.content.presentation.math && !source.trim().is_empty() {
                (self.content.presentation.size - 2.0).max(0.0)
            } else { 0.0 };
            let preview = ui.column().w_fill().py(display_margin);
            let preview = match alignment {
                "left" => preview.items_start(),
                "right" => preview.items_end(),
                _ => preview.items_center(),
            };
            preview.children(|ui| {
                if !self.content.presentation.math {
                    let latex = match node.map(|node| attr(node, "delimiter")) {
                        Some("\\[") => format!("\\[\n{source}\n\\]"),
                        _ => format!("$$\n{source}\n$$"),
                    };
                    let latex = ui.text(latex).mono().text_color(palette.ink);
                    if self.content.read_only {
                        latex.selectable();
                    }
                    return None;
                }
                if source.trim().is_empty() {
                    if let Some(previous) = previous.take() {
                        *previous = None;
                    }
                    if !editing && !self.content.read_only {
                        ui.text("点击编辑公式").muted().text_sm();
                    }
                    return None;
                }
                let key = Key::Math(
                    source.into(),
                    true,
                    theme(palette),
                    self.content.dpi,
                );
                let mut rendered = assets::request(ui, key, true);
                // Keep the last image in place while the new formula is typeset. Switching
                // to a one-line loading label on every keypress moves the following text.
                if let Some(previous) = previous {
                    match &rendered {
                        Preview::Ready(image) => *previous = Some(image.clone()),
                        Preview::Pending => {
                            if let Some(image) = previous {
                                rendered = Preview::Ready(image.clone());
                            }
                        }
                        _ => *previous = None,
                    }
                }
                match rendered {
                    Preview::Ready(bitmap) => Some(image(ui, &bitmap, source, 420.0, 0.75)),
                    Preview::Pending => {
                        ui.text("正在渲染…").muted().text_sm();
                        None
                    }
                    Preview::Error(error) => {
                        ui.text(&error).text_color(palette.save_error).text_sm();
                        if !editing {
                            let latex = ui.text(source).mono().text_color(palette.muted);
                            if self.content.read_only {
                                latex.selectable();
                            }
                        }
                        None
                    }
                    Preview::Disabled => None,
                }
            })
        });
        if let Some(response) = &image_response {
            self.mount_handle_anchor(super::block_handle_view::Anchor::block(response.rect()));
        }
        if !editing && !self.content.read_only {
            if block.hovered() {
                ui.set_cursor(CursorIcon::Pointer);
            }
            if block.clicked() || image_response.is_some_and(|response| response.clicked()) {
                self.begin_source_at(ui, self.path.clone());
            }
        }
    }

    pub(super) fn diagram(&mut self, ui: &mut Ui<'_>, source: &str, language: &str) {
        let palette = self.content.palette;
        let language = language.to_ascii_lowercase();
        let font = self.content.presentation.diagram_font;
        let Some((key, label)) = diagrams::key(&language, source, palette, self.content.dpi, font) else {
            self.fenced_code(ui, source, &language, true);
            return;
        };
        let (kind, title) = match &key {
            Key::PlantUml(..) => (Source::PlantUml, label),
            Key::Infographic(..) => (Source::Infographic, "Infographic 信息图"),
            _ => (Source::Mermaid, label),
        };
        let online = diagrams::embedded_permission(ui, &key);
        let source_only = kind == Source::Mermaid && !self.content.presentation.mermaid;
        let editing = self.is_editing_source();
        if editing {
            ui.column()
                .w_fill()
                .rounded(FRAME_RADIUS)
                .border(1, palette.accent)
                .bg(palette.code_surface)
                .p(1)
                .children(|ui| self.edit_source(ui, kind));
            return;
        }
        let inset = self.corner_inset();
        let frame = ui
            .column()
            .w_fill()
            .p(1)
            .rounded(FRAME_RADIUS)
            .border(1, palette.border)
            .bg(palette.code_surface);
        let mut restyle = None;
        let edit = frame.children(|ui| {
            let empty = source.trim().is_empty();
            // PlantUML's header may use the existing cache. Network requests
            // go through the permission controls below it.
            let preview = if empty || source_only {
                Preview::Disabled
            } else {
                assets::request(ui, key.clone(), online.is_none())
            };
            let styled = kind == Source::Mermaid && !source_only && !self.content.read_only;
            let edit = ui
                .row()
                .w_fill()
                .h(HEADER)
                .pl(12)
                .pr(6.0 + inset)
                .justify_between()
                .items_center()
                .children(|ui| {
                    ui.text(title).text_size(12).font_semibold().text_color(
                        if kind == Source::Infographic {
                            palette.accent
                        } else {
                            palette.code_language
                        },
                    );
                    ui.row().gap(2).items_center().children(|ui| {
                        if let Preview::Ready(bitmap) = &preview {
                            let stem = key.diagram_stem().unwrap_or(title);
                            self.media_actions
                                .buttons(ui, bitmap, stem, self.content.path);
                            if viewer::enlarge(ui) {
                                *self.viewer =
                                    Some(viewer::Viewer::new(bitmap.clone(), title, stem));
                                ui.request_repaint();
                            }
                        }
                        if styled {
                            restyle = ui.key("diagram-look", |ui| look_menu(ui, source));
                        }
                        // Preview tools arrive asynchronously. Keep the edit
                        // target at the right edge with the same input identity.
                        !self.content.read_only && ui.key("diagram-edit", |ui| {
                            ui.button("编辑")
                                .icon(IconName::Edit)
                                .small()
                                .ghost()
                                .aria_label(kind.edit_label())
                                .tooltip(kind.edit_label())
                                .clicked()
                        })
                    })
                });
            ui.row().w_fill().px(12).children(|ui| {
                ui.row().w_fill().h(1).bg(palette.border.alpha(0.75)).children(|_| {});
            });
            if source_only {
                ui.column().w_fill().p(12).children(|ui| {
                    ui.text(source).mono().text_size(12).selectable();
                });
                return edit;
            }
            let preview = if let Some(online) = online.filter(|_| !empty) {
                ui.row()
                    .w_fill()
                    .px(12)
                    .pt(6)
                    .children(|ui| diagrams::request_embedded(ui, &key, &online))
            } else {
                preview
            };
            let (image_edit, body) = ui
                .column()
                .w_fill()
                .min_h(80)
                .px(16)
                .py(14)
                .rounded_b(FRAME_RADIUS - 1.)
                .items_center()
                .justify_center()
                .children_with_response(|ui| {
                    diagram_body(ui, kind, title, source, &key, &preview, palette, !self.content.read_only)
                });
            if !self.content.read_only && body.hovered()
                && !(kind == Source::Mermaid && matches!(preview, Preview::Ready(_)))
            {
                ui.set_cursor(CursorIcon::Pointer);
            }
            edit || body.double_clicked() || image_edit
        });
        if let Some(look) = restyle {
            self.restyle_diagram(source, look);
            ui.request_repaint();
        } else if edit {
            self.begin_source_at(ui, self.path.clone());
        }
    }

    /// Rewrites the diagram's front matter for `look`, in a native block or a Markdown fence.
    fn restyle_diagram(&mut self, source: &str, look: Look) {
        let restyled = diagram_look::with_look(source, look);
        if restyled == source {
            return;
        }
        *self.action = if self.block.node.is_some() {
            editing::rewrite_node(self.block, &self.path, |node| {
                node["attrs"]["code"] = json!(restyled);
            })
        } else {
            self.raw.find(source).filter(|_| !source.is_empty()).map(|at| {
                let start = self.block.range.start + at;
                RichAction::Replace {
                    range: start..start + source.len(),
                    replacement: restyled,
                }
            })
        };
    }

    fn is_editing_source(&self) -> bool {
        !self.content.read_only
            && self
                .source_draft
                .as_ref()
                .is_some_and(|draft| draft.block == self.index && draft.path == self.path)
    }

    pub(super) fn begin_inline_formula(&mut self, ui: &mut Ui<'_>, child: usize) {
        let path = self.path.iter().copied().chain([child]).collect();
        self.begin_source_at(ui, path);
    }

    fn begin_source_at(&mut self, ui: &mut Ui<'_>, path: Vec<usize>) {
        if self.content.read_only || !ui.input().preedit.is_empty() {
            return;
        }
        if self.block.node.is_none() {
            *self.action = Some(RichAction::Edit(self.block.range.clone()));
            return;
        }
        // Resolve after all mounted editors have consumed this frame's input, in either draw order.
        *self.action = Some(RichAction::BeginSource(SemanticAnchor {
            block_index: self.index,
            path,
            byte_in_value: 0,
        }));
        ui.request_repaint();
    }

    fn edit_source(&mut self, ui: &mut Ui<'_>, kind: Source) {
        let palette = self.content.palette;
        let inset = self.corner_inset();
        let diagram = kind != Source::Math;
        let Some(draft) = self.source_draft.as_mut() else {
            return;
        };
        let (save, cancel) = if diagram {
            let decision = ui
                .row()
                .w_fill()
                .h(HEADER)
                .px(10)
                .pr(10.0 + inset)
                .justify_between()
                .items_center()
                .children(|ui| {
                    ui.text(kind.edit_label())
                        .text_size(12)
                        .font_semibold()
                        .text_color(palette.muted);
                    ui.row().items_center().gap(4).children(|ui| {
                        if kind == Source::Infographic {
                            templates(ui, &mut draft.text);
                        }
                        let save = ui.button("完成").small().primary().clicked();
                        let cancel = ui.button("取消").small().ghost().clicked();
                        (save, cancel)
                    })
                });
            ui.column().w_fill().h(1).bg(palette.border);
            decision
        } else {
            (false, false)
        };
        let composing = !ui.input().preedit.is_empty();
        let was_composing = std::mem::replace(&mut draft.composing, composing);
        let remove = !was_composing && draft.text.trim().is_empty()
            && editing::empty_editor_delete(ui.input(), !diagram);
        let viewport = ui.window_size().1;
        let maximum = (viewport * 0.4).clamp(120.0, 480.0);
        let field = ui.column().w_fill().px(12).py(10);
        let field = if diagram {
            field
        } else {
            field.rounded(6).border(1, palette.accent).bg(palette.code_surface)
        };
        let editor = field.children(|ui| {
            let editor = ui
                .textarea(&mut draft.text)
                .unframed()
                .mono()
                .w_fill()
                .multiline(kind.rows())
                .aria_label(if diagram { kind.edit_label() } else { "块公式源码" })
                .autofocus()
                .submit_on_command_enter();
            let editor = if diagram {
                editor
            } else {
                editor
                    .shared_history()
                    .auto_height(draft.height.min(viewport * 0.75), maximum - 20.0)
            };
            let response = editor.response();
            let style = draft.decorations.get_or_insert_with(Default::default);
            ui.decorate_input(&response, |value, selection| {
                style.update(kind.language(), value, selection, palette);
                (&style.foreground, &style.background)
            });
            response
        });
        let acquire_focus = std::mem::take(&mut draft.input_handoff);
        if acquire_focus {
            ui.focus(&editor);
        }
        let handed_off = acquire_focus
            && !editor.changed() && !ui.input().pressed
            && !ui.input().text.is_empty();
        if handed_off {
            draft.text.push_str(&ui.input().text);
        }
        let resize = !diagram && formula_resize(ui, draft, &editor, palette, viewport);
        let escape = super::cancelled_input(ui, &editor);
        let apply = editor.focused() && editor.submitted();
        let formula_blurred =
            !diagram && draft.was_focused && !editor.focused() && !composing && !resize
                && !ui.input().down;
        draft.was_focused |= editor.focused();
        if remove && (editor.focused() || acquire_focus) && draft.text.trim().is_empty() {
            *self.action = Some(RichAction::DeleteBoundaryNode {
                at: SemanticAnchor { block_index: draft.block, path: draft.path.clone(), byte_in_value: 0 },
                from: None,
            });
            ui.take_key(InputKey::Backspace);
            if !diagram {
                ui.take_key(InputKey::Delete);
            }
            self.source_draft.take();
            ui.request_repaint();
            return;
        }
        if !diagram {
            if let Some(action) = if editor.changed() || handed_off {
                draft.publish(self.block)
            } else {
                if editor.focused() && self.editor.formula_history_pressed(ui) {
                    draft.track_history(self.block);
                }
                None
            } {
                *self.action = Some(action);
                ui.request_repaint();
            }
            if !apply && !escape && !formula_blurred {
                return;
            }
            if apply || escape {
                self.editor
                    .leave_block_formula(self.index, self.path.clone());
            }
        } else if save || apply {
            if !composing {
                *self.action = Some(RichAction::FinishSource);
                ui.request_repaint();
            }
            return;
        } else if !cancel && !escape {
            return;
        }
        self.source_draft.take();
        ui.request_repaint();
    }
}

/// The style switch in a Mermaid header: the current look, and a menu of all three.
fn look_menu(ui: &mut Ui<'_>, source: &str) -> Option<Look> {
    let current = diagram_look::look_of(source);
    let trigger = ui
        .button(current.label())
        .small()
        .ghost()
        .menu_chevron()
        .aria_label(format!("图表样式：{}", current.label()))
        .tooltip("图表样式")
        .response();
    ui.dropdown_menu(&trigger)
        .children(|ui| {
            let mut chosen = None;
            for look in Look::ALL {
                if ui
                    .menu_item(look.label())
                    .description(look.description())
                    .choice(look == current)
                    .clicked()
                {
                    chosen = Some(look);
                }
            }
            chosen.filter(|&look| look != current)
        })
        .flatten()
}

fn formula_resize(
    ui: &mut Ui<'_>,
    draft: &mut Draft,
    editor: &cpui::Response,
    palette: Palette,
    viewport: f32,
) -> bool {
    let grip = ui
        .row()
        .w_fill()
        .pt(4)
        .justify_between()
        .items_center()
        .children(|ui| {
            ui.text("Enter 换行 · Ctrl+Enter 完成")
                .text_size(11)
                .text_color(palette.muted);
            ui.canvas(14.0, 13.0).paint(|p| {
                p.line((5.0, 9.0), (11.0, 3.0), 1.0, palette.muted);
                p.line((8.0, 10.0), (12.0, 6.0), 1.0, palette.muted);
            })
        });
    let input = ui.input();
    if grip.hovered()
        && input.pressed
        && let Some((_, y)) = input.pointer
    {
        draft.resize = Some((y, editor.rect().h));
    }
    let resizing = draft.resize.is_some();
    if grip.hovered() || resizing {
        ui.set_cursor(CursorIcon::ResizeVertical);
    }
    if let Some((from, original)) = draft.resize {
        let input = ui.input();
        if input.cancel || !(input.down || input.released) {
            draft.resize = None;
        } else if let Some((_, y)) = input.pointer {
            draft.height = (original + y - from).clamp(0.0, viewport * 0.75);
            if input.released {
                draft.resize = None;
            }
            ui.request_repaint();
        }
        if !editor.focused() {
            ui.focus(editor);
        }
    }
    resizing
}

fn templates(ui: &mut Ui<'_>, text: &mut String) {
    let button = ui.button("载入预设模板").ghost().small().response();
    ui.dropdown_menu(&button).children(|ui| {
        for template in diagram_templates::templates() {
            if ui.menu_item(&template.label).clicked() {
                text.clone_from(&template.source);
            }
        }
    });
}

fn image(
    ui: &mut Ui<'_>,
    bitmap: &Arc<Rendition>,
    title: &str,
    max_height: f32,
    max_scale: f32,
) -> cpui::Response {
    let (w, h) = bitmap.logical_size;
    let scale = (ui.available_width().max(1.0) / w)
        .min(max_height / h)
        .min(max_scale);
    ui.image(&bitmap.bitmap)
        .size(w * scale, h * scale)
        .alt(title)
        .response()
}

fn diagram_body(
    ui: &mut Ui<'_>,
    kind: Source,
    title: &str,
    source: &str,
    key: &Key,
    preview: &Preview,
    palette: Palette,
    editable: bool,
) -> bool {
    if source.trim().is_empty() {
        ui.text(format_args!("空{title}"))
            .text_color(palette.muted)
            .text_sm();
        return false;
    }
    if kind == Source::Infographic {
        match infographic::show(ui, source, palette) {
            Err(error) => diagram_error(ui, source, &error, palette),
            Ok(()) => {
                if let Preview::Error(error) = preview {
                    ui.text(format_args!("无法生成整图：{error}"))
                        .muted()
                        .text_sm();
                }
            }
        }
        return false;
    }
    match preview {
        Preview::Ready(bitmap) if kind == Source::Mermaid => inline_mermaid(ui, bitmap, title, editable),
        Preview::Ready(bitmap) => image(ui, bitmap, title, 520.0, 1.0).double_clicked(),
        Preview::Pending => {
            ui.text("渲染中").muted().text_sm();
            false
        }
        Preview::Disabled => {
            ui.text("启用在线预览后显示图表").muted().text_sm();
            false
        }
        Preview::Error(error) => {
            diagram_error(ui, source, error, palette);
            if ui.button("重试预览").ghost().small().clicked() {
                assets::retry(key);
                ui.request_repaint();
            }
            false
        }
    }
}

fn inline_mermaid(ui: &mut Ui<'_>, image: &Arc<Rendition>, title: &str, editable: bool) -> bool {
    let width = ui.available_width().max(1.0);
    let (image_width, image_height) = image.logical_size;
    // Tall flowcharts can use the normal document scroll. Limit their footprint
    // to roughly a portrait sheet, even on a very wide monitor.
    let height_limit = (width * 1.6).clamp(520., 1120.);
    let height = ((width / image_width).min(1.) * image_height).min(height_limit);
    // This local viewing transform leaves the document's block height and its source alone.
    let (mut viewport, mut drag) = ui.local("mermaid-viewport", || (Viewport::with_fit_inset(0.), None));
    viewport.set_geometry((width, height), image.logical_size);
    let rect = viewport.rect();
    let canvas = ui
        .container(Style::stack().size(width, height).overflow_hidden())
        .children(|ui| {
            assets::mermaid_detail::draw(ui, image, rect, (width, height), None);
            ui.canvas(width, height).aria_label(title).paint(|_| {})
        });
    if editable && canvas.hovered() && !viewport.can_pan() {
        ui.set_cursor(CursorIcon::Pointer);
    }
    let changed = viewer::diagram_input(ui, &canvas, &mut viewport, &mut drag, false);
    ui.local_mut("mermaid-viewport", || (viewport, drag), |state| *state = (viewport, drag));
    if changed {
        ui.request_repaint();
    }
    canvas.double_clicked()
}

fn diagram_error(ui: &mut Ui<'_>, source: &str, error: &str, palette: Palette) {
    ui.text(error)
        .w_fill()
        .text_color(palette.save_error)
        .text_sm()
        .selectable();
    ui.column()
        .w_fill()
        .p(8)
        .bg(palette.bg)
        .rounded(4)
        .children(|ui| {
            ui.text(source)
                .w_fill()
                .mono()
                .text_size(11)
                .text_color(palette.muted)
                .selectable();
        });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        format::{FileFormat, FileKind},
        palette::ThemeName,
        rich::handle_rich_action,
        tab::{Note, Tab},
    };
    use cpui::{App, Context, Offscreen, Shortcut};
    use noteboard_document::authored_block;
    use std::time::{Duration, Instant};

    struct Pane {
        tab: Tab,
        version: u64,
        theme: ThemeName,
    }

    impl Pane {
        fn new(source: &str) -> Self {
            Self::with_format(FileKind::Markdown, source)
        }

        fn with_format(kind: FileKind, source: &str) -> Self {
            let mut tab = Tab::draft(1, FileFormat::draft(kind));
            let loaded = tab.ready_mut().unwrap();
            loaded.source.replace(0..0, source);
            loaded.sync_note().unwrap();
            Self { tab, version: 0, theme: ThemeName::ChenGuang }
        }

        fn note(&self) -> &Note {
            self.tab.ready().unwrap().note.as_ref().unwrap()
        }
    }

    impl App for Pane {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            let loaded = self.tab.ready_mut().unwrap();
            let note = loaded.note.as_mut().unwrap();
            let revision = loaded.source.revision();
            let caret = loaded.source.caret();
            let selection = loaded.source.selection();
            let action = note.view.show(
                ui,
                &note.document,
                revision,
                caret,
                if caret == selection.start { selection.end } else { selection.start },
                self.theme.palette(),
                620.,
                None,
            );
            let bindings = &note.view.editor.bindings;
            let action = action.or_else(|| {
                if bindings.pressed(ui, "edit.redo") {
                    Some(RichAction::History { redo: true })
                } else if bindings.pressed(ui, "edit.undo") {
                    Some(RichAction::History { redo: false })
                } else {
                    None
                }
            });
            if let Some(action) = action {
                handle_rich_action(loaded, action).unwrap();
                loaded.sync_note().unwrap();
                self.version += u64::from(loaded.source.revision() != revision);
                ui.request_repaint();
            }
        }
    }

    fn has_text(cx: &Context, text: &str) -> bool {
        cx.accessibility()
            .nodes
            .iter()
            .any(|(_, node)| node.value() == Some(text))
    }

    fn has_control(cx: &Context, label: &str) -> bool {
        cx.accessibility()
            .nodes
            .iter()
            .any(|(_, node)| node.label() == Some(label))
    }

    fn control_height(cx: &Context, label: &str) -> f64 {
        cx.accessibility()
            .nodes
            .iter()
            .find_map(|(_, node)| {
                (node.label() == Some(label))
                    .then(|| node.bounds())
                    .flatten()
            })
            .map_or(0., |bounds| bounds.y1 - bounds.y0)
    }

    fn click(cx: &mut Context, surface: &mut Offscreen, app: &mut Pane, name: &str) {
        let bounds = cx
            .accessibility()
            .nodes
            .iter()
            .find_map(|(_, node)| {
                (node.label() == Some(name) || node.value() == Some(name))
                    .then(|| node.bounds())
                    .flatten()
            })
            .unwrap_or_else(|| panic!("missing visible control {name:?}"));
        cx.input.pointer = Some((
            (bounds.x0 + bounds.x1) as f32 / 2.,
            (bounds.y0 + bounds.y1) as f32 / 2.,
        ));
        cx.input.pressed = true;
        cx.input.down = true;
        cx.frame(surface, app);
        cx.input.released = true;
        cx.input.down = false;
        cx.frame(surface, app);
        cx.frame(surface, app);
    }

    fn enter(cx: &mut Context, surface: &mut Offscreen, app: &mut Pane, text: &str) {
        cx.input.keys.push(InputKey::SelectAll);
        cx.frame(surface, app);
        cx.input.text = text.into();
        cx.frame(surface, app);
    }

    fn restore_caret(app: &mut Pane, caret: SemanticAnchor) {
        let loaded = app.tab.ready_mut().unwrap();
        let revision = loaded.source.revision();
        loaded.note.as_mut().unwrap().view.restore_selection(revision, (caret.clone(), caret));
    }

    #[test]
    fn empty_formula_hint_sits_midway_between_paragraphs() {
        for (width, scale, font_size) in [(800., 1., 16.), (408., 2., 23.)] {
            let mut app = Pane::new("前文\n\n$$\n\n$$\n\n后文");
            app.tab.ready_mut().unwrap().note.as_mut().unwrap().view.presentation.size = font_size;
            let mut cx = Context::new(ThemeName::ChenGuang.theme());
            let mut surface = Offscreen::new(width, 620., scale).unwrap();
            for _ in 0..4 {
                cx.frame(&mut surface, &mut app);
            }
            let tree = cx.accessibility();
            let hint = tree.nodes.iter().find_map(|(_, node)| {
                (node.value() == Some("点击编辑公式")).then(|| node.bounds()).flatten()
            }).expect("empty formula hint");
            let mut paragraphs: Vec<_> = tree.nodes.iter().filter_map(|(_, node)| {
                (node.label() == Some("正文段落")).then(|| node.bounds()).flatten()
            }).collect();
            assert_eq!(paragraphs.len(), 2);
            paragraphs.sort_by(|a, b| a.y0.total_cmp(&b.y0));
            let above = hint.y0 - paragraphs[0].y1;
            let below = paragraphs[1].y0 - hint.y1;
            assert!(above > 0. && below > 0. && (above - below).abs() <= 1., "{above} vs {below}");
        }
    }

    #[test]
    fn empty_code_requires_a_new_backspace_then_returns_to_the_previous_paragraph() {
        for (kind, fence) in [
            (FileKind::Markdown, "~~~rust\nx\n~~~".to_owned()),
            (FileKind::NoteBoard, authored_block(&json!({
                "type": "codeBlock", "attrs": {"language": "rust"},
                "content": [{"type": "text", "text": "x"}]
            }))),
        ] {
            let mut app = Pane::with_format(kind, &format!("前文\n\n{fence}\n\n后文"));
            let mut cx = Context::new(ThemeName::ChenGuang.theme());
            let mut surface = Offscreen::new(800., 620., 1.).unwrap();
            for _ in 0..3 {
                cx.frame(&mut surface, &mut app);
            }
            click(&mut cx, &mut surface, &mut app, "代码内容");
            cx.input.push_key(InputKey::End);
            cx.frame(&mut surface, &mut app);
            cx.input.push_key(InputKey::Backspace);
            cx.frame(&mut surface, &mut app);
            let empty = app.note().document.source().to_owned();
            let blocks = app.note().document.block_slice();
            assert_eq!(blocks.len(), 3, "{empty}");
            assert!(blocks[1].text.is_empty(), "{empty}");

            cx.input.push_key_event(InputKey::Backspace, true);
            cx.frame(&mut surface, &mut app);
            assert_eq!(app.note().document.source(), empty);
            cx.input.preedit = "ni".into();
            cx.input.push_key(InputKey::Backspace);
            cx.frame(&mut surface, &mut app);
            cx.input.preedit.clear();
            cx.input.push_key(InputKey::Backspace);
            cx.frame(&mut surface, &mut app);
            assert_eq!(app.note().document.source(), empty);

            cx.input.push_key(InputKey::Backspace);
            cx.frame(&mut surface, &mut app);
            assert_eq!(app.note().document.source(), "前文\n\n后文");
            assert!(cx.frame(&mut surface, &mut app).ime_area.is_some());
            cx.input.push_key_event(InputKey::Backspace, true);
            cx.frame(&mut surface, &mut app);
            assert_eq!(app.note().document.source(), "前文\n\n后文");

            for (shortcut, expected) in [
                (Shortcut::command('z'), empty.as_str()),
                (Shortcut::command('z').shift(), "前文\n\n后文"),
            ] {
                cx.input.push_shortcut(shortcut);
                cx.frame(&mut surface, &mut app);
                cx.frame(&mut surface, &mut app);
                assert_eq!(app.note().document.source(), expected);
            }
            cx.input.text = "新".into();
            cx.frame(&mut surface, &mut app);
            assert_eq!(app.note().document.source(), "前文新\n\n后文");
        }
    }

    #[test]
    fn deleting_an_empty_diagram_draft_undoes_to_the_saved_diagram() {
        for (kind, source) in [
            (FileKind::Markdown, "~~~mermaid\ngraph LR\nA-->B\n~~~".to_owned()),
            (FileKind::NoteBoard, authored_block(&json!({
                "type": "infographicBlock", "attrs": {"code": "infographic list-row-simple-horizontal-arrow"}
            }))),
        ] {
            let original = format!("前文\n\n{source}\n\n后文");
            let mut app = Pane::with_format(kind, &original);
            let loaded = app.tab.ready_mut().unwrap();
            handle_rich_action(loaded, RichAction::BeginSource(SemanticAnchor::block(1))).unwrap();
            let mut cx = Context::new(ThemeName::ChenGuang.theme());
            let mut surface = Offscreen::new(800., 620., 1.).unwrap();
            for _ in 0..3 {
                cx.frame(&mut surface, &mut app);
            }
            enter(&mut cx, &mut surface, &mut app, "");
            cx.input.push_key(InputKey::Backspace);
            cx.frame(&mut surface, &mut app);
            assert_eq!(app.note().document.source(), original);
            assert!(app.note().view.source_draft.as_ref().unwrap().text.is_empty());

            cx.input.push_key(InputKey::Backspace);
            cx.frame(&mut surface, &mut app);
            assert_eq!(app.note().document.source(), "前文\n\n后文");
            assert!(app.note().view.source_draft.is_none());
            assert!(cx.frame(&mut surface, &mut app).ime_area.is_some());
            cx.input.push_shortcut(Shortcut::command('z'));
            cx.frame(&mut surface, &mut app);
            assert_eq!(app.note().document.source(), original);
        }
    }

    #[test]
    fn immediate_backspace_removes_empty_block_formula_and_restores_writing_focus() {
        for (source, opener, expected) in [
            ("前文\n\n后文", "$$", "前文新\n\n后文"),
            ("", "￥￥", "新"),
        ] {
            let mut app = Pane::new(source);
            let mut cx = Context::new(ThemeName::ChenGuang.theme());
            let mut surface = Offscreen::new(800., 620., 1.).unwrap();
            let start = if source.is_empty() {
                SemanticAnchor::block(0)
            } else {
                app.note().document.rich_block_text_range(0).unwrap().1
            };
            restore_caret(&mut app, start);
            cx.frame(&mut surface, &mut app);
            if !source.is_empty() {
                cx.input.push_key(InputKey::Enter);
                cx.frame(&mut surface, &mut app);
                cx.frame(&mut surface, &mut app);
            }
            cx.input.text = opener.into();
            cx.frame(&mut surface, &mut app);
            cx.input.push_key(InputKey::Enter);
            cx.frame(&mut surface, &mut app);
            let formula = app.note().document.source().to_owned();
            assert!(app.note().view.source_draft.is_some(), "{formula}");
            cx.input.push_key(InputKey::Backspace);
            cx.frame(&mut surface, &mut app);
            let removed = app.note().document.source().to_owned();
            assert!(!removed.contains("$$"), "{removed}");
            assert!(cx.frame(&mut surface, &mut app).ime_area.is_some());
            for (key, shortcut, expected) in [
                (InputKey::Undo, Shortcut::command('z'), &formula),
                (InputKey::Redo, Shortcut::command('z').shift(), &removed),
            ] {
                cx.input.keys.push(key);
                cx.input.shortcuts.push(shortcut);
                cx.frame(&mut surface, &mut app);
                cx.frame(&mut surface, &mut app);
                assert_eq!(app.note().document.source(), expected);
            }
            cx.input.text = "新".into();
            cx.frame(&mut surface, &mut app);
            assert_eq!(app.note().document.source(), expected);
        }
    }

    #[test]
    fn enter_at_a_folded_heading_start_keeps_the_heading_and_follows_the_blank() {
        let heading = authored_block(&json!({
            "type":"heading", "attrs":{"level":2,"textAlign":"center"},
            "content":[{"type":"text","text":"标题","marks":[{"type":"bold"}]}]
        }));
        let source = format!("{heading}\n\n节内正文\n\n## 下一节");
        let mut app = Pane::new(&source);
        let mut cx = Context::new(ThemeName::ChenGuang.theme());
        let mut surface = Offscreen::new(800., 620., 1.).unwrap();
        let loaded = app.tab.ready_mut().unwrap();
        let note = loaded.note.as_mut().unwrap();
        note.view.heading_folds.toggle(&note.document, 0);
        let start = note.document.rich_block_text_range(0).unwrap().0;
        restore_caret(&mut app, start.clone());
        cx.frame(&mut surface, &mut app);
        cx.input.push_key(InputKey::Enter);
        cx.frame(&mut surface, &mut app);
        assert!(cx.frame(&mut surface, &mut app).ime_area.is_some());
        let note = app.note();
        assert!(note.document.source().ends_with(&source));
        assert!(note.view.heading_folds.is_hidden(2));
        let blank = SemanticAnchor::block(0);
        assert_eq!(note.view.editor.selection(), Some(&(blank.clone(), blank.clone())));
        let inserted = note.document.source().to_owned();
        for (key, shortcut, expected, caret) in [
            (InputKey::Undo, Shortcut::command('z'), &source, start),
            (InputKey::Redo, Shortcut::command('z').shift(), &inserted, blank),
        ] {
            cx.input.keys.push(key);
            cx.input.shortcuts.push(shortcut);
            cx.frame(&mut surface, &mut app);
            cx.frame(&mut surface, &mut app);
            assert_eq!(app.note().document.source(), expected);
            assert_eq!(app.note().view.editor.selection(), Some(&(caret.clone(), caret)));
            let section_body = if key == InputKey::Undo { 1 } else { 2 };
            assert!(app.note().view.heading_folds.is_hidden(section_body));
        }
    }

    #[test]
    fn paragraph_breaks_in_a_merged_cell_can_be_joined_in_both_directions() {
        let source = authored_block(&json!({"type":"table","content":[
            {"type":"tableRow","content":[
                {"type":"tableCell","attrs":{"colspan":2},"content":[{"type":"paragraph","content":[{"type":"text","text":"甲乙"}]}]},
                {"type":"tableCell","content":[{"type":"paragraph","content":[{"type":"text","text":"邻格"}]}]}
            ]}
        ]}));
        for (offset, key) in [(0, InputKey::Backspace), ("甲".len(), InputKey::Backspace), ("甲乙".len(), InputKey::Delete)] {
            let mut app = Pane::new(&source);
            let mut cx = Context::new(ThemeName::ChenGuang.theme());
            let mut surface = Offscreen::new(800., 620., 1.).unwrap();
            let cell = SemanticAnchor { block_index: 0, path: vec![0, 0], byte_in_value: 0 };
            let (mut start, _) = app.note().document.rich_subtree_text_range(&cell).unwrap();
            start.byte_in_value = offset;
            restore_caret(&mut app, start.clone());
            cx.frame(&mut surface, &mut app);
            cx.input.push_key(InputKey::Enter);
            cx.frame(&mut surface, &mut app);
            cx.frame(&mut surface, &mut app);
            let split = app.note().document.source().to_owned();
            assert_eq!(super::super::children(app.note().document.rich_subtree_node(&cell).unwrap()).len(), 2);
            if key == InputKey::Delete {
                let mut first = cell.clone();
                first.path.push(0);
                let end = app.note().document.rich_subtree_text_range(&first).unwrap().1;
                restore_caret(&mut app, end);
                cx.frame(&mut surface, &mut app);
            }
            cx.input.push_key(key);
            cx.frame(&mut surface, &mut app);
            assert!(cx.frame(&mut surface, &mut app).ime_area.is_some());
            let node = app.note().document.rich_subtree_node(&cell).unwrap();
            assert_eq!(node["attrs"]["colspan"], 2);
            assert_eq!(super::super::children(node).len(), 1);
            let (first, last) = app.note().document.rich_subtree_text_range(&cell).unwrap();
            assert_eq!(app.note().document.rich_selection_text(&first, &last).unwrap(), "甲乙");
            assert_eq!(app.note().view.editor.selection(), Some(&(start.clone(), start)));
            let joined = app.note().document.source().to_owned();
            for (key, shortcut, expected) in [
                (InputKey::Undo, Shortcut::command('z'), &split),
                (InputKey::Redo, Shortcut::command('z').shift(), &joined),
            ] {
                cx.input.keys.push(key);
                cx.input.shortcuts.push(shortcut);
                cx.frame(&mut surface, &mut app);
                cx.frame(&mut surface, &mut app);
                assert_eq!(app.note().document.source(), expected);
            }
            let mut next = cell.clone();
            next.path[1] = 1;
            let next_start = app.note().document.rich_subtree_text_range(&next).unwrap().0;
            restore_caret(&mut app, next_start);
            cx.frame(&mut surface, &mut app);
            cx.input.push_key(InputKey::Backspace);
            cx.frame(&mut surface, &mut app);
            assert_eq!(app.note().document.source(), joined);
        }
    }

    fn snapshot(surface: &Offscreen, name: &str) {
        let Some(dir) = std::env::var_os("NOTEBOARD_TEST_SNAPSHOT_DIR") else {
            return;
        };
        let frame = surface.snapshot();
        let rgba = frame.pixels.iter().flat_map(|p| {
            let [a, r, g, b] = p.to_be_bytes();
            [r, g, b, a]
        }).collect();
        image::RgbaImage::from_raw(frame.width, frame.height, rgba).unwrap()
            .save(std::path::PathBuf::from(dir).join(name)).unwrap();
    }

    #[test]
    fn saving_an_open_diagram_keeps_its_text_and_one_undo_step() {
        let source = authored_block(&json!({
            "type":"mermaidBlock","attrs":{"code":"graph LR\nA-->B"}
        }));
        let mut app = Pane::new(&source);
        let loaded = app.tab.ready_mut().unwrap();
        handle_rich_action(loaded, RichAction::BeginSource(SemanticAnchor::block(0))).unwrap();
        assert!(!loaded.pending_source_edit());
        loaded.note.as_mut().unwrap().view.source_draft.as_mut().unwrap().text =
            "graph LR\nA-->新节点".into();
        assert!(loaded.pending_source_edit() && loaded.edited());
        let saved = loaded.save_text().unwrap();
        assert!(saved.contains("新节点"));
        assert!(!loaded.pending_source_edit());
        assert!(loaded.source.undo());
        assert_eq!(loaded.source.text(), source);
    }

    #[test]
    fn diagram_edit_target_stays_under_the_pointer_as_the_preview_arrives() {
        let diagram = authored_block(&json!({
            "type":"mermaidBlock", "attrs":{"code":"graph LR\nA[开始]-->B[结束]"}
        }));
        let mut app = Pane::new(&diagram);
        let mut cx = Context::new(ThemeName::ChenGuang.theme());
        let mut surface = Offscreen::new(800., 620., 1.).unwrap();
        let edit_center = |cx: &Context| {
            let rect = cx.accessibility().nodes.iter().find_map(|(_, node)| {
                (node.label() == Some("编辑 Mermaid 图表源码")).then(|| node.bounds()).flatten()
            }).unwrap();
            ((rect.x0 + rect.x1) as f32 / 2., (rect.y0 + rect.y1) as f32 / 2.)
        };
        cx.frame(&mut surface, &mut app);
        let position = edit_center(&cx);
        cx.input.pointer = Some(position);
        cx.input.pressed = true;
        cx.input.down = true;
        let deadline = Instant::now() + Duration::from_secs(12);
        loop {
            cx.frame(&mut surface, &mut app);
            if has_control(&cx, "放大查看") {
                break;
            }
            assert!(Instant::now() < deadline, "Mermaid 预览未就绪");
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(edit_center(&cx), position);
        cx.input.released = true;
        cx.input.down = false;
        cx.frame(&mut surface, &mut app);
        assert!(app.note().view.source_draft.is_some());
    }

    #[test]
    fn switch_diagram_to_formula_and_back_keeps_focus_history_and_cancel() {
        let diagram = authored_block(&json!({
            "type":"mermaidBlock", "attrs":{"code":"graph LR\nA-->B","background":"#eeeeee"}
        }));
        let source = format!("{diagram}\n\n$$\nx^2\n$$\n\n后续正文。");
        let mut app = Pane::new(&source);
        let mut cx = Context::new(ThemeName::ChenGuang.theme());
        let mut surface = Offscreen::new(800., 620., 1.).unwrap();
        let deadline = Instant::now() + Duration::from_secs(12);
        while !has_control(&cx, "x^2") {
            assert!(Instant::now() < deadline, "公式位图未就绪");
            cx.frame(&mut surface, &mut app);
            std::thread::sleep(Duration::from_millis(10));
        }
        click(&mut cx, &mut surface, &mut app, "编辑 Mermaid 图表源码");
        let unfinished = "graph LR\nA[尚未写完";
        enter(&mut cx, &mut surface, &mut app, unfinished);
        assert_eq!(app.version, 0);
        click(&mut cx, &mut surface, &mut app, "x^2");
        assert!(has_control(&cx, "块公式源码"));
        assert_eq!(app.version, 1);
        let first = app.note().document.block_slice()[0].node.as_ref().unwrap();
        assert_eq!(attr(first, "code"), unfinished);
        assert_eq!(attr(first, "background"), "#eeeeee");
        enter(&mut cx, &mut surface, &mut app, "y+1");
        assert_eq!(app.version, 2);
        click(&mut cx, &mut surface, &mut app, "编辑 Mermaid 图表源码");
        assert_eq!(app.note().view.source_draft.as_ref().unwrap().text, unfinished);
        enter(&mut cx, &mut surface, &mut app, "这次放弃");
        click(&mut cx, &mut surface, &mut app, "取消");
        assert!(app.note().view.source_draft.is_none());
        assert_eq!(app.version, 2);
        assert_eq!(attr(app.note().document.block_slice()[1].node.as_ref().unwrap(), "latex"), "y+1");
        let loaded = app.tab.ready_mut().unwrap();
        handle_rich_action(loaded, RichAction::History { redo: false }).unwrap();
        assert_eq!(attr(loaded.note.as_ref().unwrap().document.block_slice()[0].node.as_ref().unwrap(), "code"), unfinished);
        handle_rich_action(loaded, RichAction::History { redo: false }).unwrap();
        assert_eq!(app.note().document.source(), source);
    }

    #[test]
    fn switch_diagram_to_prose_keeps_the_clicked_caret() {
        let diagram = authored_block(&json!({
            "type":"infographicBlock","attrs":{"code":"items: ["}
        }));
        let mut app = Pane::new(&format!("{diagram}\n\n后续正文。"));
        let mut cx = Context::new(ThemeName::ChenGuang.theme());
        let mut surface = Offscreen::new(800., 620., 1.).unwrap();
        cx.frame(&mut surface, &mut app);
        cx.frame(&mut surface, &mut app);
        click(&mut cx, &mut surface, &mut app, "编辑信息图源码");
        enter(&mut cx, &mut surface, &mut app, "items: [changed");
        click(&mut cx, &mut surface, &mut app, "正文段落");
        assert!(app.note().view.source_draft.is_none());
        assert_eq!(app.version, 1);
        cx.input.text = "追加".into();
        cx.frame(&mut surface, &mut app);
        assert!(app.note().document.source().trim_end().ends_with("后续正文。追加"));
        assert_eq!(attr(app.note().document.block_slice()[0].node.as_ref().unwrap(), "code"), "items: [changed");
    }

    #[test]
    fn switch_between_nested_sources_preserves_siblings_and_rejects_stale_paths() {
        let source = authored_block(&json!({"type":"blockquote","content":[
            {"type":"infographicBlock","attrs":{"code":"items: ["}},
            {"type":"paragraph","content":[{"type":"mathInline","attrs":{"latex":"z"}}]},
            {"type":"mermaidBlock","attrs":{"code":"graph LR"}}
        ]}));
        let mut app = Pane::new(&source);
        let loaded = app.tab.ready_mut().unwrap();
        let open = |path| RichAction::BeginSource(SemanticAnchor {
            block_index: 0, path, byte_in_value: 0,
        });
        handle_rich_action(loaded, open(vec![2])).unwrap();
        handle_rich_action(loaded, open(vec![0])).unwrap();
        let note = loaded.note.as_mut().unwrap();
        assert_eq!(note.document.source(), source);
        let draft = note.view.source_draft.as_mut().unwrap();
        draft.text = "items: []".into();
        draft.path = vec![9];
        assert!(handle_rich_action(loaded, open(vec![1, 0])).is_err());
        let draft = loaded.note.as_mut().unwrap().view.source_draft.as_mut().unwrap();
        assert_eq!(draft.text, "items: []");
        draft.path = vec![0];
        handle_rich_action(loaded, open(vec![1, 0])).unwrap();
        let note = loaded.note.as_mut().unwrap();
        let draft = note.view.source_draft.as_mut().unwrap();
        assert!(draft.acknowledge(note.document.block_slice()));
        assert!(draft.inline.is_some());
        assert_eq!(draft.text, "z");
        let children = super::super::children(note.document.block_slice()[0].node.as_ref().unwrap());
        assert_eq!(attr(&children[0], "code"), "items: []");
        assert_eq!(attr(&children[2], "code"), "graph LR");
    }

    #[test]
    fn switch_from_raw_panel_follows_block_after_new_paragraphs() {
        let mut app = Pane::new("原文\n\n$$\nx\n$$");
        let loaded = app.tab.ready_mut().unwrap();
        let range = loaded.note.as_ref().unwrap().document.block_slice()[0].range.clone();
        handle_rich_action(loaded, RichAction::Edit(range)).unwrap();
        let block = loaded.block.as_mut().unwrap();
        block.source.replace(0..0, "新增段落。\n\n");
        handle_rich_action(loaded, RichAction::BeginSource(SemanticAnchor::block(1))).unwrap();
        assert!(loaded.block.is_none());
        let note = loaded.note.as_ref().unwrap();
        let draft = note.view.source_draft.as_ref().unwrap();
        assert_eq!(draft.block, 2);
        assert_eq!(draft.text, "x");
        assert!(note.document.source().starts_with("新增段落。\n\n原文"));
    }

    #[test]
    fn mermaid_source_matches_brackets_and_cancel_keeps_the_original_diagram() {
        let code = "flowchart LR\n  A[收集想法] --> B[整理结构]\n  B --> C[写作与推导]\n  C --> D[导出分享]";
        let source = format!("{}\n\n后续正文。", authored_block(&json!({
            "type":"mermaidBlock", "attrs":{"code":code}
        })));
        for theme in [ThemeName::ChenGuang, ThemeName::HuPo, ThemeName::MoYe] {
            let mut app = Pane::new(&source);
            app.theme = theme;
            let mut cx = Context::new(theme.theme());
            let mut surface = Offscreen::new(800., 620., 1.5).unwrap();
            cx.frame(&mut surface, &mut app);
            cx.frame(&mut surface, &mut app);
            click(&mut cx, &mut surface, &mut app, "编辑 Mermaid 图表源码");
            cx.frame(&mut surface, &mut app);
            let draft = app.note().view.source_draft.as_ref().unwrap();
            assert_eq!(draft.decorations.as_ref().unwrap().background.len(), 2);
            snapshot(&surface, &format!("mermaid-source-{theme:?}.png"));
            cx.input.text = " extra".into();
            cx.frame(&mut surface, &mut app);
            click(&mut cx, &mut surface, &mut app, "取消");
            assert!(app.note().view.source_draft.is_none());
            assert_eq!(app.note().document.source(), source);
        }
    }

    #[test]
    fn infographic_source_recovers_from_errors_and_preserves_block_metadata() {
        let node =
            json!({"type":"infographicBlock","attrs":{"code":"items: [","background":"#ffffff"}});
        let source = format!("{}\n\n保留相邻段落。", authored_block(&node));
        let mut app = Pane::new(&source);
        let mut cx = Context::new(ThemeName::ChenGuang.theme());
        let mut surface = Offscreen::new(800., 620., 1.).unwrap();
        cx.frame(&mut surface, &mut app);
        cx.frame(&mut surface, &mut app);
        assert!(has_text(&cx, "items: ["));
        assert!(!has_control(&cx, "放大查看"));

        click(&mut cx, &mut surface, &mut app, "编辑信息图源码");
        assert!(
            app.note().view.source_draft.is_some(),
            "click should open source draft"
        );
        assert!(has_control(&cx, "载入预设模板"));
        enter(&mut cx, &mut surface, &mut app, "尚未提交");
        cx.input.keys.push(InputKey::Undo);
        cx.input.shortcuts.push(Shortcut::command('z'));
        cx.frame(&mut surface, &mut app);
        assert_eq!(app.note().view.source_draft.as_ref().unwrap().text, "items: [");
        assert_eq!(app.note().document.source(), source);
        cx.input.keys.push(InputKey::Escape);
        cx.frame(&mut surface, &mut app);
        cx.frame(&mut surface, &mut app);
        assert_eq!(app.note().document.source(), source);
        assert!(!has_control(&cx, "载入预设模板"));

        click(&mut cx, &mut surface, &mut app, "编辑信息图源码");
        let valid = "type: metrics\ntitle: 年度指标\nitems: [{label: 进度, value: 12}]";
        enter(&mut cx, &mut surface, &mut app, valid);
        cx.input.keys.push(InputKey::Enter);
        cx.input.shortcuts.push(Shortcut::command(InputKey::Enter));
        cx.frame(&mut surface, &mut app);
        let block = app.note().document.block_slice()[0].node.as_ref().unwrap();
        assert_eq!(attr(block, "code"), valid);
        assert_eq!(attr(block, "background"), "#ffffff");
        assert!(app.note().document.source().ends_with("保留相邻段落。"));
        assert_eq!(app.version, 1);

        let deadline = Instant::now() + Duration::from_secs(6);
        while !has_control(&cx, "放大查看") {
            assert!(Instant::now() < deadline, "信息图位图未就绪");
            cx.frame(&mut surface, &mut app);
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(has_text(&cx, "年度指标"));
        assert!(has_control(&cx, "导出"));
        #[cfg(windows)]
        assert!(has_control(&cx, "复制"));
        click(&mut cx, &mut surface, &mut app, "放大查看");
        assert!(has_control(&cx, "返回文档"));
        click(&mut cx, &mut surface, &mut app, "返回文档");
        assert!(has_control(&cx, "编辑信息图源码"));
    }

    #[test]
    fn clicking_formula_edits_in_place_and_keeps_authored_properties() {
        let node = json!({
            "type":"mathBlock",
            "attrs":{"latex":"x^2","delimiter":"\\[","textAlign":"right","background":"#eeeeee"}
        });
        let source = format!("{}\n\n后续正文。", authored_block(&node));
        let mut app = Pane::new(&source);
        let mut cx = Context::new(ThemeName::ChenGuang.theme());
        let mut surface = Offscreen::new(800., 620., 1.).unwrap();
        let deadline = Instant::now() + Duration::from_secs(12);
        while !has_control(&cx, "x^2") {
            assert!(Instant::now() < deadline, "公式位图未就绪");
            cx.frame(&mut surface, &mut app);
            std::thread::sleep(Duration::from_millis(10));
        }
        click(&mut cx, &mut surface, &mut app, "x^2");
        assert!(has_control(&cx, "块公式源码"));
        let minimum = control_height(&cx, "块公式源码");
        let latex = "x^3 + 1\na\nb\nc\nd\ne\nf";
        enter(&mut cx, &mut surface, &mut app, latex);
        cx.frame(&mut surface, &mut app);
        assert!(control_height(&cx, "块公式源码") > minimum);
        assert!(
            app.note().view.source_draft.is_some(),
            "a source write must keep the editor open"
        );
        assert_eq!(
            attr(
                app.note().document.block_slice()[0].node.as_ref().unwrap(),
                "latex"
            ),
            latex
        );
        cx.input.preedit = "zhong".into();
        cx.input.keys.push(InputKey::Enter);
        cx.input.shortcuts.push(Shortcut::command(InputKey::Enter));
        cx.frame(&mut surface, &mut app);
        assert!(app.note().view.source_draft.is_some());
        assert_eq!(app.version, 1);
        cx.input.preedit.clear();
        cx.input.text = "中".into();
        cx.frame(&mut surface, &mut app);
        cx.input.keys.push(InputKey::Escape);
        cx.frame(&mut surface, &mut app);
        cx.frame(&mut surface, &mut app);
        let block = app.note().document.block_slice()[0].node.as_ref().unwrap();
        assert_eq!(attr(block, "latex"), format!("{latex}中"));
        assert_eq!(attr(block, "delimiter"), "\\[");
        assert_eq!(attr(block, "textAlign"), "right");
        assert_eq!(attr(block, "background"), "#eeeeee");
        assert_eq!(app.version, 2);
        assert!(!has_control(&cx, "块公式源码"));
        cx.input.text = "续写".into();
        cx.frame(&mut surface, &mut app);
        assert!(app.note().document.source().ends_with("续写后续正文。"), "actual = {}, editor selection = {:?}", app.note().document.source(), app.note().view.editor.selection());
        let loaded = app.tab.ready_mut().unwrap();
        assert!(loaded.source.undo());
        assert!(loaded.source.undo());
        loaded.sync_note().unwrap();
        assert_eq!(
            attr(
                app.note().document.block_slice()[0].node.as_ref().unwrap(),
                "latex"
            ),
            latex
        );
    }

    #[test]
    fn block_formula_enter_grows_without_scrolling_the_caret_back() {
        let mut app = Pane::new("$$\nx\n$$\n\n正文");
        let mut cx = Context::new(ThemeName::ChenGuang.theme());
        let mut surface = Offscreen::new(800., 620., 1.).unwrap();
        let deadline = Instant::now() + Duration::from_secs(12);
        while !has_control(&cx, "x") {
            assert!(Instant::now() < deadline);
            cx.frame(&mut surface, &mut app);
            std::thread::sleep(Duration::from_millis(10));
        }
        click(&mut cx, &mut surface, &mut app, "x");
        enter(&mut cx, &mut surface, &mut app, "\\frac{1}{2}\n+x\n+y\n+z");
        let mut last = cx.frame(&mut surface, &mut app).ime_area.unwrap();
        snapshot(&surface, "math-source.png");
        for _ in 0..3 {
            let height = control_height(&cx, "块公式源码");
            cx.input.keys.push(InputKey::Enter);
            let next = cx.frame(&mut surface, &mut app).ime_area.unwrap();
            let growth = control_height(&cx, "块公式源码") - height;
            assert!(growth > 10.0);
            assert!((f64::from(next.y - last.y) - growth).abs() < 1.0);
            let stable = cx.frame(&mut surface, &mut app).ime_area.unwrap();
            assert!((stable.y - next.y).abs() < 1.0);
            last = stable;
        }
        let draft = app.note().view.source_draft.as_ref().unwrap();
        assert!(draft.text.ends_with("+z\n\n\n"));
        assert!(!draft.decorations.as_ref().unwrap().foreground.is_empty());
    }

    #[test]
    fn block_formula_undo_and_redo_share_the_live_document_history() {
        let mut app = Pane::new("$$\nx\n$$");
        let mut cx = Context::new(ThemeName::ChenGuang.theme());
        let mut surface = Offscreen::new(800., 620., 1.).unwrap();
        let deadline = Instant::now() + Duration::from_secs(12);
        while !has_control(&cx, "x") {
            assert!(Instant::now() < deadline);
            cx.frame(&mut surface, &mut app);
            std::thread::sleep(Duration::from_millis(10));
        }
        click(&mut cx, &mut surface, &mut app, "x");
        for text in ["+1", "+2"] {
            cx.input.text = text.into();
            cx.frame(&mut surface, &mut app);
        }
        for (key, shortcut, expected) in [
            (InputKey::Undo, Shortcut::command('z'), "x+1"),
            (InputKey::Redo, Shortcut::command('z').shift(), "x+1+2"),
        ] {
            cx.input.keys.push(key);
            cx.input.shortcuts.push(shortcut);
            cx.frame(&mut surface, &mut app);
            cx.frame(&mut surface, &mut app);
            assert_eq!(app.note().view.source_draft.as_ref().unwrap().text, expected);
            assert_eq!(attr(app.note().document.block_slice()[0].node.as_ref().unwrap(), "latex"), expected);
        }
    }

    #[test]
    fn inline_formula_arrows_leave_on_the_requested_side_and_type_in_prose() {
        for (edge, outward, expected) in [
            (InputKey::Home, InputKey::Left, "前文 新\\(x^2\\) 后文。"),
            (InputKey::End, InputKey::Right, "前文 \\(x^2\\)新 后文。"),
        ] {
            let mut app = Pane::new("前文 \\(x^2\\) 后文。");
            let mut cx = Context::new(ThemeName::ChenGuang.theme());
            let mut surface = Offscreen::new(800., 620., 1.).unwrap();
            let deadline = Instant::now() + Duration::from_secs(12);
            while !has_control(&cx, "x^2") {
                assert!(Instant::now() < deadline, "行内公式位图未就绪");
                cx.frame(&mut surface, &mut app);
                std::thread::sleep(Duration::from_millis(10));
            }
            click(&mut cx, &mut surface, &mut app, "x^2");
            assert!(has_control(&cx, "行内公式源码"));
            for key in [edge, outward] {
                cx.input.keys.push(key);
                cx.frame(&mut surface, &mut app);
            }
            cx.frame(&mut surface, &mut app);
            assert!(!has_control(&cx, "行内公式源码"));
            cx.input.text = "新".into();
            cx.frame(&mut surface, &mut app);
            assert_eq!(app.note().document.source().trim_end(), expected);
        }
    }

    #[test]
    fn inline_formula_accepts_consecutive_writes_and_exits_without_a_dialog() {
        let mut app = Pane::new("前文 \\(x^2\\) 后文。\n\n另一段。");
        let mut cx = Context::new(ThemeName::ChenGuang.theme());
        let mut surface = Offscreen::new(800., 620., 1.).unwrap();
        let deadline = Instant::now() + Duration::from_secs(12);
        while !has_control(&cx, "x^2") {
            assert!(Instant::now() < deadline, "行内公式位图未就绪");
            cx.frame(&mut surface, &mut app);
            std::thread::sleep(Duration::from_millis(10));
        }
        click(&mut cx, &mut surface, &mut app, "x^2");
        assert!(has_control(&cx, "行内公式源码"));
        cx.input.text = "+y".into();
        cx.frame(&mut surface, &mut app);
        cx.input.text = "+z".into();
        cx.frame(&mut surface, &mut app);
        assert!(has_control(&cx, "行内公式源码"));
        cx.input.shortcuts.push(Shortcut::command('z'));
        cx.frame(&mut surface, &mut app);
        cx.frame(&mut surface, &mut app);
        assert!(has_control(&cx, "行内公式源码"));
        assert!(has_text(&cx, "x^2+y"));
        cx.input.shortcuts.push(Shortcut::command('z').shift());
        cx.frame(&mut surface, &mut app);
        cx.frame(&mut surface, &mut app);
        assert!(has_text(&cx, "x^2+y+z"));
        let paragraph = cx
            .accessibility()
            .nodes
            .iter()
            .find_map(|(_, node)| {
                (node.label() == Some("行内公式源码"))
                    .then(|| node.bounds())
                    .flatten()
            })
            .unwrap();
        cx.input.pointer = Some((
            paragraph.x0 as f32 + 1.0,
            (paragraph.y0 + paragraph.y1) as f32 * 0.5,
        ));
        cx.input.pressed = true;
        cx.input.down = true;
        cx.frame(&mut surface, &mut app);
        cx.input.released = true;
        cx.input.down = false;
        cx.frame(&mut surface, &mut app);
        assert!(!has_control(&cx, "行内公式源码"));
        cx.input.text = "续写".into();
        cx.frame(&mut surface, &mut app);
        while !has_control(&cx, "x^2+y+z") {
            assert!(Instant::now() < deadline, "修改后的行内公式位图未就绪");
            cx.frame(&mut surface, &mut app);
            std::thread::sleep(Duration::from_millis(10));
        }
        click(&mut cx, &mut surface, &mut app, "x^2+y+z");
        assert!(has_control(&cx, "行内公式源码"));
        cx.input.shift = true;
        cx.input.keys.push(InputKey::Enter);
        cx.frame(&mut surface, &mut app);
        cx.input.keys.push(InputKey::Enter);
        cx.frame(&mut surface, &mut app);
        cx.input.shift = false;
        cx.input.text = "+1".into();
        cx.frame(&mut surface, &mut app);
        cx.input.keys.push(InputKey::Right);
        cx.frame(&mut surface, &mut app);
        cx.frame(&mut surface, &mut app);
        assert!(!has_control(&cx, "行内公式源码"));
        let node = app.note().document.block_slice()[0].node.as_ref().unwrap();
        let nodes = super::super::children(node);
        let formula = nodes
            .iter()
            .position(|node| node["type"] == "mathInline")
            .unwrap();
        let text = |nodes: &[Value]| {
            nodes
                .iter()
                .filter_map(|node| node["text"].as_str())
                .collect::<String>()
        };
        assert_eq!(text(&nodes[..formula]), "续写前文 ");
        assert_eq!(attr(&nodes[formula], "delimiter"), "\\(");
        assert_eq!(attr(&nodes[formula], "latex"), "x^2+y+z\n\n+1");
        assert_eq!(text(&nodes[formula + 1..]), " 后文。");
        assert!(app.note().document.source().ends_with("另一段。"));
    }
}
