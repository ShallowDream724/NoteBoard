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

/// Corner radius of a disclosure triangle that sits on its own, in units of the 12-unit box.
pub(crate) const ROUND: f32 = 1.4;
/// Corner radius of a small triangle in a dense column (outline, gutter): the points soften,
/// the shape stays crisp at 10 to 12 px.
pub(crate) const SOFT: f32 = 0.75;

/// Fills the disclosure triangle in `rect`, a quarter turn per unit of `turn`, its corners
/// rounded by `corner` units of the 12-unit box.
pub(crate) fn paint(p: &mut Painter<'_>, rect: Rect, color: Color, turn: f32, corner: f32) {
    let at = rotate(rect, turn);
    let points = [at(3., 1.75), at(10., 6.), at(3., 10.25)];
    let path = rounded_triangle(points, corner * rect.w / 12.);
    p.fill_path(&path, FillRule::NonZero, color);
}

/// The triangle through `points` with each corner replaced by a circular arc of `radius`,
/// tangent to both sides.
fn rounded_triangle(points: [(f32, f32); 3], radius: f32) -> Path {
    let unit = |(x, y): (f32, f32)| {
        let length = x.hypot(y).max(f32::EPSILON);
        (x / length, y / length)
    };
    let mut path = Path::new();
    for index in 0..3 {
        let corner = points[index];
        let previous = points[(index + 2) % 3];
        let next = points[(index + 1) % 3];
        let back = unit((previous.0 - corner.0, previous.1 - corner.1));
        let ahead = unit((next.0 - corner.0, next.1 - corner.1));
        let angle = (back.0 * ahead.0 + back.1 * ahead.1).clamp(-1., 1.).acos();
        let cut = radius / (angle / 2.).tan();
        let from = (corner.0 + back.0 * cut, corner.1 + back.1 * cut);
        let to = (corner.0 + ahead.0 * cut, corner.1 + ahead.1 * cut);
        // A cubic follows a circular arc of this sweep to within a fraction of a pixel.
        let handle = 4. / 3. * ((std::f32::consts::PI - angle) / 4.).tan() * radius;
        if index == 0 {
            path.move_to(from.0, from.1);
        } else {
            path.line_to(from.0, from.1);
        }
        path.cubic_to(
            from.0 - back.0 * handle,
            from.1 - back.1 * handle,
            to.0 - ahead.0 * handle,
            to.1 - ahead.1 * handle,
            to.0,
            to.1,
        );
    }
    path.close();
    path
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
