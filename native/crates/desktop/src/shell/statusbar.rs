use cpui::{Button, Color, Element, Style, Ui};

pub(super) fn height(ui: &Ui<'_>) -> f32 {
    (ui.theme().font_size + 10.0).max(24.0)
}

/// The drawn size of status bar text, for measuring and button metrics.
pub(super) fn font_size(ui: &Ui<'_>) -> f32 {
    ui.theme().font_size - 1.0
}

/// The same size for `text_size`, which applies the system text size itself.
pub(super) fn text_size(ui: &Ui<'_>) -> f32 {
    ui.theme().with_text_scale(1.).font_size - 1.0
}

pub(super) fn button<'ui, 'frame>(
    ui: &'ui mut Ui<'frame>,
    label: &str,
) -> Element<'ui, 'frame, Button> {
    button_with_padding(ui, label, 9.0)
}

pub(super) fn button_with_padding<'ui, 'frame>(
    ui: &'ui mut Ui<'frame>,
    label: &str,
    padding: f32,
) -> Element<'ui, 'frame, Button> {
    let theme = ui.theme();
    let (height, font_size) = (height(ui), font_size(ui));
    ui.button(label)
        .ghost()
        .metrics(height, padding, 0.0, font_size, 13.0)
        .colors(
            theme.muted.alpha(0.0),
            theme.muted,
            theme.muted.mix(theme.foreground, 0.08),
            theme.muted_foreground,
            theme.foreground,
        )
}

pub(super) fn field(ui: &mut Ui<'_>, label: &str, color: Color, tooltip: &str) {
    let font_size = text_size(ui);
    ui.container(Style::row().h(height(ui)).px(9.0))
        .children(|ui| {
            ui.text(label)
                .text_size(font_size)
                .text_color(color)
                .tooltip(tooltip);
        });
}

pub(super) fn divider(ui: &mut Ui<'_>) {
    ui.container(Style::row().size(1, 12).bg(ui.theme().border))
        .children(|_| ());
}
