use crate::Palette;
use cpui::{CursorIcon, FillRule, Font, Key, Painter, Path, Rect, Response, StrokeStyle, Ui};
use noteboard_document::SemanticAnchor;

#[cfg(test)]
#[path = "marker_tests.rs"]
mod tests;

#[derive(Clone, Copy)]
pub(super) enum Kind {
    Annotation { table: bool },
    Bookmark { inline: bool },
}

pub(super) const SIZE: f32 = 16.0;
pub(super) const NOTE_GAP: f32 = 22.0;
pub(super) const BOOKMARK_GAP: f32 = 18.0;

// A bookmark's full hit area is wider than the visible bookmark and than
// a note. Keep the same centers for both, including in a code header.
const SLOT: f32 = 24.;
const INSET: f32 = 4.;
const CENTER_Y: f32 = 18.;

#[derive(Clone, Copy, Default)]
pub(super) struct BlockMarkers {
    columns: usize,
    rows: usize,
    edge: Option<(f32, f32)>,
}

impl BlockMarkers {
    pub(super) fn new(
        annotations: &[super::annotations::Marker],
        bookmarks: &[super::navigation::BookmarkMarker],
        ui: &mut Ui<'_>,
    ) -> Self {
        // Inline marks reserve space in the text layout instead.
        let count = annotations.iter().filter(|m| m.endpoint.is_none()).count()
            + bookmarks.iter().filter(|m| m.endpoint.is_none()).count();
        if count == 0 {
            return Self::default();
        }
        let columns = count.min(((ui.available_width() * 0.25 / SLOT) as usize).max(2));
        Self {
            columns,
            rows: count.div_ceil(columns),
            edge: None,
        }
    }

    pub(super) fn width(self) -> f32 {
        if self.columns == 0 {
            0.
        } else {
            self.columns as f32 * SLOT + INSET
        }
    }

    pub(super) fn height(self) -> f32 {
        self.rows as f32 * SLOT
    }

    pub(super) fn align(&mut self, right: f32, center: f32) {
        self.edge = Some((right, center));
    }

    pub(super) fn on_media(&mut self, frame: Rect) {
        self.align(frame.right(), frame.y + CENTER_Y.min(frame.h * 0.5));
    }

    fn edge(self, block: Rect) -> (f32, f32) {
        self.edge.unwrap_or((block.right(), block.y + CENTER_Y))
    }

    pub(super) fn position(self, bounds: Rect, slot: usize, size: f32) -> (f32, f32) {
        let (right, center) = self.edge(bounds);
        let column = slot % self.columns;
        let row = slot / self.columns;
        let x = right - bounds.x - INSET - SLOT * (column as f32 + 0.5) - size * 0.5;
        let y = center - bounds.y + row as f32 * SLOT - size * 0.5;
        (x.max(0.), y.max(0.))
    }

    /// Aligned images and nested blocks only reserve the part of the gutter
    /// that actually crosses their top edge.
    pub(super) fn overlap(self, block: Rect, frame: Rect) -> f32 {
        let (right, center) = self.edge(block);
        let top = center - SLOT * 0.5;
        if self.columns == 0
            || frame.y >= top + self.height()
            || frame.bottom() <= top
            || frame.x >= right
        {
            return 0.;
        }
        (frame.right() - right + self.width()).clamp(0., self.width())
    }
}

#[derive(Default)]
pub(super) struct Decorations(Vec<(SemanticAnchor, f32)>);

#[derive(Clone, PartialEq)]
pub(super) struct Gap {
    pub child: usize,
    pub byte: usize,
    pub width: f32,
}

impl Decorations {
    pub(super) fn set(
        &mut self,
        annotations: &[super::annotations::Marker],
        bookmarks: &[super::navigation::BookmarkMarker],
    ) {
        self.0.clear();
        self.0.extend(
            annotations
                .iter()
                .filter_map(|m| Some((m.endpoint.clone()?, NOTE_GAP))),
        );
        self.0.extend(
            bookmarks
                .iter()
                .filter_map(|m| Some((m.endpoint.clone()?, BOOKMARK_GAP))),
        );
    }

    pub(super) fn gaps(&self, block: usize, path: &[usize]) -> Vec<Gap> {
        let mut gaps: Vec<_> = self
            .0
            .iter()
            .filter_map(|(anchor, width)| {
                let (&child, parent) = anchor.path.split_last()?;
                (anchor.block_index == block && parent == path).then_some(Gap {
                    child,
                    byte: anchor.byte_in_value,
                    width: *width,
                })
            })
            .collect();
        gaps.sort_by_key(|gap| (gap.child, gap.byte));
        gaps
    }
}

impl Kind {
    pub(super) fn size(self) -> f32 {
        match self {
            Self::Annotation { table: true } => 18.0,
            Self::Annotation { table: false } => SIZE,
            Self::Bookmark { inline: true } => 16.0,
            Self::Bookmark { inline: false } => 20.0,
        }
    }
}

fn ribbon(p: &mut Painter<'_>, palette: Palette, inline: bool, active: bool, focus: bool) {
    // Give the full-size ribbon a paper keyline so it also reads over photos.
    // Inline ribbons sit raised in the text gap, with a smaller silhouette.
    let (left, top, w, h) = if inline {
        (4., 2., 8., 11.)
    } else {
        (4., 2., 12., 16.)
    };
    let (right, bottom) = (left + w, top + h);
    let mut path = Path::new();
    path.move_to(left, top + 2.)
        .quad_to(left, top, left + 2., top)
        .line_to(right - 2., top)
        .quad_to(right, top, right, top + 2.)
        .line_to(right, bottom - 1.)
        .quad_to(right, bottom + 0.4, right - 1., bottom - 0.3)
        .line_to(left + w * 0.5, bottom - h * 0.25)
        .line_to(left + 1., bottom - 0.3)
        .quad_to(left, bottom + 0.4, left, bottom - 1.)
        .close();
    if active {
        let size = if inline { 16. } else { 20. };
        p.rounded(
            Rect::new(0., 0., size, size),
            4.,
            palette.paper.mix(palette.accent, 0.18),
        );
    }
    if !inline || focus {
        p.stroke_path(
            &path,
            StrokeStyle::new(2.),
            if focus { palette.ink } else { palette.paper },
        );
    }
    p.fill_path(&path, FillRule::NonZero, palette.accent);
}

pub(super) fn show(
    ui: &mut Ui<'_>,
    kind: Kind,
    x: f32,
    y: f32,
    palette: Palette,
    interactive: bool,
) -> (Response, bool) {
    let size = kind.size();
    let label = match kind {
        Kind::Annotation { .. } => "补充说明",
        Kind::Bookmark { .. } => "在书签面板查看",
    };
    ui.column()
        .w(0)
        .h(0)
        .self_start()
        .justify_self_start()
        .offset(x, y)
        .children(|ui| {
            let canvas = ui.canvas(size, size);
            let canvas = if interactive {
                canvas.keys(&[Key::Enter, Key::Space])
                    .aria_role(cpui::accesskit::Role::Button)
                    .aria_label(label)
            } else {
                canvas
            };
            let response = canvas.paint(|p| {
                    let bounds = Rect::new(0.0, 0.0, size, size);
                    let focus = interactive && p.response().focus_ring() > 0.0;
                    let active = interactive && (p.response().hovered() || focus);
                    match kind {
                        Kind::Annotation { .. } => {
                            let radius = size / 2.;
                            let center = (radius, radius);
                            let edge = if active {
                                palette.accent
                            } else {
                                palette.border.mix(palette.muted, 0.68)
                            };
                            let ink = if active {
                                palette.ink
                            } else {
                                palette.muted.mix(palette.ink, 0.2)
                            };
                            let bg = palette
                                .paper
                                .mix(palette.accent, if active { 0.14 } else { 0.07 });
                            p.rounded(bounds, radius, bg);
                            p.circle(center, radius - 0.5, if focus { 2. } else { 1. }, edge);
                            let font = Font::ui(11.).bold();
                            let x = (size - p.measure(font, "?")) * 0.5;
                            let y = (size - p.font_line_height(font)) * 0.5;
                            p.text(font, (x, y), "?", ink);
                        }
                        Kind::Bookmark { inline } => ribbon(p, palette, inline, active, focus),
                    }
                });
            if interactive && response.hovered() {
                if matches!(kind, Kind::Bookmark { .. }) {
                    ui.set_cursor(CursorIcon::Pointer);
                    ui.tooltip(&response, label);
                } else {
                    ui.set_cursor(CursorIcon::Help);
                }
            }
            (
                response,
                interactive && (response.clicked()
                    || ui.key_pressed_on(&response, Key::Enter)
                    || ui.key_pressed_on(&response, Key::Space)),
            )
        })
}
