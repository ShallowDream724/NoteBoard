use super::{Draw, Presentation, attr, children, inline::TextMetrics, kind};
use cpui::{Align, Color, Font, FontKind, Rect, Ui};
use noteboard_document::{NumberingStyle, list_item_body_start};
use serde_json::Value;

#[cfg(test)]
mod tests;

pub(super) struct Markers {
    pub width: f32,
    kind: MarkerKind,
}

enum MarkerKind {
    Bullet(usize),
    Task,
    Numbered(Numbering),
}

struct Numbering {
    style: NumberingStyle,
    start: u64,
    preview: Option<(usize, u64)>,
}

fn first_line(item: &Value, presentation: Presentation) -> TextMetrics {
    let first = children(item)
        .get(list_item_body_start(item))
        .unwrap_or(item);
    TextMetrics::new(first, presentation.size, presentation.line_height)
}

impl Markers {
    pub fn new(ui: &mut Ui<'_>, view: &Draw<'_, '_>, node: &Value) -> Self {
        let presentation = view.content.presentation;
        let mut width = presentation.size * 1.45;
        let kind = match kind(node) {
            "taskList" => MarkerKind::Task,
            "bulletList" => MarkerKind::Bullet(view.bullet_level),
            _ => {
                let numbers = Numbering {
                    style: NumberingStyle::for_level(attr(node, "numberStyle"), view.ordered_level),
                    start: node["attrs"]["start"].as_u64().unwrap_or(1),
                    preview: view.content.numbering_preview.run(view.index, &view.path),
                };
                let key = (
                    "list-marker-width",
                    view.version,
                    numbers.preview,
                    presentation.size.to_bits(),
                    presentation.line_height.to_bits(),
                    presentation.font_revision,
                );
                // Include offscreen rows, so scrolling or wrapping never changes the gutter.
                width = ui.local(key, || None).unwrap_or_else(|| {
                    let width = numbers
                        .column_width(ui, children(node), presentation)
                        .max(width);
                    ui.local_mut(key, || None, |cached| *cached = Some(width));
                    width
                });
                MarkerKind::Numbered(numbers)
            }
        };
        Self { width, kind }
    }

    pub fn draw(
        &self,
        ui: &mut Ui<'_>,
        view: &Draw<'_, '_>,
        item: &Value,
        index: usize,
    ) -> Option<bool> {
        let metrics = first_line(item, view.content.presentation);
        let palette = view.content.palette;
        let height = metrics.height();
        let ink = if metrics.level.is_some() {
            palette.heading
        } else {
            palette.ink
        };
        match &self.kind {
            MarkerKind::Numbered(numbers) => numbers.draw(ui, index, self.width, metrics, ink),
            MarkerKind::Bullet(level) => {
                // Draw the shapes independently of fallback fonts' symbol baselines.
                let side = metrics.size * 0.34;
                let x = self.width - side;
                let y = (height - side) * 0.5;
                ui.canvas(self.width, height)
                    .pointer_events_none()
                    .aria_role(cpui::accesskit::Role::Label)
                    .aria_value(match level {
                        1 => "•",
                        2 => "◦",
                        _ => "▪",
                    })
                    .paint(|p| {
                        let bounds = Rect::new(x, y, side, side);
                        match level {
                            1 => p.rounded(bounds, side * 0.5, ink),
                            2 => p.circle(
                                (x + side * 0.5, height * 0.5),
                                side * 0.45,
                                (side * 0.19).max(1.),
                                ink,
                            ),
                            _ => p.rect(bounds, ink),
                        }
                    });
            }
            MarkerKind::Task => {
                let mut checked = item["attrs"]["checked"].as_bool().unwrap_or(false);
                let changed = ui
                    .row()
                    .w(self.width)
                    .h(height)
                    .items_center()
                    .justify_end()
                    .children(|ui| {
                        let mut theme = ui.theme();
                        theme.accent_foreground = Color::hex(0xffffff);
                        theme.surface = palette.paper;
                        theme.radius_sm = 4.0;
                        theme.border_strong = palette.border.mix(palette.faint, 0.45);
                        ui.with_theme(theme, |ui| {
                            ui.checkbox(&mut checked, "")
                                .box_size((metrics.size * 1.05).min(self.width).min(height))
                                .aria_label("切换完成状态")
                                .disabled(view.content.read_only)
                                .tooltip("切换完成状态")
                                .changed()
                        })
                    });
                return changed.then_some(checked);
            }
        }
        None
    }
}

impl Numbering {
    fn label(&self, index: usize) -> String {
        let value = match self.preview {
            Some((first, base)) if index >= first => base.saturating_add((index - first) as u64),
            _ => self.start.saturating_add(index as u64),
        };
        self.style.format(value)
    }

    fn column_width(&self, ui: &Ui<'_>, items: &[Value], presentation: Presentation) -> f32 {
        let mut widest = 0.0_f32;
        let mut largest = None::<TextMetrics>;
        for (i, item) in items.iter().enumerate() {
            let metrics = first_line(item, presentation);
            let label = self.label(i);
            let marker = Label::new(ui, self.style, &label, metrics);
            widest = widest.max(marker.width);
            if largest.is_none_or(|prior| metrics.size > prior.size) {
                largest = Some(metrics);
            }
        }
        // Avoid pushing every line sideways when Enter creates item 10.
        if let Some(metrics) = largest
            && matches!(
                self.style,
                NumberingStyle::Decimal
                    | NumberingStyle::Paren
                    | NumberingStyle::Circle
                    | NumberingStyle::Box
            )
        {
            // Some fallback fonts have no tabular figures.
            for value in [10, 88] {
                widest = widest
                    .max(Label::new(ui, self.style, &self.style.format(value), metrics).width);
            }
        }
        widest
    }

    fn draw(&self, ui: &mut Ui<'_>, index: usize, width: f32, metrics: TextMetrics, color: Color) {
        let label = self.label(index);
        let marker = Label::new(ui, self.style, &label, metrics);
        let draw_text = |ui: &mut Ui<'_>, align, height| {
            ui.text(&label)
                .w_fill()
                .font(marker.font.kind)
                .font_weight(marker.font.weight)
                .tabular_nums(marker.font.tabular_nums)
                .text_size(marker.font.size)
                .line_height(height)
                .text_align(align)
                .text_color(color);
        };
        ui.row()
            .w(width)
            .h(metrics.height())
            .justify_end()
            .items_center()
            .children(|ui| {
                if let Some(side) = marker.badge {
                    let radius = if self.style == NumberingStyle::Circle {
                        side * 0.5
                    } else {
                        side * 0.1
                    };
                    ui.column()
                        .w(marker.width)
                        .h(side)
                        .center()
                        .border(1, color)
                        .rounded(radius)
                        .children(|ui| {
                            draw_text(ui, Align::Center, side);
                        });
                } else {
                    draw_text(ui, Align::End, metrics.height());
                }
            });
    }
}

struct Label {
    font: Font,
    width: f32,
    badge: Option<f32>,
}

impl Label {
    fn new(ui: &Ui<'_>, style: NumberingStyle, label: &str, metrics: TextMetrics) -> Self {
        let badge = matches!(style, NumberingStyle::Circle | NumberingStyle::Box)
            .then(|| (metrics.size * 1.3).min(metrics.height()));
        let size = badge.map_or(metrics.size, |side| side * 0.75);
        let mut font = Font::new(FontKind::Custom(0), size).tabular_nums();
        if metrics.level.is_some() {
            font = font.bold();
        }
        let text = ui.measure_text(font, label).ceil();
        let width = badge.map_or(text, |side| (text + size * 0.3 + 2.).max(side));
        Self { font, width, badge }
    }
}
