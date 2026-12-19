use cpui::{Color, Font, FontWeight, IconName, Painter, Place, Rect, Response, Style, Ui};
use serde_json::Value;

use super::{Palette, kind};

pub(super) const HANDLE_GAP: f32 = 8.0;
const HANDLE_HEIGHT: f32 = 30.0;
const COMPACT_WIDTH: f32 = 30.0;
const WIDE_WIDTH: f32 = 50.0;
const VIEWPORT_INSET: f32 = 4.0;

#[derive(Clone, Copy)]
pub(super) struct Anchor {
    pub left: f32,
    pub top: f32,
    pub first_line_height: Option<f32>,
}

impl Anchor {
    pub(super) fn block(bounds: Rect) -> Self {
        Self {
            left: bounds.x,
            top: bounds.y,
            first_line_height: None,
        }
    }
}

pub(super) fn handle_rect(
    anchor: Anchor,
    row: Rect,
    viewport: Rect,
    empty: bool,
    list: bool,
) -> Rect {
    let horizontal_inset = VIEWPORT_INSET.min(viewport.w * 0.5);
    let left = viewport.x + horizontal_inset;
    let right = viewport.x + viewport.w - horizontal_inset;
    let height = HANDLE_HEIGHT.min(viewport.h);
    let mut width = if empty || viewport.w <= 720.0 {
        COMPACT_WIDTH
    } else {
        WIDE_WIDTH
    };
    if list && anchor.left - HANDLE_GAP - width < left {
        width = COMPACT_WIDTH;
    }
    width = width.min((right - left).max(0.0));
    let mut x = anchor.left - HANDLE_GAP - width;
    let outside_right = row.x + row.w + HANDLE_GAP;
    if list && x < left && outside_right + width <= right {
        x = outside_right;
    }
    x = x.clamp(left, right - width);
    let offset = if empty {
        (row.h - height) * 0.5
    } else if let Some(first_line) = anchor.first_line_height {
        (first_line.min(row.h) - height) * 0.5
    } else {
        2.0
    };
    let y = (anchor.top + offset).clamp(
        viewport.y,
        (viewport.y + viewport.h - height - VIEWPORT_INSET).max(viewport.y),
    );
    Rect::new(x, y, width, height)
}

pub(super) fn handle(
    ui: &mut Ui<'_>,
    rect: Rect,
    node: &Value,
    empty: bool,
    batch: bool,
    disabled: bool,
    palette: Palette,
) -> Response {
    let kind = kind(node);
    let label = match (empty, kind) {
        (true, _) => "添加内容",
        (_, "blockquote") => "编辑引用块",
        (_, "listItem" | "taskItem") => "编辑列表项",
        _ => "内容块操作",
    };
    let clear = palette.ink.alpha(0.0);
    ui.stack().w(rect.w).h(rect.h).children(|ui| {
        let response = ui
            .button("")
            .ghost()
            .colors(clear, clear, clear, clear, clear)
            .metrics(rect.h, 0.0, 6.0, 11.0, 15.0)
            .w(rect.w)
            .disabled(disabled)
            .aria_label(label)
            .response();
        let state = if response.pressed() && !disabled {
            HandleState::Dragging
        } else if response.hovered() && !disabled {
            HandleState::Hover
        } else {
            HandleState::Idle
        };
        ui.canvas(rect.w, rect.h).decorative().paint(|p| {
            paint_handle(p, rect, node, empty, batch, palette, state);
        });
        response
    })
}

pub(super) fn drag_handle(
    ui: &mut Ui<'_>,
    rect: Rect,
    node: &Value,
    batch: bool,
    palette: Palette,
) {
    if rect.w < 16.0 || rect.h < 16.0 {
        return;
    }
    ui.decorative_overlay_with(
        Place::At(rect.x - 1.0, rect.y - 1.0),
        Style::column()
            .w(rect.w + 2.0)
            .h(rect.h + 2.0)
            .p(1)
            .rounded(7)
            .bg(palette.accent.alpha(0.36)),
        |ui| {
            ui.canvas(rect.w, rect.h).decorative().paint(|p| {
                paint_handle(p, rect, node, false, batch, palette, HandleState::Dragging);
            });
        },
    );
}

enum HandleState {
    Idle,
    Hover,
    Dragging,
}

fn paint_handle(
    p: &mut Painter<'_>,
    rect: Rect,
    node: &Value,
    empty: bool,
    batch: bool,
    palette: Palette,
    state: HandleState,
) {
    let (opacity, ink, border) = match state {
        HandleState::Idle => (0.45, palette.muted, palette.border),
        HandleState::Hover => (1.0, palette.ink, palette.border),
        HandleState::Dragging => (
            1.0,
            palette.accent,
            palette.border.mix(palette.accent, 0.24),
        ),
    };
    let border = palette.paper.mix(border, opacity);
    let background = palette.paper.mix(palette.bar, opacity);
    p.rounded(Rect::new(0.0, 0.0, rect.w, rect.h), 6.0, border);
    p.rounded(
        Rect::new(1.0, 1.0, rect.w - 2.0, rect.h - 2.0),
        5.0,
        background,
    );
    let grip = !empty && rect.w > COMPACT_WIDTH;
    let size = if empty { 18.0 } else { 15.0 };
    let x = (rect.w - size - if grip { 12.0 } else { 0.0 }) * 0.5;
    let y = (rect.h - size) * 0.5;
    let ink = ink.alpha(opacity);
    if empty || batch {
        if empty {
            p.icon(IconName::Plus, Rect::new(x, y, size, size), ink);
        } else {
            for top in [2.5, 6.5, 10.5] {
                paint_path(
                    p,
                    x,
                    y,
                    ink,
                    &[
                        (2.0, top),
                        (13.0, top),
                        (13.0, top + 2.0),
                        (2.0, top + 2.0),
                        (2.0, top),
                    ],
                );
            }
        }
    } else {
        paint_type_icon(p, x, y, ink, node, palette.accent.alpha(opacity));
    }
    if grip {
        for dx in [0.0, 3.0] {
            for dy in [0.0, 3.0, 6.0] {
                p.rounded(
                    Rect::new(x + size + 6.0 + dx, rect.h * 0.5 - 4.0 + dy, 1.6, 1.6),
                    0.8,
                    ink,
                );
            }
        }
    }
}

fn paint_type_icon(p: &mut Painter<'_>, x: f32, y: f32, ink: Color, node: &Value, accent: Color) {
    let icon = match kind(node) {
        "heading" => {
            let level = node["attrs"]["level"].as_u64().unwrap_or(1);
            let label = format!("H{level}");
            let font = Font::ui(11.0).weight(FontWeight::SEMIBOLD);
            let left = x + (15.0 - p.measure(font, &label)) * 0.5;
            p.text(font, (left, y + 1.0), label, accent);
            return;
        }
        "blockquote" => return super::containers::quote_symbol(p, x + 0.5, y + 0.5, ink),
        "mathBlock" => {
            paint_path(p, x, y, ink, &[(1.9, 1.9), (13.1, 1.9)]);
            paint_path(p, x, y, ink, &[(1.9, 13.1), (13.1, 13.1)]);
            paint_path(
                p,
                x,
                y,
                ink,
                &[(9.4, 4.4), (5.6, 4.4), (8.1, 7.5), (5.6, 10.6), (9.4, 10.6)],
            );
            return;
        }
        "githubAlert" | "disclosure" => {
            paint_path(
                p,
                x,
                y,
                ink,
                &[
                    (3.0, 2.0),
                    (12.0, 2.0),
                    (13.0, 3.0),
                    (13.0, 12.0),
                    (12.0, 13.0),
                    (3.0, 13.0),
                    (2.0, 12.0),
                    (2.0, 3.0),
                    (3.0, 2.0),
                ],
            );
            paint_path(p, x, y, ink, &[(2.0, 5.0), (13.0, 5.0)]);
            if kind(node) == "disclosure" {
                paint_path(p, x, y, ink, &[(5.5, 10.0), (7.5, 8.0), (9.5, 10.0)]);
            }
            return;
        }
        "image" => IconName::Image,
        "imageCollection" | "table" => IconName::Table,
        "codeBlock" => IconName::Braces,
        "taskList" | "taskItem" => IconName::SquareCheck,
        "horizontalRule" => IconName::Minus,
        _ => IconName::Type,
    };
    p.icon(icon, Rect::new(x, y, 15.0, 15.0), ink);
}

fn paint_path(p: &mut Painter<'_>, x: f32, y: f32, ink: Color, points: &[(f32, f32)]) {
    for pair in points.windows(2) {
        p.line(
            (x + pair[0].0, y + pair[0].1),
            (x + pair[1].0, y + pair[1].1),
            1.15,
            ink,
        );
    }
}

pub(super) fn range_feedback(
    ui: &mut Ui<'_>,
    bounds: impl Iterator<Item = Rect>,
    viewport: Rect,
    palette: Palette,
    dragging: bool,
) {
    let Some(bounds) = bounds.reduce(union) else {
        return;
    };
    let bounds = viewport.intersect(Rect::new(
        bounds.x - 2.0,
        bounds.y - 2.0,
        bounds.w + 4.0,
        bounds.h + 4.0,
    ));
    if bounds.w <= 0.0 || bounds.h <= 0.0 {
        return;
    }
    let style = Style::column().w(bounds.w).h(bounds.h).rounded(6);
    let at = Place::At(bounds.x, bounds.y);
    if dragging {
        let border = palette.accent.alpha(0.45);
        ui.decorative_overlay_with(at, style.bg(palette.paper.alpha(0.48)), |ui| {
            ui.canvas(bounds.w, bounds.h).decorative().paint(|p| {
                let mut x = 3.0;
                while x < bounds.w - 3.0 {
                    let end = (x + 4.0).min(bounds.w - 3.0);
                    p.line((x, 0.5), (end, 0.5), 1.0, border);
                    p.line((x, bounds.h - 0.5), (end, bounds.h - 0.5), 1.0, border);
                    x += 7.0;
                }
                let mut y = 3.0;
                while y < bounds.h - 3.0 {
                    let end = (y + 4.0).min(bounds.h - 3.0);
                    p.line((0.5, y), (0.5, end), 1.0, border);
                    p.line((bounds.w - 0.5, y), (bounds.w - 0.5, end), 1.0, border);
                    y += 7.0;
                }
            });
        });
    } else {
        ui.decorative_overlay(
            at,
            style
                .bg(palette.accent.alpha(0.08))
                .border(1.0, palette.accent.alpha(0.22)),
        );
    }
}

fn union(a: Rect, b: Rect) -> Rect {
    let x = a.x.min(b.x);
    let y = a.y.min(b.y);
    Rect::new(
        x,
        y,
        (a.x + a.w).max(b.x + b.w) - x,
        (a.y + a.h).max(b.y + b.h) - y,
    )
}

pub(super) enum DropFeedback {
    Allowed,
    Outside,
    Source,
    Unchanged,
    Invalid,
}

pub(super) fn block_label(kind: &str) -> &'static str {
    match kind {
        "paragraph" => "段落",
        "heading" => "标题",
        "bulletList" => "无序列表",
        "orderedList" => "有序列表",
        "taskList" => "待办",
        "listItem" => "列表项",
        "taskItem" => "待办项",
        "blockquote" => "引用块",
        "table" => "表格",
        "codeBlock" => "代码块",
        "horizontalRule" => "分隔线",
        "image" => "图片",
        "imageCollection" => "图片组合",
        "disclosure" => "折叠块",
        "mermaidBlock" => "Mermaid 图表",
        "mathBlock" => "公式块",
        "githubAlert" => "提示块",
        _ => "内容块",
    }
}

pub(super) fn show_drag(
    ui: &mut Ui<'_>,
    palette: Palette,
    viewport: Rect,
    pointer: Option<(f32, f32)>,
    indicator: Option<Rect>,
    label: &str,
    feedback: DropFeedback,
) {
    if let Some(line) = indicator {
        drop_indicator(ui, palette, line, viewport);
    }
    let Some((x, y)) = pointer else {
        return;
    };
    let message = match feedback {
        DropFeedback::Allowed => "释放到指示线位置",
        DropFeedback::Outside => "移回编辑区后释放",
        DropFeedback::Source => "不能放入自身内部",
        DropFeedback::Unchanged => "内容已在此位置",
        DropFeedback::Invalid => "请放在同一内容区域的块之间",
    };
    let allowed = matches!(feedback, DropFeedback::Allowed);
    let title = format!("移动{label}");
    let title_font = Font::ui(12.0).weight(FontWeight::SEMIBOLD);
    let body_font = Font::ui(11.0);
    let width = (ui
        .measure_text(title_font, &title)
        .max(ui.measure_text(body_font, message))
        + 50.0)
        .min(220.0);
    let (window_width, window_height) = ui.window_size();
    let x = (x + 14.0).clamp(8.0, (window_width - 244.0).max(8.0));
    let y = (y + 14.0).clamp(8.0, (window_height - 64.0).max(8.0));
    let accent = if allowed {
        palette.accent
    } else {
        palette.save_error
    };
    let style = Style::column()
        .w(width)
        .h(44.0)
        .rounded(6)
        .border(
            1.0,
            palette
                .border
                .mix(accent, if allowed { 0.38 } else { 0.52 }),
        )
        .bg(palette.bar.alpha(0.92))
        .shadow(24, 10, Color::hex(0).alpha(0.16));
    ui.decorative_overlay_with(Place::At(x, y), style, |ui| {
        ui.canvas(width, 44.0).decorative().paint(|p| {
            let icon_background = if allowed { palette.selected } else { accent.alpha(0.13) };
            p.rounded(Rect::new(10.0, 11.0, 20.0, 20.0), 10.0, icon_background);
            p.text(
                Font::ui(13.0).bold(),
                (15.0, 12.0),
                if allowed { "↕" } else { "⊘" },
                accent,
            );
            p.text(title_font, (38.0, 6.0), title, palette.ink);
            p.text(body_font, (38.0, 22.0), message, palette.muted);
        });
    });
}

pub(super) fn drop_indicator(ui: &mut Ui<'_>, palette: Palette, line: Rect, viewport: Rect) {
    let halo = Rect::new(line.x, line.y - 4.5, line.w, 11.0);
    let inset = 2.0_f32.min(viewport.w * 0.5);
    let visible = halo.intersect(Rect::new(
        viewport.x + inset,
        viewport.y,
        viewport.w - inset * 2.0,
        viewport.h,
    ));
    if visible.w <= 0.0 || visible.h <= 0.0 {
        return;
    }
    let x = halo.x - visible.x;
    let y = halo.y - visible.y;
    ui.decorative_overlay_with(
        Place::At(visible.x, visible.y),
        Style::column().w(visible.w).h(visible.h).overflow_hidden(),
        |ui| {
            ui.canvas(visible.w, visible.h).decorative().paint(|p| {
                let clip = Rect::new(0.0, 0.0, visible.w, visible.h);
                for (top, height, color) in [
                    (y + 4.0, 4.0, palette.accent.alpha(0.20)),
                    (y + 4.5, 2.0, palette.accent),
                ] {
                    let stripe = clip.intersect(Rect::new(x, top, line.w, height));
                    p.rounded(stripe, stripe.h * 0.5, color);
                }
                // Canvas primitives may extend past the floating box. Keep
                // both caps within the visible portion of the indicator.
                let center_y = y + 5.5;
                let radius = 4.5_f32.min(visible.w * 0.5).min(center_y).min(visible.h - center_y);
                if radius >= 1.0 {
                    for center_x in [radius, visible.w - radius] {
                        p.rounded(
                            Rect::new(center_x - radius, center_y - radius, radius * 2.0, radius * 2.0),
                            radius,
                            palette.paper,
                        );
                        let dot = radius * (5.0 / 9.0);
                        p.rounded(
                            Rect::new(center_x - dot, center_y - dot, dot * 2.0, dot * 2.0),
                            dot,
                            palette.accent,
                        );
                    }
                }
            });
        },
    );
}
