//! Draws the layout tree in preorder.

use cpui_render::{Color, Direction, Font, Frame, Rect, Stroke};

use crate::app::App;
use crate::context::Context;
use crate::element::{Cmd, Content};
use crate::style::{Align, Style};
use crate::theme::Theme;
use crate::ui::Shapes;

pub(crate) fn paint<A: App>(ctx: &Context, frame: &mut Frame<'_>, app: &mut A) {
    // Base rects go first; the renderer skips them when filling the background.
    if !ctx.base.is_empty() {
        frame.base(&ctx.base);
    }
    // Floating layers stack in declaration order.
    for layer in 0..=ctx.top_layer {
        paint_layer(ctx, frame, app, layer);
    }
}

fn paint_layer<A: App>(ctx: &Context, frame: &mut Frame<'_>, app: &mut A, layer: u16) {
    let n = ctx.tree.nodes.len();
    let mut i = 0;
    while i < n {
        if ctx.layers[i] != layer {
            i += 1;
            continue;
        }
        let node = &ctx.tree.nodes[i];
        let out = node.style.outset();
        let r = node.rect;
        let reach = Rect::new(r.x - out, r.y - out, r.w + 2.0 * out, r.h + 2.0 * out);
        let seen = ctx.clips[i].intersect(reach);
        if seen.w <= 0.0 || seen.h <= 0.0 || ctx.opacities[i] <= 0.0 {
            // An invisible clipping container hides its whole subtree.
            i = if node.style.clip || ctx.opacities[i] <= 0.0 {
                node.end as usize
            } else {
                i + 1
            };
            continue;
        }
        let opacity = ctx.opacities[i];
        if opacity < 1.0 {
            frame.with_opacity(opacity, |frame| paint_node(ctx, frame, app, i));
        } else {
            paint_node(ctx, frame, app, i);
        }
        i += 1;
    }
}

fn paint_node<A: App>(ctx: &Context, frame: &mut Frame<'_>, app: &mut A, i: usize) {
    let theme = &ctx.theme;
    let node = &ctx.tree.nodes[i];
    let (style, rect, clip) = (&node.style, node.rect, ctx.clips[i]);
    let visible = clip.intersect(rect);
    if !ctx.based[i] {
        decorate(frame, style, rect, clip);
    }

    let pad = style.padding;
    let inner = Rect::new(
        rect.x + pad.left,
        rect.y + pad.top,
        rect.w - pad.left - pad.right,
        rect.h - pad.top - pad.bottom,
    );
    match &ctx.elements[i] {
        Content::Box => {}
        Content::Text {
            text,
            font,
            color,
            lines,
            ellipsis,
            align,
            selection,
            ..
        } => {
            let face = *font;
            let whole = &ctx.strings[text.start as usize..text.end as usize];
            let mut paragraphs = crate::wrap::Paragraphs::new(whole);
            let mut dir_of = |a: u32| paragraphs.dir((a - text.start) as usize);
            // Left-to-right lines aligned to the start need no measuring.
            let start = |frame: &mut Frame<'_>, s: &str, dir: Direction, ellipsis: bool| {
                if *align == Align::Start && !dir.is_rtl() {
                    return inner.x;
                }
                let mut w = frame.measure(face, s);
                if ellipsis {
                    w += frame.measure(face, crate::wrap::ELLIPSIS);
                }
                inner.x + crate::wrap::align_offset(*align, (inner.w - w).max(0.0), dir)
            };
            // Selection background of the line `s` at byte `a` of `strings`, top left `(x, top)`.
            let selected = (text.start + selection.start, text.start + selection.end);
            let m = frame.metrics(face);
            let line = (m.ascent + m.descent).ceil();
            let highlight = |frame: &mut Frame<'_>, (a, s): (u32, &str), dir, x: f32, top: f32| {
                let lo = selected.0.max(a) as usize - a as usize;
                let hi = (selected.1.min(a + s.len() as u32)).saturating_sub(a) as usize;
                if lo < hi {
                    let (bands, n) = spans(frame, face, s, dir, lo..hi);
                    for &(x1, x2) in &bands[..n] {
                        let band = Rect::new(x + x1, top, x2 - x1, line);
                        frame.rect_clipped(band, 0.0, theme.selection, clip);
                    }
                }
            };
            let lines = &ctx.lines[lines.start as usize..lines.end as usize];
            if lines.len() <= 1 {
                let top = inner.y + (inner.h - line) / 2.0;
                let baseline = baseline_of(frame, top, &m, line);
                let (a, b) = lines.first().copied().unwrap_or((text.start, text.end));
                let s = &ctx.strings[a as usize..b as usize];
                let dir = dir_of(a);
                let x = start(frame, s, dir, *ellipsis);
                // The ellipsis goes at the text's end: on the left for right-to-left.
                let ell = crate::wrap::ELLIPSIS;
                let lead = if *ellipsis && dir.is_rtl() {
                    frame.text(face, (x, baseline), ell, *color, clip) - x
                } else {
                    0.0
                };
                highlight(frame, (a, s), dir, x + lead, top);
                let end = frame.text_line(face, (x + lead, baseline), s, dir, *color, clip);
                if *ellipsis && !dir.is_rtl() {
                    frame.text(face, (end, baseline), ell, *color, clip);
                }
            } else {
                let advance = crate::wrap::line_advance(line, face.size);
                let mut baseline = baseline_of(frame, inner.y, &m, line);
                for (i, &(a, b)) in lines.iter().enumerate() {
                    let s = &ctx.strings[a as usize..b as usize];
                    let dir = dir_of(a);
                    let x = start(frame, s, dir, false);
                    highlight(frame, (a, s), dir, x, inner.y + i as f32 * advance);
                    frame.text_line(face, (x, baseline), s, dir, *color, clip);
                    baseline += advance;
                }
            }
        }
        Content::Input {
            text,
            preedit,
            preedit_cursor,
            caret,
            selection,
            lines,
            caret_at,
            scroll,
            advance,
            placeholder,
            focused,
            size,
        } => {
            let area = clip.intersect(inner);
            let m = frame.metrics(Font::ui(*size));
            let line = (m.ascent + m.descent).ceil();
            let color = if *placeholder {
                theme.muted_foreground
            } else {
                theme.foreground
            };
            let strings = &ctx.strings;
            let p = &strings[preedit.start as usize..preedit.end as usize];
            let lines = &ctx.input_lines[lines.start as usize..lines.end as usize];
            let (sel, at) = (
                text.start + selection.start..text.start + selection.end,
                text.start + caret,
            );
            let caret_line = lines.iter().rposition(|&(a, _)| a <= at).unwrap_or(0);
            let x0 = inner.x - scroll.0;
            let value = &strings[text.start as usize..text.end as usize];
            let face = Font::ui(*size);
            let mut paragraphs = crate::wrap::Paragraphs::new(value);
            // With preedit text, the line that draws it sets the caret.
            let mut caret_x = inner.x + caret_at.0;
            for (i, &(a, b)) in lines.iter().enumerate() {
                let top = inner.y + i as f32 * advance - scroll.1;
                if top + line < area.y || top > area.bottom() {
                    continue;
                }
                let baseline = baseline_of(frame, top, &m, line);
                let s = &strings[a as usize..b as usize];
                let dir = paragraphs.dir((a - text.start) as usize);
                // A selection crossing the line end extends, to include the newline.
                let (lo, hi) = (sel.start.max(a), sel.end.min(b));
                if *focused && !sel.is_empty() && (lo < hi || (sel.start <= b && sel.end > b)) {
                    let range = (lo.min(b) - a) as usize..(hi.max(lo) - a) as usize;
                    let (bands, n) = spans(frame, face, s, dir, range);
                    for &(x1, x2) in &bands[..n] {
                        let band = Rect::new(x0 + x1, top, x2 - x1, line);
                        frame.rect_clipped(band, 0.0, theme.selection, area);
                    }
                    if sel.end > b {
                        let tail = *size * 0.3;
                        let end = x0 + frame.caret_x(face, s, dir, s.len());
                        let x = if dir.is_rtl() { end - tail } else { end };
                        let band = Rect::new(x, top, tail, line);
                        frame.rect_clipped(band, 0.0, theme.selection, area);
                    }
                }
                if i == caret_line && !p.is_empty() {
                    // Shape preedit with the text, for correct bidi and Arabic joining.
                    let head = &strings[a as usize..at as usize];
                    let tail = &strings[at as usize..b as usize];
                    let composed = [head, p, tail].concat();
                    let at = (head.len(), head.len() + p.len());
                    frame.text_line(face, (x0, baseline), &composed, dir, color, area);
                    let (bands, n) = spans(frame, face, &composed, dir, at.0..at.1);
                    for &(x1, x2) in &bands[..n] {
                        let underline = Rect::new(x0 + x1, baseline + 2.0, x2 - x1, 1.0);
                        frame.rect_clipped(underline, 0.0, theme.foreground, area);
                    }
                    // Thicker underline on the segment being converted; the caret ends it.
                    let (from, to) = (preedit_cursor.0 as usize, preedit_cursor.1 as usize);
                    if from < to {
                        let segment = at.0 + from..at.0 + to;
                        let (bands, n) = spans(frame, face, &composed, dir, segment);
                        for &(x1, x2) in &bands[..n] {
                            let underline = Rect::new(x0 + x1, baseline + 2.0, x2 - x1, 2.0);
                            frame.rect_clipped(underline, 0.0, theme.foreground, area);
                        }
                    }
                    caret_x = x0 + frame.caret_x(face, &composed, dir, at.0 + to);
                } else {
                    frame.text_line(face, (x0, baseline), s, dir, color, area);
                }
            }
            if *focused {
                let y = inner.y + caret_at.1;
                let bar = Rect::new(caret_x, y + (line - m.ascent - m.descent) / 2.0, 1.5, line);
                frame.rect_clipped(bar, 0.0, theme.accent, area);
            }
        }
        Content::Check {
            checked,
            mixed,
            hover,
        } => check(frame, theme, rect, clip, (*checked, *mixed, *hover)),
        Content::Radio { on, hover } => radio(frame, theme, rect, clip, *on, *hover),
        Content::Switch { on, hover, press } => {
            switch(frame, theme, rect, clip, (*on, *hover, *press))
        }
        Content::Drawing { cmds, .. } => {
            for cmd in &ctx.cmds[cmds.start as usize..cmds.end as usize] {
                replay(frame, cmd, &ctx.strings, (rect.x, rect.y), visible);
            }
        }
        Content::Image(bitmap) => {
            let (w, h) = bitmap.size();
            frame.pixels_scaled(inner, w, h, bitmap.rgba(), visible);
        }
        Content::Custom { key, .. } => {
            let key = *key;
            frame.within(visible, |frame| app.paint(key, frame, rect));
        }
    }
}

fn decorate(frame: &mut Frame<'_>, style: &Style, rect: Rect, clip: Rect) {
    let radius = style.radius;
    let opaque = style.background.is_some_and(|c| c.a >= 1.0);
    if let Some(s) = style.shadow {
        // A shadow shows around the box only, whatever the box is filled with.
        let covered = Some(frame.covered(rect, radius));
        frame.within(clip, |f| {
            f.shadow(rect, radius, s.blur, s.offset, s.color, covered)
        });
    }
    if let Some((w, color)) = style.ring {
        let outer = Rect::new(rect.x - w, rect.y - w, rect.w + 2.0 * w, rect.h + 2.0 * w);
        if opaque || radius <= 0.0 {
            // Skipping the box is enough: an opaque fill covers its corners next.
            let covered = frame.covered(rect, radius);
            frame.within(clip, |f| f.rect_except(outer, radius + w, color, covered));
        } else {
            // One path, so a translucent ring has no darker seams where its parts meet.
            let middle = rect.inset(-w / 2.0, -w / 2.0);
            let path = Stroke::rounded_rect(middle, radius + w / 2.0);
            frame.stroke(&path, w, color, clip);
        }
    }
    match (style.border, style.background) {
        // Opaque: fill with the border color, then inside, so the inner edge antialiases into it.
        (Some((w, border)), Some(bg)) if opaque => {
            frame.rect_clipped(rect, radius, border, clip);
            frame.rect_clipped(rect.inset(w, w), (radius - w).max(0.0), bg, clip);
        }
        (Some((w, border)), bg) => {
            if let Some(bg) = bg {
                frame.rect_clipped(rect, radius, bg, clip);
            }
            if radius > 0.0 {
                outline(frame, rect, radius, w, border, clip);
            } else {
                let covered = frame.covered(rect.inset(w, w), 0.0);
                frame.within(clip, |f| f.rect_except(rect, 0.0, border, covered));
            }
        }
        (None, Some(bg)) => frame.rect_clipped(rect, radius, bg, clip),
        (None, None) => {}
    }
}

/// Strokes `width` inside a rounded rect, leaving the inside clear.
fn outline(frame: &mut Frame<'_>, rect: Rect, radius: f32, width: f32, color: Color, clip: Rect) {
    let r = radius.min(rect.w / 2.0).min(rect.h / 2.0);
    let (x0, y0, x1, y1) = (rect.x, rect.y, rect.right(), rect.bottom());
    let (across, down) = (rect.w - 2.0 * r, rect.h - 2.0 * r);
    for edge in [
        Rect::new(x0 + r, y0, across, width),
        Rect::new(x0 + r, y1 - width, across, width),
        Rect::new(x0, y0 + r, width, down),
        Rect::new(x1 - width, y0 + r, width, down),
    ] {
        frame.rect_clipped(edge, 0.0, color, clip);
    }
    // Arcs are stroked separately to touch only the corners.
    let arc = r - width / 2.0;
    let quarter = std::f32::consts::FRAC_PI_2;
    for (cx, cy, from) in [
        (x0 + r, y0 + r, -2.0 * quarter),
        (x1 - r, y0 + r, -quarter),
        (x1 - r, y1 - r, 0.0),
        (x0 + r, y1 - r, quarter),
    ] {
        frame.stroke(
            &[Stroke::Arc(cx, cy, arc, from, from + quarter)],
            width,
            color,
            clip,
        );
    }
}

/// The edge of a checkbox or radio: stronger under the pointer, then the accent as it fills.
fn choice_edge(theme: &Theme, on: f32, hover: f32) -> Color {
    let off = theme.border_strong.mix(theme.muted_foreground, 0.5 * hover);
    off.mix(theme.accent.mix(theme.accent_hover, hover), on)
}

/// `checked` (0–1) fades in the fill and mark.
fn check(
    frame: &mut Frame<'_>,
    theme: &Theme,
    rect: Rect,
    clip: Rect,
    (checked, mixed, hover): (f32, f32, f32),
) {
    let r = theme.radius_sm;
    frame.rect_clipped(rect, r, choice_edge(theme, checked, hover), clip);
    let fill = theme.accent.mix(theme.accent_hover, hover);
    frame.rect_clipped(
        rect.inset(1.0, 1.0),
        r - 1.0,
        theme.surface.mix(fill, checked),
        clip,
    );
    if checked > 0.0 {
        let (x, y, w, h) = (rect.x, rect.y, rect.w, rect.h);
        let mark = [
            Stroke::Line(x + 0.27 * w, y + 0.52 * h, x + 0.44 * w, y + 0.69 * h),
            Stroke::Line(x + 0.44 * w, y + 0.69 * h, x + 0.74 * w, y + 0.33 * h),
        ];
        let ink = theme.accent_foreground;
        if mixed < 1.0 {
            frame.stroke(&mark, 1.8, ink.alpha(checked * (1.0 - mixed)), clip);
        }
        if mixed > 0.0 {
            let dash = [Stroke::Line(
                x + 0.28 * w,
                y + 0.5 * h,
                x + 0.72 * w,
                y + 0.5 * h,
            )];
            frame.stroke(&dash, 1.8, ink.alpha(checked * mixed), clip);
        }
    }
}

/// `on` (0–1) fades in the fill and dot.
fn radio(frame: &mut Frame<'_>, theme: &Theme, rect: Rect, clip: Rect, on: f32, hover: f32) {
    let r = rect.h / 2.0;
    frame.rect_clipped(rect, r, choice_edge(theme, on, hover), clip);
    let fill = theme.surface.mix(theme.accent.mix(theme.accent_hover, hover), on);
    frame.rect_clipped(rect.inset(1.0, 1.0), r - 1.0, fill, clip);
    if on > 0.0 {
        let d = rect.h * 0.38 * on;
        let dot = Rect::new(
            rect.x + (rect.w - d) / 2.0,
            rect.y + (rect.h - d) / 2.0,
            d,
            d,
        );
        frame.rect_clipped(dot, d / 2.0, theme.accent_foreground, clip);
    }
}

/// `on` (0–1) moves the knob and blends the track.
fn switch(
    frame: &mut Frame<'_>,
    theme: &Theme,
    rect: Rect,
    clip: Rect,
    (on, hover, press): (f32, f32, f32),
) {
    // The track deepens under the pointer.
    let off = theme.border_strong.mix(theme.muted_foreground, 0.3 * hover);
    let track = off.mix(theme.accent.mix(theme.accent_hover, hover), on);
    frame.rect_clipped(rect, rect.h / 2.0, track, clip);
    // Held, the knob stretches along its way, as if about to move.
    let d = rect.h - 4.0;
    let w = d + 4.0 * press;
    let knob = Rect::new(rect.x + 2.0 + on * (rect.w - 4.0 - w), rect.y + 2.0, w, d);
    frame.within(clip, |f| {
        f.shadow(knob, d / 2.0, 2.0, 1.0, Color::hex(0).alpha(0.18), None)
    });
    // White on the neutral track; on the accent it takes the accent's text color for contrast.
    let color = Color::hex(0xffffff).mix(theme.accent_foreground, on);
    frame.rect_clipped(knob, d / 2.0, color, clip);
}

/// Replays `cmd` offset by the canvas origin.
fn replay(frame: &mut Frame<'_>, cmd: &Cmd, strings: &str, (ox, oy): (f32, f32), clip: Rect) {
    match *cmd {
        Cmd::Rect {
            rect,
            color,
            radius,
        } => {
            frame.rect_clipped(
                Rect::new(rect.x + ox, rect.y + oy, rect.w, rect.h),
                radius,
                color,
                clip,
            );
        }
        Cmd::Line {
            from,
            to,
            width,
            color,
        } => {
            frame.stroke(
                &[Stroke::Line(from.0 + ox, from.1 + oy, to.0 + ox, to.1 + oy)],
                width,
                color,
                clip,
            );
        }
        Cmd::Circle {
            center,
            radius,
            width,
            color,
        } => {
            frame.stroke(
                &[Stroke::Circle(center.0 + ox, center.1 + oy, radius)],
                width,
                color,
                clip,
            );
        }
        Cmd::Text {
            at,
            text,
            font,
            color,
        } => {
            let m = frame.metrics(font);
            let s = &strings[text.0 as usize..text.1 as usize];
            let baseline = baseline_of(frame, at.1 + oy, &m, m.ascent + m.descent);
            frame.text(font, (at.0 + ox, baseline), s, color, clip);
        }
        Cmd::Icon { name, rect, color } => {
            // Snap to physical pixels: sharper lines and one shared mask per icon.
            let scale = frame.scale();
            let snap = |v: f32| (v * scale).round() / scale;
            let rect = Rect::new(snap(rect.x + ox), snap(rect.y + oy), rect.w, rect.h);
            let shapes = Shapes::of(name, rect);
            frame.stroke(shapes.as_slice(), shapes.width(), color, clip);
        }
        Cmd::Bitmap { rect, ref bitmap } => {
            let (w, h) = bitmap.size();
            let rect = Rect::new(rect.x + ox, rect.y + oy, rect.w, rect.h);
            frame.pixels_scaled(rect, w, h, bitmap.rgba(), clip);
        }
    }
}

/// Returns the selection's x spans in a line, at most [`SPANS`]; the rest are not drawn.
fn spans(
    frame: &mut Frame<'_>,
    face: Font,
    s: &str,
    dir: Direction,
    range: std::ops::Range<usize>,
) -> ([(f32, f32); SPANS], usize) {
    let mut bands = [(0.0, 0.0); SPANS];
    let mut n = 0;
    frame.selection_spans(face, s, dir, range, |x1, x2| {
        if n < SPANS {
            bands[n] = (x1, x2);
            n += 1;
        }
    });
    (bands, n)
}

/// More direction changes in one line are very rare.
const SPANS: usize = 16;

/// Returns the baseline of text in a line box `line` tall that starts at `top`, on a physical
/// pixel; see [`baseline_in`].
///
/// A whole logical pixel would be sharp too, but on a dense screen it moves the text up or down
/// by half a pixel depending on where the box happens to start, and off the icon beside it.
fn baseline_of(frame: &Frame<'_>, top: f32, m: &cpui_render::Metrics, line: f32) -> f32 {
    let scale = frame.scale();
    ((top + baseline_in(m, line)) * scale).round() / scale
}

/// Returns where the baseline lies in a line box `line` tall, from its top: where the capital
/// letters are in the middle of the box.
///
/// The middle of ascent and descent is not the middle of what is seen: fonts leave more room
/// above capitals than below the baseline, each by its own amount, so text would sit low and
/// beside an icon or a checkbox look off by a pixel. Han characters land in the middle too.
pub(crate) fn baseline_in(m: &cpui_render::Metrics, line: f32) -> f32 {
    match m.cap_height > 0.0 {
        true => (line + m.cap_height) / 2.0,
        // A font without capitals: the middle of its ascent and descent.
        false => (line - m.ascent - m.descent) / 2.0 + m.ascent,
    }
}
