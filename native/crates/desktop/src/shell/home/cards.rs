use cpui::{Color, CursorIcon, FontWeight, Key, Style, Ui, accesskit::Role};

use super::{Action, icons::Symbol};
use crate::{Palette, app::home::NewDocument, file_icons, ui_size::Sizer};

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
    /// Interface sizes at the current interface font size and system text size.
    pub size: Sizer,
}

impl Colors {
    pub fn new(p: Palette, ui: &Ui<'_>) -> Self {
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
            size: Sizer::of(ui),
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
    let gap = if single_column { 2. } else { 6. };
    let z = colors.size;
    let row = z.len(if single_column { 42. } else { 38. });
    let (pad, icon, spacing) = (10., z.icon(21.), 11.);
    let widths: Vec<(f32, f32)> = entries
        .iter()
        .filter(|entry| entry.visible(pure_markdown))
        .map(|entry| {
            let title = entry.name.trim_start_matches("新建").trim_start();
            let extension = format!(".{}", entry.extension);
            (
                z.width(ui, 14., FontWeight::NORMAL, title),
                z.width(ui, 12., FontWeight::NORMAL, &extension),
            )
        })
        .collect();
    let longest = widths.iter().map(|w| w.0).fold(0., f32::max);
    // As many columns as keep every name whole, at most three.
    let need = 2. * pad + icon + spacing + longest;
    let columns = if single_column {
        1
    } else {
        (((width + gap) / (need + gap)).floor() as u32).clamp(1, 3)
    };
    let slot = (width - (columns - 1) as f32 * gap) / columns as f32;
    // Extensions are hints: shown for every entry or none, and dropped before a name shortens.
    let room = slot - 2. * pad - icon - spacing;
    let hint = widths.iter().all(|(name, ext)| name + spacing + ext <= room);
    let mut selected = None;
    ui.grid_cols(columns).w(width).gap(gap).children(|ui| {
        for &entry in entries.iter().filter(|entry| entry.visible(pure_markdown)) {
            ui.key(entry.extension, |ui| {
                let label = entry.label();
                let icon_file = format!("file.{}", entry.extension);
                let title = entry.name.trim_start_matches("新建").trim_start();
                let extension = format!(".{}", entry.extension);
                let hit = button(ui, &label, (slot, row), colors, disabled, |ui| {
                    ui.row()
                        .size(slot, row)
                        .px(pad)
                        .gap(spacing)
                        .items_center()
                        .children(|ui| {
                            ui.image(file_icons::bitmap(&icon_file, false, false, colors.dark))
                                .size(icon, icon);
                            ui.text(title)
                                .text_size(z.text(14.))
                                .text_color(colors.ink)
                                .w_fill()
                                .truncate();
                            if hint {
                                ui.text(&extension)
                                    .text_size(z.text(12.))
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

/// The width a compact tool needs to show `title` in full.
pub(super) fn tool_fit(ui: &Ui<'_>, title: &str, colors: &Colors) -> f32 {
    let z = colors.size;
    2. * 8. + z.icon(16.) + 7. + z.width(ui, 13., FontWeight::NORMAL, title)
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
    let z = colors.size;
    let compact = width < z.len(130.);
    let height = z.len(if compact { 34. } else { 38. });
    let hit = button(ui, label, (width, height), colors, disabled, |ui| {
        ui.row()
            .size(width, height)
            .px(if compact { 8 } else { 12 })
            .gap(if compact { 7 } else { 13 })
            .items_center()
            .children(|ui| {
                symbol.show(
                    ui,
                    z.icon(if compact { 16. } else { 17. }),
                    colors.secondary,
                    colors.theme,
                );
                ui.text(title)
                    .text_size(z.text(13.))
                    .text_color(if compact {
                        colors.secondary
                    } else {
                        colors.ink
                    })
                    .w_fill()
                    .truncate();
            });
    });
    !disabled && activated(ui, &hit)
}
