use super::assets::{self, Key, Preview};
use super::{
    Draw, RichAction, attr, children, commands::InsertKind, kind, links, parse_color,
    selection::InlineClick, theme,
};
use cpui::{Align, Color, CursorIcon, FontKind, Ui};
use noteboard_document::SemanticAnchor;
use serde_json::Value;

/// Text and its list marker share the first line box, including on empty rows.
#[derive(Clone, Copy)]
pub(super) struct TextMetrics {
    pub size: f32,
    pub level: Option<u64>,
    pub line_spacing: f32,
}

impl TextMetrics {
    pub fn new(node: &Value, size: f32, line_spacing: f32) -> Self {
        if kind(node) == "heading" {
            let level = node["attrs"]["level"].as_u64().unwrap_or(1);
            Self {
                size: super::heading_size(level) * size / 16.0,
                level: Some(level),
                line_spacing: 1.25,
            }
        } else {
            Self { size, level: None, line_spacing }
        }
    }

    pub fn height(self) -> f32 {
        self.size * self.line_spacing
    }

    pub fn rule_height(self) -> f32 {
        if self.level.is_some_and(|level| level <= 2) {
            self.size * 0.3 + 1.0
        } else {
            0.0
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct Style<'a> {
    pub size: f32,
    pub color: Color,
    pub bold: bool,
    pub italic: bool,
    pub mono: bool,
    pub underline: bool,
    pub strike: bool,
    pub concealed: bool,
    pub background: Option<Color>,
    pub link: Option<&'a str>,
}

impl<'a> Style<'a> {
    pub(super) fn base(size: f32, bold: bool, color: Color) -> Self {
        Self {
            size,
            color,
            bold,
            italic: false,
            mono: false,
            underline: false,
            strike: false,
            concealed: false,
            background: None,
            link: None,
        }
    }

    pub(super) fn with_marks(mut self, node: &'a Value, palette: crate::Palette) -> Self {
        let base_color = self.color;
        for mark in node["marks"].as_array().into_iter().flatten() {
            match kind(mark) {
                "bold" => self.bold = true,
                "italic" => self.italic = true,
                "code" => {
                    self.mono = true;
                    self.background = Some(palette.inline_code_bg);
                }
                "mathSource" => {
                    self.mono = true;
                    self.color = palette.accent;
                }
                "underline" => self.underline = true,
                "strike" => self.strike = true,
                "conceal" => self.concealed = true,
                "link" => {
                    self.link = Some(attr(mark, "href"));
                    self.underline = true;
                    self.color = palette.link;
                }
                "textColor" => {
                    self.color = parse_color(attr(mark, "color")).unwrap_or(self.color);
                }
                "highlight" => {
                    self.background = Some(
                        parse_color(attr(mark, "color")).unwrap_or(palette.accent.alpha(0.25)),
                    );
                }
                _ => {}
            }
        }
        if self.mono && self.color == base_color {
            self.color = palette.inline_code_ink;
        }
        self
    }
}

impl Draw<'_, '_> {
    pub(super) fn paragraph(
        &mut self,
        ui: &mut Ui<'_>,
        nodes: &[Value],
        size: f32,
        bold: bool,
        alignment: &str,
    ) {
        let mut style = Style::base(size, bold, self.content.palette.ink);
        if self.checked_paragraph {
            style.color = self.content.palette.faint;
            style.strike = true;
        }
        self.draw_paragraph(
            ui,
            nodes,
            style,
            self.content.presentation.line_height,
            alignment,
        );
    }

    pub(super) fn heading(&mut self, ui: &mut Ui<'_>, nodes: &[Value], metrics: TextMetrics, alignment: &str) {
        // The installed CJK stack uses its bold face for WebView's semibold headings.
        let mut style = Style::base(metrics.size, true, self.content.palette.heading);
        if self.checked_paragraph {
            style.color = self.content.palette.faint;
            style.strike = true;
        }
        self.draw_paragraph(
            ui,
            nodes,
            style,
            metrics.line_spacing,
            alignment,
        );
    }

    pub(super) fn image_slot_caption(&mut self, ui: &mut Ui<'_>, nodes: &[Value]) {
        self.draw_paragraph(
            ui,
            nodes,
            Style::base(
                self.content.presentation.caption_size(),
                false,
                self.content.palette.muted,
            ),
            self.content.presentation.line_height,
            "center",
        );
    }

    fn draw_paragraph(
        &mut self,
        ui: &mut Ui<'_>,
        nodes: &[Value],
        style: Style<'_>,
        line_spacing: f32,
        alignment: &str,
    ) {
        let palette = self.content.palette;
        if self.content.note_layout && super::selection::supported(nodes) {
            ui.column().w_fill().children(|ui| {
                let active = self.source_draft.as_mut().filter(|draft| {
                    !self.content.read_only
                        && draft.block == self.index
                        && draft
                            .path
                            .split_last()
                            .is_some_and(|(_, path)| path == self.path)
                        && draft.inline.is_some()
                });
                let click = self.editor.draw_with_source(
                    ui,
                    self.version,
                    self.index,
                    &self.path,
                    nodes,
                    self.content.dpi,
                    super::selection::TextStyle {
                        base: style,
                        alignment,
                        line_spacing,
                        render_math: self.content.presentation.math,
                        font_revision: self.content.presentation.font_revision,
                    },
                    palette,
                    active.map(|draft| (draft, self.content.viewport)),
                );
                match click {
                    Some(InlineClick::EditFormula(child)) => {
                        self.begin_inline_formula(ui, child);
                    }
                    Some(InlineClick::FinishFormula { close, remove }) => {
                        let Some(draft) = self.source_draft.as_mut() else {
                            return;
                        };
                        if remove {
                            if let Some(action) =
                                super::editing::remove_node(self.block, &draft.path)
                            {
                                *self.action = Some(action);
                            }
                        } else if let Some(action) = draft.publish(self.block) {
                            *self.action = Some(action);
                        }
                        if close {
                            self.source_draft.take();
                        }
                        ui.request_repaint();
                    }
                    Some(InlineClick::FormulaHistory) => {
                        if let Some(draft) = self.source_draft.as_mut() {
                            draft.track_history(self.block);
                        }
                    }
                    Some(InlineClick::EditLink(child)) => {
                        let anchor = SemanticAnchor {
                            block_index: self.index,
                            path: self.path.iter().copied().chain([child]).collect(),
                            byte_in_value: 0,
                        };
                        *self.action = Some(RichAction::BeginInsert {
                            from: anchor.clone(),
                            to: anchor,
                            kind: InsertKind::Link,
                        });
                    }
                    Some(InlineClick::FollowLink(href)) => {
                        *self.action = Some(RichAction::FollowLink(href))
                    }
                    None => {}
                }
            });
        } else {
            ui.column().w_fill().line_height(style.size * line_spacing).children(|ui| {
                self.styled_inlines(ui, nodes, style, alignment, line_spacing);
            });
        }
    }

    pub(super) fn inlines(
        &mut self,
        ui: &mut Ui<'_>,
        nodes: &[Value],
        size: f32,
        bold: bool,
        alignment: &str,
        color: Color,
    ) {
        self.styled_inlines(ui, nodes, Style::base(size, bold, color), alignment, self.content.presentation.line_height);
    }

    fn styled_inlines(&mut self, ui: &mut Ui<'_>, nodes: &[Value], default: Style<'_>, alignment: &str, line_spacing: f32) {
        let palette = self.content.palette;
        let Style { size, bold, color, .. } = default;
        if let [node] = nodes {
            match kind(node) {
                "text" if !default.strike && node["marks"].as_array().is_none_or(Vec::is_empty) => {
                    let widget = ui
                        .text(node["text"].as_str().unwrap_or_default())
                        .w_fill()
                        .selectable()
                        .font(FontKind::Custom(0))
                        .text_size(size)
                        .text_color(color)
                        .text_align(alignment_value(alignment));
                    if bold {
                        widget.font_bold();
                    }
                    return;
                }
                "image" => {
                    self.photo(ui, node);
                    return;
                }
                _ => {}
            }
        }
        if nodes.is_empty() {
            ui.column()
                .h(size * line_spacing)
                .children(|_| {});
            return;
        }
        let measured = nodes.iter().all(|n| matches!(kind(n), "text" | "hardBreak"));
        let segments = if measured {
            let style = super::selection::TextStyle {
                base: default,
                alignment,
                line_spacing,
                render_math: false,
                font_revision: self.content.presentation.font_revision,
            };
            super::selection::text_rows(ui, nodes, style, palette)
                .into_iter()
                .map(Segment::Line)
                .collect()
        } else {
            object_segments(nodes)
        };
        ui.column().w_fill().gap(2).children(|ui| {
            for (index, segment) in segments.into_iter().enumerate() {
                ui.key(index, |ui| match segment {
                    Segment::Image(node) => self.photo(ui, node),
                    Segment::Line(line) => {
                        let width = ui.available_width().max(1.0);
                        let row = ui
                            .row()
                            .min_h(size * line_spacing)
                            .w_fill()
                            .items_baseline()
                            .gap(0)
                            .gap_y(2);
                        let row = if measured { row } else { row.flex_wrap() };
                        let row = match alignment {
                            "center" => row.justify_center(),
                            "right" => row.justify_end(),
                            _ => row.justify_start(),
                        };
                        row.children(|ui| {
                            for (index, (node, text)) in line.into_iter().enumerate() {
                                ui.key(index, |ui| {
                                    let render_style = default.with_marks(node, palette);
                                    let mut draw = |ui: &mut Ui<'_>| match kind(node) {
                                        "text" => {
                                            if let Some(href) = render_style.link {
                                                if inline_text(ui, text, render_style, measured) {
                                                    if !self.content.note_layout
                                                        && let Ok(links::Target::External(url)) =
                                                            links::target(href, None)
                                                    {
                                                        links::open_external(&url);
                                                    } else if !self.content.note_layout || !self.content.read_only {
                                                        *self.action = Some(
                                                            RichAction::FollowLink(href.into()),
                                                        );
                                                    }
                                                }
                                            } else if measured {
                                                inline_text(ui, text, render_style, true);
                                            } else {
                                                for part in
                                                    text.split_inclusive(char::is_whitespace)
                                                {
                                                    inline_text(ui, part, render_style, false);
                                                }
                                            }
                                        }
                                        "mathInline" => {
                                            let latex = attr(node, "latex");
                                            if !self.content.presentation.math {
                                                ui.text(latex)
                                                    .mono()
                                                    .text_size(size)
                                                    .text_color(palette.muted);
                                                return;
                                            }
                                            let key = Key::Math(
                                                latex.into(),
                                                false,
                                                theme(palette),
                                                self.content.dpi,
                                            );
                                            match assets::request(ui, key, true) {
                                                Preview::Ready(bitmap) => {
                                                    let (w, h) = bitmap.logical_size;
                                                    let scale =
                                                        (size * 1.65 / h).min(width / w).min(1.0);
                                                    ui.image(&bitmap.bitmap)
                                                        .size(w * scale, h * scale)
                                                        .alt(latex)
                                                        .tooltip(latex);
                                                }
                                                Preview::Error(error) => {
                                                    ui.text(latex)
                                                        .mono()
                                                        .text_size(size)
                                                        .text_color(palette.muted)
                                                        .tooltip(&*error);
                                                }
                                                _ => {
                                                    ui.text(latex)
                                                        .mono()
                                                        .text_size(size)
                                                        .text_color(palette.muted);
                                                }
                                            }
                                        }
                                        _ => {
                                            if !text.is_empty() {
                                                inline_text(ui, text, render_style, false);
                                            }
                                            self.inlines(
                                                ui,
                                                children(node),
                                                size,
                                                bold,
                                                alignment,
                                                color,
                                            );
                                        }
                                    };
                                    if render_style.concealed {
                                        ui.row().flex_wrap().blur(4.0).children(draw);
                                    } else {
                                        draw(ui);
                                    }
                                });
                            }
                        });
                    }
                });
            }
        });
    }
}

enum Segment<'a> {
    Line(Vec<(&'a Value, &'a str)>),
    Image(&'a Value),
}

fn object_segments(nodes: &[Value]) -> Vec<Segment<'_>> {
    let mut line = Vec::new();
    let mut segments = Vec::new();
    for node in nodes {
        match kind(node) {
            "hardBreak" => segments.push(Segment::Line(std::mem::take(&mut line))),
            "image" => {
                if !line.is_empty() {
                    segments.push(Segment::Line(std::mem::take(&mut line)));
                }
                segments.push(Segment::Image(node));
            }
            _ => line.push((node, node["text"].as_str().unwrap_or_default())),
        }
    }
    if !line.is_empty() {
        segments.push(Segment::Line(line));
    }
    segments
}

fn alignment_value(alignment: &str) -> Align {
    match alignment {
        "center" => Align::Center,
        "right" => Align::End,
        _ => Align::Start,
    }
}

fn inline_text(ui: &mut Ui<'_>, text: &str, style: Style<'_>, measured: bool) -> bool {
    if text.is_empty() {
        return false;
    }
    let body = ui.column();
    let body = if measured { body } else { body.max_w(820.0) };
    let body = if let Some(background) = style.background {
        body.bg(background).rounded(2)
    } else {
        body
    };
    let (text_response, container) = body.children_with_response(|ui| {
        let text = ui
            .text(text)
            .text_color(style.color)
            .text_size(style.size)
            .font(FontKind::Custom(0))
            .selectable();
        let text = if style.bold { text.font_bold() } else { text };
        let text = if style.italic { text.italic() } else { text };
        let text = if style.mono { text.mono() } else { text };
        let response = text.response();
        if style.underline || style.strike {
            let offset = if style.strike {
                -style.size * 0.54
            } else {
                -1.0
            };
            ui.column()
                .w_fill()
                .h(1.0)
                .offset(0, offset)
                .bg(style.color)
                .children(|_| {});
        }
        response
    });
    if let Some(url) = style.link.filter(|link| !link.is_empty()) {
        if container.hovered() || text_response.hovered() {
            ui.set_cursor(CursorIcon::Pointer);
            ui.tooltip(&container, url);
        }
        return text_response.clicked() || container.clicked();
    }
    false
}
