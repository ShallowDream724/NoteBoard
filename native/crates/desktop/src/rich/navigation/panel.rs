mod bookmarks;
mod outline;
#[cfg(test)]
mod tests;
use super::*;
use crate::rich::{RichAction, glyphs::Glyph};
pub(super) use bookmarks::bookmark_color;
use cpui::{Color, Font, IconName, Key, Motion, Place, Rect, Response, Ui};
use std::{
    collections::BTreeSet,
    time::{Duration, Instant},
};

const PREVIEW_DELAY: Duration = Duration::from_millis(220);
const LEAVE_DELAY: Duration = Duration::from_millis(95);

#[derive(Default)]
pub(super) struct Surface {
    bookmarks_tab: bool,
    pub(super) peek: bool,
    hover_since: Option<Instant>,
    leave_since: Option<Instant>,
    initialized: bool,
    floating_height: Option<f32>,
    suppress_hover: bool,
    width: Option<f32>,
    resize: Option<(f32, f32)>,
    collapsed: BTreeSet<usize>,
    rows: Vec<usize>,
    rows_dirty: bool,
    revision: Option<u64>,
    rename: Option<(usize, String, bool)>,
    follow: Option<(usize, f32)>,
    active: Option<usize>,
    focus_tab: Option<Panel>,
    pub(super) bookmark_menu: Option<(usize, bool, Rect)>,
    batch_remove: bool,
}

impl Surface {
    pub(super) fn pin(&mut self) {
        self.initialized = true;
        self.peek = false;
        self.hover_since = None;
        self.leave_since = None;
    }

    pub(super) fn tab(&self) -> Panel {
        if self.bookmarks_tab {
            Panel::Bookmarks
        } else {
            Panel::Outline
        }
    }

    pub(super) fn select_bookmarks(&mut self) {
        self.bookmarks_tab = true;
        self.pin();
    }

    pub(super) fn sync_headings(&mut self, document: &Document, entries: &[Entry]) {
        self.rows_dirty = true;
        if let Some(old) = self.revision.replace(document.revision()) {
            self.collapsed = self
                .collapsed
                .iter()
                .filter_map(|&byte| {
                    let target = document.rebase_source_byte(old, byte)?;
                    entries
                        .binary_search_by_key(&target, |entry| entry.range.start)
                        .ok()
                        .map(|_| target)
                })
                .collect();
            self.rename = None;
            self.follow = None;
        }
    }
}

enum Action {
    Jump(Range<usize>),
    Return,
    Edit(RichAction),
}

impl RichView {
    pub(in crate::rich) fn draw_document_navigation(
        &mut self,
        ui: &mut Ui<'_>,
        document: &Document,
        version: u64,
        fallback: usize,
        palette: Palette,
        docked: bool,
        pane: f32,
        height: f32,
    ) -> Option<RichAction> {
        if let Some(result) = self.navigation.feedback.take() {
            match result {
                Ok(message) => { ui.toast(message).success(); }
                Err(message) => { ui.toast(message).danger(); }
            }
        }
        let selection = self.bookmark_selection(document).unwrap_or(fallback..fallback);
        let viewport = if docked {
            self.scroll.viewport
        } else {
            let viewport = self.scroll.viewport;
            ui.container_rect().map_or(viewport, |area| area.intersect(viewport))
        };
        if viewport.w <= 0.0 {
            ui.request_repaint();
            return None;
        }
        let inset = if pane <= 720.0 { 12.0 } else { 28.0 };
        let max_width = (if docked {
            pane * 0.45
        } else {
            pane - 2.0 * inset
        })
        .clamp(1.0, 480.0);
        let nav = &mut self.navigation;
        let width = nav
            .surface
            .width
            .unwrap_or(200.0)
            .clamp(200.0_f32.min(max_width), max_width);
        if !docked && (viewport.w < 42. || viewport.h < 38.) {
            return None;
        }
        let right = viewport.right() - inset;
        let top = viewport.y + if viewport.h < 150. { 6. } else { 56. };
        let now = ui.input().time.unwrap_or_else(Instant::now);
        let trigger = Rect::new(right - 30., top, 30., 30.);
        // Menus are declared before the document. Yield both paint and hits
        // only where they overlap, without toggling the user's pinned panel.
        if !docked && self.top_format_menu_open.get() {
            let footprint = if nav.panel.is_some() {
                Rect::new(
                    right - width - 5.,
                    top,
                    width + 10.,
                    nav.surface.floating_height.unwrap_or(height),
                )
            } else {
                trigger
            };
            if ui.overlay_intersects(footprint) {
                nav.surface.hover_since = None;
                if nav.surface.peek {
                    nav.close();
                }
                return None;
            }
        }
        let leaving = nav.surface.peek
            && nav
                .surface
                .leave_since
                .is_some_and(|since| now.saturating_duration_since(since) >= LEAVE_DELAY);
        let shown = ui.animate_with(
            "document-navigation-visibility",
            f32::from(nav.panel.is_some() && !leaving),
            Motion::new(0.13).cubic_bezier(0.25, 0.1, 0.25, 1.0),
        );
        if nav.panel.is_none() {
            ui.key("navigation-trigger", |ui| {
                ui.overlay(Place::At(trigger.x, trigger.y))
                    .scroll_through()
                    .w(30)
                    .children(|ui| {
                        let response = glyph_control(
                            ui,
                            palette,
                            "展开导航面板",
                            Glyph::List,
                            30.,
                            30.,
                            19.,
                            None,
                            false,
                        );
                        if activated(ui, &response) {
                            nav.panel = Some(nav.surface.tab());
                            nav.surface.pin();
                        } else if response.hovered()
                            && (ui.input().scroll != 0. || ui.input().scroll_x != 0.)
                        {
                            nav.surface.hover_since = None;
                            nav.surface.suppress_hover = true;
                        } else if pane > 720.
                            && response.hovered()
                            && !nav.surface.suppress_hover
                            && !ui.input().down
                        {
                            let since = *nav.surface.hover_since.get_or_insert(now);
                            let delay =
                                PREVIEW_DELAY.saturating_sub(now.saturating_duration_since(since));
                            if delay.is_zero() {
                                nav.surface.peek = true;
                                nav.surface.hover_since = None;
                                nav.panel = Some(nav.surface.tab());
                            } else {
                                ui.request_repaint_after(delay);
                            }
                        } else {
                            nav.surface.hover_since = None;
                            if !response.hovered() {
                                nav.surface.suppress_hover = false;
                            }
                        }
                        if nav.panel.is_some() {
                            ui.request_repaint();
                        }
                    })
            });
            return None;
        }
        let slot = self
            .scroll
            .window(self.scroll.offset + 40.0, 0.0)
            .rows
            .start;
        let visible_byte = self
            .visible_blocks
            .get(slot)
            .and_then(|&i| document.block_slice().get(i))
            .map_or(fallback, |b| b.range.end.saturating_sub(1));
        let padding = if width <= 126. { 4. } else { 10. };
        let available_height = if docked { height } else { (viewport.bottom() - top - 8.).max(1.) };
        let mut surface = if docked {
            ui.column().w(width).h(height).border(1, palette.border)
        } else {
            ui.overlay(Place::At(right - width, top))
                .w(width)
                .max_h(available_height)
                .opacity(shown)
                .rounded(8)
                .shadow(
                    12,
                    2,
                    if palette.dark {
                        Color::hex(0).alpha(0.18)
                    } else {
                        Color::hex(0x0f172a).alpha(0.05)
                    },
                )
        };
        surface = surface
            .bg(palette.paper)
            .overflow_hidden()
            .px(padding)
            .py(if docked { 12 } else { 10 });
        let (action, response) = surface.children_with_response(|ui| {
            nav.content(
                ui,
                document,
                version,
                selection,
                visible_byte,
                self.scroll.offset,
                palette,
                (width - 2. * padding).max(1.),
                available_height,
            )
        });
        let bounds = response.rect();
        if bounds.w > 0.0 {
            if !docked {
                nav.surface.floating_height = Some(bounds.h);
            }
            if !docked
                || !self.top_format_menu_open.get()
                || !ui.overlay_intersects(Rect::new(bounds.x - 4., bounds.y, 9., bounds.h))
            {
                nav.resize(ui, bounds, width, max_width, palette);
            }
            nav.track_preview(ui, now, bounds, trigger, shown);
        }
        match action? {
            Action::Jump(range) => {
                let heading = nav.panel == Some(Panel::Outline);
                self.quick_jump(document, version, fallback, range);
                if heading {
                    self.navigation.placement = Placement::Heading;
                }
            }
            Action::Return => self.quick_return(version),
            Action::Edit(action) => return Some(action),
        }
        ui.request_repaint();
        None
    }
}

impl Navigation {
    pub(in crate::rich) fn fit_pane(&mut self, document: &Document, version: u64, width: f32) {
        let compact = width <= 720.;
        if compact && self.surface.peek {
            self.close();
        }
        if std::mem::replace(&mut self.surface.initialized, true) || self.panel != Some(Panel::Outline) {
            return;
        }
        if !compact {
            self.update_outline(document, version);
        }
        if compact || self.outline.is_empty() && self.bookmarks.entries.is_empty() {
            self.close();
        }
    }

    fn track_preview(
        &mut self,
        ui: &mut Ui<'_>,
        now: Instant,
        bounds: Rect,
        trigger: Rect,
        shown: f32,
    ) {
        if !self.surface.peek {
            return;
        }
        // The resize grip straddles the left edge. The trigger remains a safe
        // landing area while the overlay moves into its final position.
        let inside = ui.pointer().is_some_and(|(x, y)| {
            trigger.contains(x, y)
                || (x >= bounds.x - 5.
                    && x <= bounds.right()
                    && y >= bounds.y
                    && y <= bounds.bottom())
        });
        if inside
            || ui.input().down
            || self.surface.resize.is_some()
            || self.surface.bookmark_menu.is_some()
            || self.surface.rename.is_some()
        {
            if self.surface.leave_since.take().is_some() {
                ui.request_repaint();
            }
            return;
        }
        let since = *self.surface.leave_since.get_or_insert(now);
        let remaining = LEAVE_DELAY.saturating_sub(now.saturating_duration_since(since));
        if !remaining.is_zero() {
            ui.request_repaint_after(remaining);
        } else if shown <= 0. {
            self.close();
            ui.request_repaint();
        }
    }

    pub(super) fn close(&mut self) {
        self.panel = None;
        self.surface.pin();
        self.surface.suppress_hover = true;
        self.surface.resize = None;
        self.surface.bookmark_menu = None;
        self.surface.rename = None;
        self.surface.batch_remove = false;
    }

    fn resize(&mut self, ui: &mut Ui<'_>, rect: Rect, width: f32, max: f32, palette: Palette) {
        let handle = ui
            .overlay(Place::At(rect.x - 4.0, rect.y))
            .scroll_through()
            .w(9)
            .children(|ui| {
                ui.canvas(9.0, rect.h)
                    .keys(&[Key::Left, Key::Right])
                    .aria_label("调整导航栏宽度")
                    .paint(|p| {
                        if p.response().hovered()
                            || p.response().pressed()
                            || p.response().focus_ring() > 0.0
                        {
                            p.rect(
                                Rect::new(4.0, 8.0, 2.0, (rect.h - 16.0).max(0.0)),
                                palette.accent,
                            );
                        }
                    })
            });
        ui.grab(&handle);
        if handle.pressed() {
            ui.set_drag_cursor(cpui::CursorIcon::ResizeHorizontal);
        } else if handle.hovered() {
            ui.set_cursor(cpui::CursorIcon::ResizeHorizontal);
        }
        let next = if handle.pressed() {
            ui.pointer().map(|(x, _)| {
                let (start, initial) = *self.surface.resize.get_or_insert((x, width));
                initial + start - x
            })
        } else {
            self.surface.resize = None;
            if ui.key_pressed_on(&handle, Key::Left) {
                Some(width + 12.0)
            } else if ui.key_pressed_on(&handle, Key::Right) {
                Some(width - 12.0)
            } else {
                None
            }
        };
        if let Some(next) = next {
            self.surface.width = Some(next.clamp(200.0_f32.min(max), max));
            ui.request_repaint();
        }
    }

    fn content(
        &mut self,
        ui: &mut Ui<'_>,
        document: &Document,
        version: u64,
        selection: Range<usize>,
        visible_byte: usize,
        scroll_offset: f32,
        palette: Palette,
        width: f32,
        height: f32,
    ) -> Option<Action> {
        let panel = self.panel?;
        let mut action = None;
        let compact = width < 128.;
        ui.row()
            .w_fill()
            .h(30)
            .items_center()
            .gap(if compact { 1 } else { 4 })
            .children(|ui| {
                if collapse_button(ui, palette, compact) {
                    self.close();
                }
                ui.row().gap(2).items_center().children(|ui| {
                    for (tab, label) in [(Panel::Outline, "大纲"), (Panel::Bookmarks, "书签")]
                    {
                        let selected = tab == panel;
                        let font = if selected {
                            Font::ui(12.).bold()
                        } else {
                            Font::ui(12.)
                        };
                        let width = if compact { 19. } else { ui.measure_text(font, label) + 14. };
                        let r = ui
                            .canvas(width, 27.)
                            .keys(&[
                                Key::Home,
                                Key::End,
                                Key::Left,
                                Key::Right,
                                Key::Enter,
                                Key::Space,
                            ])
                            .aria_role(cpui::accesskit::Role::Tab)
                            .aria_label(label)
                            .paint(|p| {
                                let hot =
                                    p.response().hovered() || p.response().focus_ring() > 0.;
                                if selected || hot {
                                    p.rounded(Rect::new(0., 0., width, 27.), 4., palette.hover);
                                }
                                let color = if selected || hot { palette.ink } else { palette.faint };
                                if compact {
                                    let glyph = if tab == Panel::Outline { Glyph::List } else { Glyph::Bookmark };
                                    p.bitmap(&glyph.bitmap(color), Rect::new(2., 6., 15., 15.));
                                } else {
                                    p.text(
                                    font,
                                    (7., 5.),
                                    label,
                                    color,
                                    );
                                }
                            });
                        ui.tooltip(&r, label);
                        if self.surface.focus_tab == Some(tab) {
                            ui.focus(&r);
                            self.surface.focus_tab = None;
                        }
                        let next = if activated(ui, &r) {
                            Some(tab)
                        } else if r.focused() {
                            if ui.key_pressed_on(&r, Key::Home) {
                                Some(Panel::Outline)
                            } else if ui.key_pressed_on(&r, Key::End) {
                                Some(Panel::Bookmarks)
                            } else if ui.key_pressed_on(&r, Key::Left)
                                || ui.key_pressed_on(&r, Key::Right)
                            {
                                Some(if selected {
                                    if tab == Panel::Outline {
                                        Panel::Bookmarks
                                    } else {
                                        Panel::Outline
                                    }
                                } else {
                                    tab
                                })
                            } else {
                                None
                            }
                        } else {
                            None
                        };
                        if let Some(next) = next {
                            if tab != next {
                                self.surface.focus_tab = Some(next);
                            }
                            self.panel = Some(next);
                            self.surface.bookmarks_tab = next == Panel::Bookmarks;
                            self.surface.bookmark_menu = None;
                            ui.request_repaint();
                        }
                    }
                });
                ui.spacer();
                if self.surface.peek
                    && tool(ui, palette, "固定导航面板", IconName::Pin, 24., 14.).clicked()
                {
                    self.surface.pin();
                    ui.request_repaint();
                }
                if self
                    .quick_history
                    .back()
                    .is_some_and(|origin| origin.0 == version)
                {
                    let r = glyph_control(
                        ui,
                        palette,
                        "返回跳转前的位置",
                        Glyph::ArrowLeft,
                        24.,
                        24.,
                        16.,
                        None,
                        false,
                    );
                    if activated(ui, &r) {
                        action = Some(Action::Return);
                    }
                }
            });
        if let Some(error) = &self.error {
            ui.text(error).text_size(11).text_color(palette.muted);
        }
        if self.panel != Some(panel) {
            ui.request_repaint();
            return action;
        }
        let max_height = (height - 58.).max(26.);
        ui.column().w_fill().pt(4).children(|ui| {
            let list = match panel {
                Panel::Outline => self.outline_list(
                    ui,
                    document,
                    version,
                    visible_byte,
                    scroll_offset,
                    palette,
                    width,
                    max_height,
                ),
                Panel::Bookmarks => {
                    self.bookmark_list(ui, document, version, selection, palette, width, max_height)
                }
            };
            if list.is_some() {
                action = list;
            }
        });
        action
    }
}

fn tool(
    ui: &mut Ui<'_>,
    palette: Palette,
    label: &str,
    icon: IconName,
    size: f32,
    glyph: f32,
) -> Response {
    ui.button(label)
        .icon(icon)
        .icon_only()
        .tooltip(label)
        .ghost()
        .w(size)
        .metrics(size, 0., 6., 12., glyph)
        .colors(
            palette.paper.alpha(0.),
            palette.hover,
            palette.selected,
            palette.muted,
            palette.accent,
        )
        .response()
}

fn collapse_button(ui: &mut Ui<'_>, palette: Palette, compact: bool) -> bool {
    let r = glyph_control(
        ui,
        palette,
        "收起导航面板",
        Glyph::ChevronsRight,
        if compact { 19. } else { 30. },
        30.,
        18.,
        None,
        false,
    );
    activated(ui, &r)
}

fn glyph_control(
    ui: &mut Ui<'_>,
    palette: Palette,
    label: &str,
    glyph: Glyph,
    width: f32,
    height: f32,
    size: f32,
    tint: Option<Color>,
    caption: bool,
) -> Response {
    let r = ui
        .canvas(width, height)
        .keys(&[Key::Enter, Key::Space, Key::Delete])
        .aria_role(cpui::accesskit::Role::Button)
        .aria_label(label)
        .paint(|p| {
            let hot = p.response().hovered() || p.response().focused();
            if hot {
                p.rounded(Rect::new(0., 0., width, height), 6., palette.hover);
            }
            let color = tint.unwrap_or(if hot { palette.accent } else { palette.muted });
            let left = if caption { 4. } else { (width - size) / 2. };
            p.bitmap(
                &glyph.bitmap(color),
                Rect::new(left, (height - size) / 2., size, size),
            );
            if caption {
                p.text(
                    Font::ui(11.),
                    (left + size + 5., (height - 14.) / 2.),
                    label,
                    color,
                );
            }
        });
    if r.hovered() {
        ui.set_cursor(cpui::CursorIcon::Pointer);
    }
    ui.tooltip(&r, label);
    r
}

fn activated(ui: &Ui<'_>, r: &Response) -> bool {
    r.clicked() || ui.key_pressed_on(r, Key::Enter) || ui.key_pressed_on(r, Key::Space)
}

fn empty(ui: &mut Ui<'_>, palette: Palette, title: &str, hint: &str) {
    ui.column()
        .w_fill()
        .py(20)
        .items_center()
        .gap(3)
        .children(|ui| {
            ui.text(title).text_size(12).text_color(palette.faint);
            ui.text(hint).text_size(12).text_color(palette.faint);
        });
}

fn label_button(
    ui: &mut Ui<'_>,
    palette: Palette,
    label: &str,
    size: f32,
    limit: f32,
    height: f32,
    selected: bool,
) -> Response {
    let font = if selected {
        Font::ui(size).bold()
    } else {
        Font::ui(size)
    };
    let text_width = ui.measure_text(font, label);
    let width = (text_width + 8.).min(limit).max(1.);
    let mut display = label.to_string();
    if text_width > width - 8. {
        let mut indices: Vec<_> = label.char_indices().map(|(i, _)| i).collect();
        indices.push(label.len());
        let room = width - 8. - ui.measure_text(font, "…");
        let n = indices
            .partition_point(|&i| ui.measure_text(font, &label[..i]) <= room)
            .saturating_sub(1);
        display = format!("{}…", &label[..indices[n]]);
    }
    let r = ui
        .canvas(limit.max(1.), height)
        .keys(&[Key::Enter, Key::Space, Key::Delete])
        .aria_role(cpui::accesskit::Role::Button)
        .aria_label(label)
        .paint(|p| {
            let box_height = (size + 9.).min(height);
            if selected || p.response().hovered() || p.response().focus_ring() > 0. {
                p.rounded(
                    Rect::new(0., (height - box_height) / 2., width, box_height),
                    4.,
                    if selected {
                        palette.selected
                    } else {
                        palette.hover
                    },
                );
            }
            p.text(
                font,
                (4., (height - size * 1.3) / 2.),
                &display,
                if selected {
                    palette.accent
                } else {
                    palette.ink
                },
            );
        });
    ui.tooltip(&r, label);
    r
}
