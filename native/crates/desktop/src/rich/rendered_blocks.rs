use super::{
    Draw, RichAction,
    assets::{self, Flavor, Key, Preview, Rendition},
    attr, diagrams, editing, infographic, parse_color, theme, viewer,
};
use crate::{Palette, diagram_templates};
use cpui::{CursorIcon, IconName, Key as InputKey, Shortcut, Ui};
use serde_json::{Value, json};
use std::sync::Arc;

const HEADER: f32 = 34.0;

pub(super) struct Draft {
    pub(super) block: usize,
    path: Vec<usize>,
    text: String,
    was_focused: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Source {
    Math,
    Mermaid,
    PlantUml,
    Infographic,
}

impl Source {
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
        let block = ui.column().w_fill().px(10).py(8).gap(6).rounded(4);
        let block = if let Some(background) = background {
            block.bg(background)
        } else {
            block
        };
        let (image_clicked, block) = block.children_with_response(|ui| {
            if editing {
                self.edit_source(ui, Source::Math);
            }
            let source = self
                .source_draft
                .as_ref()
                .filter(|_| editing)
                .map_or(formula, |draft| draft.text.as_str());
            let preview = ui.column().w_fill();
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
                    return false;
                }
                if source.trim().is_empty() {
                    if !editing && !self.content.read_only {
                        ui.text("点击编辑公式").muted().text_sm();
                    }
                    return false;
                }
                let key = Key::Diagram(
                    source.into(),
                    Flavor::Math,
                    true,
                    theme(palette),
                    self.content.dpi,
                );
                match assets::request(ui, key, true) {
                    Preview::Ready(bitmap) => image(ui, &bitmap, source, 420.0, 0.75).clicked(),
                    Preview::Pending => {
                        ui.text("正在渲染…").muted().text_sm();
                        false
                    }
                    Preview::Error(error) => {
                        ui.text(&error).text_color(palette.save_error).text_sm();
                        let latex = ui.text(source).mono().text_color(palette.muted);
                        if self.content.read_only {
                            latex.selectable();
                        }
                        false
                    }
                    Preview::Disabled => false,
                }
            })
        });
        if !editing && !self.content.read_only {
            if block.hovered() {
                ui.set_cursor(CursorIcon::Pointer);
                ui.tooltip(&block, "点击编辑公式");
            }
            if block.clicked() || image_clicked {
                self.begin_source(ui, formula);
            }
        }
    }

    pub(super) fn diagram(&mut self, ui: &mut Ui<'_>, source: &str, language: &str) {
        let palette = self.content.palette;
        let language = language.to_ascii_lowercase();
        let Some((key, label)) = diagrams::key(&language, source, palette, self.content.dpi) else {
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
        let inset = self.source_controls_inset(ui);
        let frame = ui
            .column()
            .w_fill()
            .rounded(8)
            .border(
                1,
                if editing {
                    palette.accent
                } else {
                    palette.border
                },
            )
            .bg(palette.paper);
        let edit = frame.children(|ui| {
            if editing {
                self.edit_source(ui, kind);
                return false;
            }
            let empty = source.trim().is_empty();
            // PlantUML's header may use the existing cache. Network requests
            // go through the permission controls below it.
            let preview = if empty || source_only {
                Preview::Disabled
            } else {
                assets::request(ui, key.clone(), online.is_none())
            };
            let edit = ui
                .row()
                .w_fill()
                .h(HEADER)
                .px(10)
                .pr(10.0 + inset)
                .bg(palette.bg)
                .justify_between()
                .items_center()
                .children(|ui| {
                    ui.text(title).text_size(11).font_semibold().text_color(
                        if kind == Source::Infographic {
                            palette.accent
                        } else {
                            palette.muted
                        },
                    );
                    ui.row().gap(2).items_center().children(|ui| {
                        let edit = !self.content.read_only
                            && ui
                                .button("编辑")
                                .icon(IconName::Edit)
                                .small()
                                .ghost()
                                .aria_label(kind.edit_label())
                                .tooltip(kind.edit_label())
                                .clicked();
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
                        edit
                    })
                });
            ui.column().w_fill().h(1).bg(palette.border);
            if source_only {
                ui.column().w_fill().p(10).children(|ui| {
                    ui.text(source).mono().text_size(12).selectable();
                });
                return edit;
            }
            let preview = if let Some(online) = online.filter(|_| !empty) {
                ui.row()
                    .w_fill()
                    .px(10)
                    .pt(6)
                    .children(|ui| diagrams::request_embedded(ui, &key, &online))
            } else {
                preview
            };
            let (image_edit, body) = ui
                .column()
                .w_fill()
                .min_h(80)
                .p(14)
                .items_center()
                .justify_center()
                .children_with_response(|ui| {
                    diagram_body(ui, kind, title, source, &key, &preview, palette)
                });
            if !self.content.read_only && body.hovered() {
                ui.set_cursor(CursorIcon::Pointer);
            }
            edit || body.double_clicked() || image_edit
        });
        if edit {
            self.begin_source(ui, source);
        }
    }

    fn source_controls_inset(&self, ui: &mut Ui<'_>) -> f32 {
        if self.path.is_empty() {
            self.block_marker_inset.min(ui.available_width() * 0.25)
        } else {
            0.0
        }
    }

    fn is_editing_source(&self) -> bool {
        !self.content.read_only
            && self
                .source_draft
                .as_ref()
                .is_some_and(|draft| draft.block == self.index && draft.path == self.path)
    }

    fn begin_source(&mut self, ui: &mut Ui<'_>, source: &str) {
        if self.content.read_only {
            return;
        }
        if self.block.node.is_none() {
            *self.action = Some(RichAction::Edit(self.block.range.clone()));
            return;
        }
        if self.source_draft.is_some() {
            ui.toast("请先完成当前的源码编辑");
            return;
        }
        self.editor.defer_focus();
        *self.source_draft = Some(Draft {
            block: self.index,
            path: self.path.clone(),
            text: source.to_owned(),
            was_focused: false,
        });
        ui.request_repaint();
    }

    fn edit_source(&mut self, ui: &mut Ui<'_>, kind: Source) {
        let palette = self.content.palette;
        let inset = self.source_controls_inset(ui);
        let diagram = kind != Source::Math;
        let Some(draft) = self.source_draft.as_mut() else {
            return;
        };
        let (save, cancel) = if diagram {
            let decision = ui
                .row()
                .w_fill()
                .h(HEADER)
                .bg(palette.bg)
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
        let finish = !composing
            && ui
                .input()
                .shortcuts
                .contains(&Shortcut::command(InputKey::Enter));
        let editor = ui
            .column()
            .w_fill()
            .p(if diagram { 10 } else { 0 })
            .children(|ui| {
                let editor = ui
                    .textarea(&mut draft.text)
                    .w_fill()
                    .multiline(kind.rows())
                    .aria_label(if diagram {
                        kind.edit_label()
                    } else {
                        "块公式源码"
                    })
                    .autofocus();
                // The multiline control also receives Enter from this shortcut.
                if finish { editor.read_only() } else { editor }.response()
            });
        if !diagram {
            ui.text("Enter 换行 · Ctrl+Enter 完成")
                .text_size(11)
                .text_color(palette.muted);
        }
        let escape = editor.focused() && !composing && ui.key_pressed(InputKey::Escape);
        let apply = editor.focused() && finish;
        let formula_blurred = !diagram && draft.was_focused && !editor.focused() && !composing;
        draft.was_focused |= editor.focused();
        if save || apply || formula_blurred || (escape && !diagram) {
            let field = kind.field();
            if let Some(action) = editing::rewrite_node(self.block, &draft.path, |node| {
                if attr(node, field) != draft.text {
                    node["attrs"][field] = json!(draft.text);
                }
            }) {
                *self.action = Some(action);
            }
        } else if !cancel && !escape {
            return;
        }
        self.source_draft.take();
        ui.request_repaint();
    }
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
    use crate::{palette::ThemeName, rich::RichView};
    use cpui::{App, Context, Offscreen};
    use noteboard_document::{Document, Format, authored_block};
    use std::time::{Duration, Instant};

    struct Pane {
        document: Document,
        view: RichView,
        version: u64,
    }

    impl Pane {
        fn new(source: &str) -> Self {
            Self {
                document: Document::open(Format::Markdown, source),
                view: RichView::new(),
                version: 0,
            }
        }
    }

    impl App for Pane {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            if let Some(RichAction::RewriteBlock {
                range,
                expected,
                replacement,
            }) = self.view.show(
                ui,
                &self.document,
                self.version,
                0,
                0,
                ThemeName::ChenGuang.palette(),
                620.,
                None,
            ) {
                self.document
                    .rewrite_rich_block(range, &expected, replacement)
                    .unwrap();
                self.version += 1;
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
            app.view.source_draft.is_some(),
            "click should open source draft"
        );
        assert!(has_control(&cx, "载入预设模板"));
        enter(&mut cx, &mut surface, &mut app, "尚未提交");
        cx.input.keys.push(InputKey::Escape);
        cx.frame(&mut surface, &mut app);
        cx.frame(&mut surface, &mut app);
        assert_eq!(app.document.source(), source);
        assert!(!has_control(&cx, "载入预设模板"));

        click(&mut cx, &mut surface, &mut app, "编辑信息图源码");
        let valid = "type: metrics\ntitle: 年度指标\nitems: [{label: 进度, value: 12}]";
        enter(&mut cx, &mut surface, &mut app, valid);
        cx.input.keys.push(InputKey::Enter);
        cx.input.shortcuts.push(Shortcut::command(InputKey::Enter));
        cx.frame(&mut surface, &mut app);
        let block = app.document.block_slice()[0].node.as_ref().unwrap();
        assert_eq!(attr(block, "code"), valid);
        assert_eq!(attr(block, "background"), "#ffffff");
        assert!(app.document.source().ends_with("保留相邻段落。"));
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
        let source = authored_block(&node);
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
        enter(&mut cx, &mut surface, &mut app, "x^3 + 1");
        cx.input.keys.push(InputKey::Escape);
        cx.frame(&mut surface, &mut app);
        let block = app.document.block_slice()[0].node.as_ref().unwrap();
        assert_eq!(attr(block, "latex"), "x^3 + 1");
        assert_eq!(attr(block, "delimiter"), "\\[");
        assert_eq!(attr(block, "textAlign"), "right");
        assert_eq!(attr(block, "background"), "#eeeeee");
        assert_eq!(app.version, 1);
    }
}
