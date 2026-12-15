//! Disclosure controls share the 12-unit geometry and easing of DisclosureTriangle.tsx.
use cpui::{Color, FillRule, Motion, Painter, Path, Rect, Ui};

/// Call inside the stable key of the row or block, including when its icon is hidden.
pub(crate) fn turn(ui: &mut Ui<'_>, expanded: bool) -> f32 {
    ui.animate_with(
        "disclosure-turn",
        f32::from(expanded),
        Motion::new(0.15).cubic_bezier(0.25, 0.1, 0.25, 1.0),
    )
}

fn rotate(rect: Rect, turn: f32) -> impl Fn(f32, f32) -> (f32, f32) {
    let (sin, cos) = (turn * std::f32::consts::FRAC_PI_2).sin_cos();
    move |x, y| {
        let (x, y) = (x - 6., y - 6.);
        (
            rect.x + (6. + x * cos - y * sin) * rect.w / 12.,
            rect.y + (6. + x * sin + y * cos) * rect.h / 12.,
        )
    }
}

pub(crate) fn paint(p: &mut Painter<'_>, rect: Rect, color: Color, turn: f32) {
    let at = rotate(rect, turn);
    let (a, b, c) = (at(3., 1.5), at(9., 6.), at(3., 10.5));
    let mut path = Path::new();
    path.move_to(a.0, a.1)
        .line_to(b.0, b.1)
        .line_to(c.0, c.1)
        .close();
    p.fill_path(&path, FillRule::NonZero, color);
}

pub(super) fn chevron(p: &mut Painter<'_>, rect: Rect, color: Color, turn: f32) {
    let at = rotate(rect, turn);
    let tip = at(7.5, 6.);
    let stroke = rect.w * 1.25 / 12.;
    p.line(at(4.25, 2.75), tip, stroke, color);
    p.line(tip, at(4.25, 9.25), stroke, color);
}

pub(crate) fn indicator(ui: &mut Ui<'_>, open: bool, size: f32, ink: Color) {
    let turn = turn(ui, open);
    ui.canvas(size, size).decorative().paint(|p| {
        chevron(p, Rect::new(0., 0., size, size), ink, turn);
    });
}

pub(crate) fn button(ui: &mut Ui<'_>, open: bool, ink: Color, label: &str, caption: bool) -> bool {
    let font = cpui::Font::ui(13.);
    let width = if caption {
        ui.measure_text(font, label) + 32.
    } else {
        16.
    };
    ui.stack().size(width, 26).children(|ui| {
        let hit = ui
            .button("")
            .ghost()
            .aria_label(label)
            .w(width)
            .metrics(26., 1., 4., 12., 12.)
            .response();
        if !caption {
            ui.tooltip(&hit, label);
        }
        ui.row()
            .size(width, 26)
            .items_center()
            .pl(if caption { 6. } else { 2. })
            .gap(6)
            .children(|ui| {
                indicator(ui, open, 12., ink);
                if caption {
                    ui.text(label).text_size(font.size).text_color(ink);
                }
            });
        hit.clicked()
    })
}
