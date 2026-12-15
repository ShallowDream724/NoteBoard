use cpui::{Color, CursorIcon, Key, Style, Ui, accesskit::Role};

use super::{Action, icons::Symbol};
use crate::{Palette, app::home::NewDocument, file_icons};

#[derive(Clone, Copy)]
pub(super) struct Colors {
    pub paper: Color,
    pub ink: Color,
    pub heading: Color,
    pub secondary: Color,
    pub accent: Color,
    pub border: Color,
    pub hover: Color,
    pub active: Color,
    pub dark: bool,
    pub theme: usize,
}

impl From<Palette> for Colors {
    fn from(p: Palette) -> Self {
        Self {
            paper: p.paper,
            ink: p.ink,
            heading: p.heading,
            secondary: p.muted,
            accent: p.accent_strong,
            border: p.border,
            hover: p.hover,
            active: p.active,
            dark: p.dark,
            theme: usize::from(p.amber) + 2 * usize::from(p.dark),
        }
    }
}

// One accessible target per row, including the icon and the secondary text.
pub(super) fn button(
    ui: &mut Ui<'_>,
    label: &str,
    size: (f32, f32),
    colors: &Colors,
    disabled: bool,
    contents: impl FnOnce(&mut Ui<'_>),
) -> cpui::Response {
    let (width, height) = size;
    let hit = ui
        .container(
            Style::stack()
                .size(width, height)
                .rounded(7)
                .opacity(if disabled { 0.5 } else { 1. }),
        )
        .disabled(disabled)
        .hover(|s| s.bg(colors.hover))
        .active(|s| s.bg(colors.active))
        .children(|ui| {
            contents(ui);
            ui.canvas(width, height)
                .keys(&[Key::Enter, Key::Space])
                .rounded(7)
                .aria_role(Role::Button)
                .aria_label(label)
                .paint(|_| {})
        });
    if !disabled && hit.hovered() {
        ui.set_cursor(CursorIcon::Pointer);
    }
    hit
}

pub(super) fn activated(ui: &Ui<'_>, hit: &cpui::Response) -> bool {
    hit.clicked() || ui.key_pressed_on(hit, Key::Enter) || ui.key_pressed_on(hit, Key::Space)
}

pub(super) fn formats(
    ui: &mut Ui<'_>,
    entries: &[NewDocument],
    width: f32,
    single_column: bool,
    disabled: bool,
    pure_markdown: bool,
    colors: &Colors,
) -> Option<Action> {
    let columns = if single_column {
        1
    } else if width >= 620. {
        3
    } else if width >= 330. {
        2
    } else {
        1
    };
    let gap = if single_column { 2. } else { 6. };
    let row = if single_column { 38. } else { 36. };
    let slot = (width - (columns - 1) as f32 * gap) / columns as f32;
    let mut selected = None;
    ui.grid_cols(columns).w(width).gap(gap).children(|ui| {
        for &entry in entries.iter().filter(|entry| entry.visible(pure_markdown)) {
            ui.key(entry.extension, |ui| {
                let label = entry.label();
                let icon_file = format!("file.{}", entry.extension);
                let title = entry.name.trim_start_matches("新建").trim_start();
                let hit = button(ui, &label, (slot, row), colors, disabled, |ui| {
                    ui.row()
                        .size(slot, row)
                        .px(9)
                        .gap(10)
                        .items_center()
                        .children(|ui| {
                            ui.image(file_icons::bitmap(&icon_file, false, false, colors.dark))
                                .size(19, 19);
                            ui.text(title)
                                .text_size(13)
                                .text_color(colors.ink)
                                .w_fill()
                                .truncate();
                            if slot >= 202. {
                                ui.text(format!(".{}", entry.extension))
                                    .text_size(11)
                                    .text_color(colors.secondary);
                            }
                        });
                });
                ui.tooltip(&hit, format!("{label} · {}", entry.description));
                if !disabled && activated(ui, &hit) {
                    selected = Some(Action::New(entry));
                }
            });
        }
    });
    selected
}

pub(super) fn tool(
    ui: &mut Ui<'_>,
    symbol: Symbol,
    label: &str,
    title: &str,
    width: f32,
    disabled: bool,
    colors: &Colors,
) -> bool {
    let hit = button(ui, label, (width, 34.), colors, disabled, |ui| {
        ui.row()
            .size(width, 34.)
            .px(9)
            .gap(9)
            .items_center()
            .children(|ui| {
                symbol.show(ui, 16., colors.secondary, colors.theme);
                ui.text(title)
                    .text_size(13)
                    .text_color(colors.ink)
                    .w_fill()
                    .truncate();
            });
    });
    !disabled && activated(ui, &hit)
}
