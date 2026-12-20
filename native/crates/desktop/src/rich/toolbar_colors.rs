use crate::Palette;
use cpui::{Color, CursorIcon, Font, Key, Rect, Ui};
use noteboard_document::Format;
use noteboard_settings::TextStylePair;

pub(crate) const DEFAULT_HIGHLIGHT: u32 = 0xfef08a;

#[cfg(not(test))]
use noteboard_settings::text_style_preference as shared_text_style;

// Offscreen tests have isolated in-memory preferences, as does Preferences::load().
#[cfg(test)]
thread_local! {
    static TEST_STYLE: std::cell::Cell<TextStylePair> = const { std::cell::Cell::new(noteboard_settings::DEFAULT_TEXT_STYLE) };
}

#[cfg(test)]
fn shared_text_style() -> TextStylePair {
    TEST_STYLE.get()
}

pub(crate) fn text_style_preference(format: Format) -> TextStylePair {
    let (ink, highlight) = shared_text_style();
    match format {
        Format::Markdown => (ink, Some(DEFAULT_HIGHLIGHT)),
        Format::NoteBoard => (ink, highlight),
    }
}

pub(crate) fn remember_text_style(
    ui: &mut Ui<'_>,
    format: Format,
    mut previous: TextStylePair,
    mut selected: TextStylePair,
) {
    if format == Format::Markdown {
        if previous.0 == selected.0 {
            return;
        }
        // Markdown's fixed yellow and clear command leave the NB preference intact.
        previous.1 = shared_text_style().1;
        selected.1 = previous.1;
    }
    if previous == selected {
        return;
    }
    #[cfg(not(test))]
    if let Err(error) = noteboard_settings::remember_text_style(previous, selected) {
        ui.toast("无法保存文字配色偏好").description(error).danger();
    }
    #[cfg(test)]
    {
        let _ = ui;
        TEST_STYLE.set(selected);
    }
}

/// Web 1.0.5 keeps authored colors and derives their dark-screen equivalents in HSL.
pub(crate) fn screen_fill(color: Color, palette: Palette) -> Color {
    let max = color.r.max(color.g).max(color.b);
    let min = color.r.min(color.g).min(color.b);
    let lightness = (max + min) * 0.5;
    if !palette.dark || lightness <= 0.23 {
        return color;
    }
    let delta = max - min;
    if delta == 0. {
        return Color::hex(0x333333).alpha(color.a);
    }
    let saturation = delta / (1. - (2. * lightness - 1.).abs());
    let chroma = 0.4 * (saturation * 0.75).min(0.52);
    let channel = |value| (value - min) / delta * chroma + 0.2 - chroma / 2.;
    Color {
        r: channel(color.r),
        g: channel(color.g),
        b: channel(color.b),
        a: color.a,
    }
}

pub(crate) fn screen_ink(ink: Color, background: Color) -> Color {
    fn luminance(color: Color) -> f32 {
        let linear = |v: f32| {
            if v <= 0.04045 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * linear(color.r) + 0.7152 * linear(color.g) + 0.0722 * linear(color.b)
    }
    let bg = luminance(background);
    let contrast = |color| {
        let fg = luminance(color);
        (bg.max(fg) + 0.05) / (bg.min(fg) + 0.05)
    };
    if contrast(ink) >= 4.5 {
        return ink;
    }
    let candidates = [Color::hex(0), Color::hex(0xffffff)].map(|end| {
        if contrast(end) < 4.5 {
            return (f32::INFINITY, end);
        }
        let (mut low, mut high) = (0., 1.);
        for _ in 0..12 {
            let mid = (low + high) * 0.5;
            if contrast(ink.mix(end, mid)) >= 4.5 {
                high = mid;
            } else {
                low = mid;
            }
        }
        (high, ink.mix(end, high))
    });
    if candidates[0].0 < candidates[1].0 {
        candidates[0].1
    } else {
        candidates[1].1
    }
}

pub(crate) fn style_swatches(
    ui: &mut Ui<'_>,
    palette: Palette,
    title: &str,
    reset: &str,
    colors: &[(u32, &str)],
    text: bool,
    current: Option<u32>,
) -> Option<Option<u32>> {
    if !title.is_empty() {
        ui.text(title).text_size(12.).text_color(palette.muted);
    }
    let mut change = None;
    let mut responses = Vec::with_capacity(colors.len() + 1);
    let mut next_focus = None;
    let side = ((ui.available_width() - 35.) / 8.).clamp(16., 22.);
    for start in (0..=colors.len()).step_by(8) {
        ui.row().gap(5).children(|ui| {
            for index in start..(start + 8).min(colors.len() + 1) {
                let (value, name) = index
                    .checked_sub(1)
                    .map(|i| (Some(colors[i].0), colors[i].1))
                    .unwrap_or((None, reset));
                let selected = value == current;
                let response = ui
                    .canvas(side, side)
                    .keys(&[
                        Key::Enter,
                        Key::Space,
                        Key::Left,
                        Key::Right,
                        Key::Up,
                        Key::Down,
                        Key::Home,
                        Key::End,
                    ])
                    .aria_role(cpui::accesskit::Role::Button)
                    .aria_label(name)
                    .paint(|p| {
                        let border = if selected || p.response().focused() {
                            palette.accent
                        } else if p.response().hovered() {
                            palette.muted
                        } else {
                            palette.border
                        };
                        let rect = Rect::new(0., 0., side, side);
                        p.rounded(rect, 3., border);
                        let color = value.map(Color::hex);
                        let fill = if text {
                            palette.paper
                        } else {
                            color
                                .map(|c| screen_fill(c, palette))
                                .unwrap_or(palette.paper)
                        };
                        let inset = if selected { 2. } else { 1. };
                        p.rounded(rect.inset(inset, inset), 2., fill);
                        if text {
                            let font = Font::ui(15.);
                            p.text(
                                font,
                                ((side - p.measure(font, "A")) / 2., (side - 18.) / 2.),
                                "A",
                                screen_ink(color.unwrap_or(palette.ink), fill),
                            );
                        } else if color.is_none() {
                            p.line((2., side - 2.), (side - 2., 2.), 1., palette.accent);
                        }
                    });
                if response.hovered() {
                    ui.set_cursor(CursorIcon::Pointer);
                }
                ui.tooltip(&response, name);
                if response.focused() {
                    let count = colors.len() + 1;
                    for (key, offset) in [
                        (Key::Left, -1),
                        (Key::Right, 1),
                        (Key::Up, -8),
                        (Key::Down, 8),
                    ] {
                        if ui.key_pressed_on(&response, key) {
                            next_focus =
                                Some((index as isize + offset).rem_euclid(count as isize) as usize);
                        }
                    }
                    if ui.key_pressed_on(&response, Key::Home) {
                        next_focus = Some(0);
                    }
                    if ui.key_pressed_on(&response, Key::End) {
                        next_focus = Some(count - 1);
                    }
                }
                responses.push(response);
                if response.clicked()
                    || ui.key_pressed_on(&response, Key::Enter)
                    || ui.key_pressed_on(&response, Key::Space)
                {
                    change = Some(value);
                }
            }
        });
    }
    if let Some(index) = next_focus {
        ui.focus(&responses[index]);
    }
    change
}
