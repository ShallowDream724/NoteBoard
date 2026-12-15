use crate::Palette;
use cpui::{CursorIcon, Font, IconName, Key, Rect, Response, Ui};
use noteboard_document::SemanticAnchor;

#[derive(Clone, Copy)]
pub(super) enum Kind {
    Annotation { table: bool },
    Bookmark,
}

pub(super) const SIZE: f32 = 16.0;
pub(super) const NOTE_GAP: f32 = 22.0;
pub(super) const BOOKMARK_GAP: f32 = 19.0;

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
            Self::Bookmark => 20.0,
        }
    }
}

pub(super) fn show(
    ui: &mut Ui<'_>,
    kind: Kind,
    x: f32,
    y: f32,
    palette: Palette,
) -> (Response, bool) {
    let size = kind.size();
    let label = match kind {
        Kind::Annotation { .. } => "补充说明",
        Kind::Bookmark => "在书签面板查看",
    };
    ui.column()
        .w(0)
        .h(0)
        .self_start()
        .justify_self_start()
        .offset(x, y)
        .children(|ui| {
            let response = ui
                .canvas(size, size)
                .keys(&[Key::Enter, Key::Space])
                .aria_role(cpui::accesskit::Role::Button)
                .aria_label(label)
                .paint(|p| {
                    let bounds = Rect::new(0.0, 0.0, size, size);
                    let focus = p.response().focus_ring() > 0.0;
                    let active = p.response().hovered() || focus;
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
                        Kind::Bookmark => {
                            if active {
                                p.rounded(
                                    bounds,
                                    4.,
                                    palette.accent.alpha(if focus { 0.24 } else { 0.10 }),
                                );
                            }
                            p.icon(
                                IconName::Bookmark,
                                Rect::new(2.0, 2.0, 16.0, 16.0),
                                palette.accent,
                            )
                        }
                    }
                });
            if response.hovered() {
                if matches!(kind, Kind::Bookmark) {
                    ui.set_cursor(CursorIcon::Pointer);
                    ui.tooltip(&response, label);
                } else {
                    ui.set_cursor(CursorIcon::Help);
                }
            }
            (
                response,
                response.clicked()
                    || ui.key_pressed_on(&response, Key::Enter)
                    || ui.key_pressed_on(&response, Key::Space),
            )
        })
}
