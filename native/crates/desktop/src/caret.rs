use cpui::{Font, Ime, Painter, Rect};
use std::ops::Range;

/// CPUI's native inputs put the insertion point after the segment being converted.
pub(crate) fn preedit_prefix(ime: Ime<'_>) -> &str {
    let text = ime.preedit();
    &text[..ime.preedit_cursor().map_or(text.len(), |range| range.end)]
}

/// Keep both edges on device pixels, even when the canvas itself starts between
/// pixels. A large line gap or an inline formula shouldn't stretch the caret.
pub(crate) fn rect(
    p: &Painter<'_>,
    font: Font,
    x: f32,
    y: f32,
    line_height: f32,
    lane: Range<f32>,
) -> Rect {
    let scale = p.scale_factor();
    let origin = p.response().rect();
    let width = (1.5 * scale).round().max(1.);
    let height = (p.font_line_height(font).min(line_height - 2.) * scale).round().max(1.);
    let left = ((origin.x + lane.start) * scale).ceil();
    let right = ((origin.x + lane.end) * scale).floor() - width;
    let x = ((origin.x + x) * scale).round().clamp(left, right.max(left));
    let y = ((origin.y + y + line_height * 0.5) * scale - height * 0.5).round();
    Rect::new(x / scale - origin.x, y / scale - origin.y, width / scale, height / scale)
}
