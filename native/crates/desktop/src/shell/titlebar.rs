use cpui::{
    Button, Color, CursorIcon, Element, Font, IconName, Key, Painter, Rect, Response, Scrollbar,
    Style, Ui,
};

#[cfg(test)]
mod tests;

use super::{Command, HEADER};
use crate::{
    Palette,
    app::{Desktop, display_path, panes::{DragTab, GroupId}},
    navigation::Mode,
    tab::{Tab, TabContent},
};

const ACTION: f32 = 28.0;
const GROUP_GAP: f32 = 8.0;
const GROUP_PADDING: f32 = 4.0;
const DRAG_MIN: f32 = 32.0;
const TAB_EDGE: f32 = 12.0;
const TAB_GAP: f32 = 4.0;
const TAB_MIN: f32 = 80.0;
const TAB_COMPACT: f32 = 136.0;
const TAB_MAX: f32 = 320.0;
const TAB_HEIGHT: f32 = 32.0;
const TAB_CLOSE: f32 = 20.0;
const TAB_FONT: f32 = 13.0;
const TAB_ICON: f32 = 14.0;
const TAB_TITLE_PADDING: f32 = 12.0;
const TAB_LEFT: f32 = 10.0;
const TAB_RIGHT: f32 = 5.0;
const TAB_CONTENT_GAP: f32 = 6.0;
const NEW_WIDTH: f32 = ACTION + 12.0;
const COMPACT_TAB_MIN: f32 = TAB_CLOSE + 12.0;

pub(super) const fn group_width(entries: usize) -> f32 {
    2.0 * GROUP_PADDING + entries as f32 * ACTION + entries.saturating_sub(1) as f32 * GROUP_GAP
}

pub(super) fn action_group() -> Style {
    Style::row().h(HEADER).px(GROUP_PADDING).gap(GROUP_GAP)
}

fn hover(palette: Palette) -> Color {
    palette.titlebar.mix(palette.accent, 0.14)
}

fn ink(palette: Palette) -> Color {
    palette.muted.mix(palette.ink, 0.3)
}

pub(super) fn action<'ui, 'frame>(
    ui: &'ui mut Ui<'frame>,
    label: &str,
    icon: impl Into<cpui::IconSource>,
    palette: Palette,
) -> Element<'ui, 'frame, Button> {
    ui.button(label)
        .icon(icon)
        .icon_only()
        .ghost()
        .metrics(ACTION, 0.0, 6.0, TAB_FONT, 16.0)
        .colors(
            palette.titlebar.alpha(0.0),
            hover(palette),
            hover(palette).mix(palette.ink, 0.06),
            ink(palette),
            palette.ink,
        )
        .tooltip(label)
}

impl Desktop {
    pub(super) fn header(
        &mut self,
        ui: &mut Ui<'_>,
        width: f32,
        palette: Palette,
        top_tabs: &[(GroupId, Rect)],
    ) -> bool {
        let mut command = None;
        let mut menu_open = false;
        #[cfg(windows)]
        let chrome =
            crate::platform::window_handle().and_then(super::window_chrome::WindowChrome::attach);
        #[cfg(windows)]
        let caption_width = chrome.map_or(0.0, |_| group_width(3));
        #[cfg(not(windows))]
        let caption_width = 0.0;

        let saved = self.active_tab().filter(|tab| !tab.parked).and_then(|tab| {
            tab.ready().map(|loaded| {
                (
                    self.saving.contains(&tab.id),
                    loaded.save_error.clone(),
                    tab.dirty() || tab.path.is_none(),
                )
            })
        });
        let has_tabs = !self.tabs.is_empty();
        let external = self.external_action().map(|(_, html, dirty)| (html, dirty));
        #[cfg(windows)]
        let export = self
            .active_tab()
            .is_some_and(|tab| tab.format.kind.note().is_some());
        #[cfg(not(windows))]
        let export = false;
        #[cfg(windows)]
        let waiting_width = if self.specialties.closing_window {
            66.0
        } else {
            0.0
        };
        #[cfg(not(windows))]
        let waiting_width = 0.0;

        let documents_width = ACTION
            + if saved.is_some() { ACTION + 2.0 } else { 0.0 }
            + if has_tabs { 12.0 } else { 0.0 };
        let utility_width = group_width(2 + usize::from(export) + usize::from(external.is_some()));
        let strip_width = width
            - 36.0
            - documents_width
            - DRAG_MIN
            - utility_width
            - waiting_width
            - caption_width;
        ui.container(Style::row().size(width, HEADER).bg(palette.titlebar))
            .children(|ui| {
                ui.container(Style::row().center().size(36.0, HEADER))
                    .children(|ui| {
                        let label = if self.sidebar_hidden {
                            "展开左侧栏"
                        } else {
                            "收起左侧栏"
                        };
                        if action(ui, label, IconName::Sidebar, palette)
                            .metrics(ACTION, 0.0, 6.0, TAB_FONT, 17.0)
                            .tooltip(format!("{label}  Ctrl+Shift+B"))
                            .clicked()
                        {
                            command = Some(Command::ToggleSidebar);
                        }
                    });
                ui.container(Style::row().size(documents_width, HEADER).gap(2.0))
                    .children(|ui| {
                        if action(ui, "回到主界面", IconName::Home, palette).clicked() {
                            command = Some(Command::Home);
                        }
                        if let Some((saving, error, dirty)) = saved.as_ref() {
                            let (saving, dirty) = (*saving, *dirty);
                            let description = if saving {
                                "正在保存".to_owned()
                            } else if let Some(error) = error {
                                format!("保存失败 · 点击重试：{error}")
                            } else if dirty {
                                "保存当前文档 · 未保存".to_owned()
                            } else {
                                "保存当前文档 · 已保存".to_owned()
                            };
                            let tone = save_tone(palette, error.is_some(), dirty);
                            let button = action(ui, "保存当前文档", IconName::Save, palette);
                            let button = if saving {
                                button.colors(
                                    palette.titlebar.alpha(0.0),
                                    hover(palette),
                                    hover(palette),
                                    palette.accent,
                                    palette.accent,
                                )
                            } else if let Some(tone) = tone {
                                button.colors(
                                    tone.alpha(0.12),
                                    tone.alpha(0.2),
                                    tone.alpha(0.28),
                                    tone,
                                    tone,
                                )
                            } else {
                                button
                            };
                            if button
                                .loading(saving)
                                .disabled(saving || self.files.busy)
                                .tooltip(format!("{description}  Ctrl+S"))
                                .clicked()
                            {
                                command = Some(Command::Save);
                            }
                        }
                    });

                let left = 36.0 + documents_width;
                let right = width - utility_width - waiting_width - caption_width;
                let (strip_menu_open, drag) = if top_tabs.is_empty() {
                    let (covered, used) = self.tab_strip(ui, self.panes.active, strip_width, HEADER, palette);
                    (covered, Rect::new(left + used, 0.0, (right - left - used).max(0.), HEADER))
                } else {
                    self.top_tab_strips(ui, top_tabs, left, right, palette)
                };
                menu_open |= strip_menu_open;
                ui.container(Style::row().w_fill().min_w(DRAG_MIN).h(HEADER))
                    .children(|_| ());
                #[cfg(windows)]
                if let Some(chrome) = chrome {
                    chrome.set_drag_region(
                        (!menu_open
                            && !self.preferences.is_open(ui)
                            && self.pending_close.is_none()
                            && drag.w > 0.)
                            .then_some(drag),
                    );
                }
                #[cfg(not(windows))]
                let _ = drag;

                #[cfg(windows)]
                if self.specialties.closing_window
                    && ui
                        .button("取消退出")
                        .ghost()
                        .small()
                        .w(waiting_width)
                        .clicked()
                {
                    self.specialties.closing_window = false;
                    self.specialties.waiting_for = None;
                    self.preferences.cancel_update_close();
                }
                ui.container(action_group()).children(|ui| {
                    if let Some((html, dirty)) = external {
                        let (label, icon) = if html {
                            ("在浏览器中打开", IconName::Globe)
                        } else {
                            ("用系统默认应用打开", IconName::ExternalLink)
                        };
                        let tooltip = if dirty {
                            format!("{label}（打开磁盘上的版本）")
                        } else {
                            label.to_owned()
                        };
                        if action(ui, label, icon, palette).tooltip(tooltip).clicked() {
                            command = Some(Command::OpenExternal);
                        }
                    }
                    if action(ui, "快速打开文件或运行命令", IconName::Search, palette)
                        .tooltip("快速打开文件或运行命令  Ctrl+Alt+P")
                        .clicked()
                    {
                        command = Some(Command::QuickAccess(Mode::Files));
                    }
                    #[cfg(windows)]
                    if export
                        && action(
                            ui,
                            "导出",
                            &crate::glyphs::Glyph::FileOutput.bitmap(ink(palette)),
                            palette,
                        )
                        .disabled(!self.can_export_document())
                        .tooltip("导出  Ctrl+E")
                        .clicked()
                    {
                        command = Some(Command::Export(crate::app::export::ExportIntent::Document));
                    }
                    if action(ui, "设置", IconName::Gear, palette).clicked() {
                        command = Some(Command::Settings);
                    }
                });
                #[cfg(windows)]
                if chrome.is_some_and(|chrome| chrome.controls(ui, palette)) {
                    command = Some(Command::Quit);
                }
            });
        if let Some(command) = command {
            self.command(command, ui);
        }
        menu_open
    }

    fn top_tab_strips(
        &mut self,
        ui: &mut Ui<'_>,
        tabs: &[(GroupId, Rect)],
        left: f32,
        right: f32,
        palette: Palette,
    ) -> (bool, Rect) {
        let strip_end = (right - DRAG_MIN).max(left);
        let mut covered = false;
        let mut used_until = left;
        let mut drag = Rect::new(strip_end, 0., DRAG_MIN, HEADER);
        ui.container(Style::stack().size(strip_end - left, HEADER).overflow_hidden())
            .children(|ui| {
                for (group, slot) in top_tab_slots(tabs, left, strip_end) {
                    let (menu, used) = ui.key(("pane-group", group), |ui| {
                        ui.container(Style::row().size(slot.w, HEADER).absolute().offset(slot.x - left, 0.).overflow_hidden())
                            .children(|ui| self.tab_strip(ui, group, slot.w, HEADER, palette))
                    });
                    if slot.x - used_until > drag.w {
                        drag = Rect::new(used_until, 0., slot.x - used_until, HEADER);
                    }
                    used_until = slot.x + used.min(slot.w);
                    covered |= menu;
                }
            });
        if right - used_until > drag.w {
            drag = Rect::new(used_until, 0., right - used_until, HEADER);
        }
        (covered, drag)
    }

    pub(super) fn tab_strip(&mut self, ui: &mut Ui<'_>, group: GroupId, width: f32, height: f32, palette: Palette) -> (bool, f32) {
        let width = width.max(0.);
        let ids = self.panes.tabs(group).to_vec();
        let tabs: Vec<_> = ids.iter().filter_map(|id| self.tab(*id)).collect();
        let pane_selected = self.panes.selected(group);
        let selected = self.active.and(pane_selected);
        let track_budget = (width - NEW_WIDTH).max(0.);
        let reference = self.reference.active();
        let font_size = ui.theme().font_size;
        let mut widths = Vec::with_capacity(tabs.len());
        if !tabs.is_empty() {
            ui.canvas(0, 0).decorative().paint(|p| {
                widths.extend(tabs.iter().map(|tab| {
                    let details = if tab.dirty() {
                        6.0 + TAB_CONTENT_GAP
                    } else {
                        0.0
                    } + (usize::from(reference == Some(tab.id))
                        + usize::from(self.panes.pinned(DragTab(group, tab.id)))) as f32
                        * (12.0 + TAB_CONTENT_GAP);
                    (p.measure(Font::ui(font_size), &tab.title) + tab_fixed_width() + details)
                        .ceil()
                        .clamp(TAB_MIN, TAB_MAX)
                }));
            });
        }
        let current = tabs.iter().position(|tab| Some(tab.id) == pane_selected);
        let active = current.filter(|_| self.active.is_some());
        let track = TabTrack::fit(&mut widths, track_budget);
        let overflow = track.extent > track.viewport;
        let compact = overflow && track.viewport < TAB_COMPACT + 2. * TAB_EDGE;
        let new_width = if !compact {
            NEW_WIDTH.min(width)
        } else if width >= COMPACT_TAB_MIN + 2. * ACTION {
            ACTION
        } else {
            0.
        };
        let overflow_width = if compact && tabs.len() == 1 && new_width > 0. {
            0.
        } else if compact {
            (width - new_width - TAB_CLOSE).clamp(0., ACTION)
        } else if overflow {
            ACTION
        } else {
            0.
        };
        let tab_width = if compact {
            width - new_width - overflow_width
        } else {
            track.viewport
        };
        let used_width = new_width + tab_width + overflow_width;
        let mut activated = None;
        let mut closed = None;
        let mut command = None;
        let mut drop_tabs = Vec::new();
        let mut drop_track = None;
        let mut tab_press = None;
        let mut new_action = None;
        let mut menu_open = false;
        let (_, drop_area) = ui.container(Style::row().size(width, height)).children_with_response(|ui| {
            let mut render_tab = |ui: &mut Ui<'_>, index: usize, width: f32| {
                let tab = tabs[index];
                let handle = DragTab(group, tab.id);
                ui.key(("tab", tab.id), |ui| {
                    let (tap, close) = document_tab(
                        ui,
                        tab,
                        width,
                        compact,
                        Some(index) == active,
                        reference == Some(tab.id),
                        self.panes.pinned(handle),
                        self.external_tab_notice(tab.id),
                        palette,
                    );
                    if close.clicked() {
                        closed = Some(tab.id);
                    } else if (tap.clicked() && self.panes.released_tab_press(ui) != Some(handle))
                        || (tap.focused()
                            && ui.input().keys.iter().any(|key| {
                                matches!(key, Key::Enter | Key::Space)
                            }))
                    {
                        activated = Some(tab.id);
                    }
                    if ui.input().pressed && tap.pressed() && !ui.input().touch
                        && let Some(point) = ui.pointer()
                    {
                        tab_press = Some((handle, point));
                    }
                    ui.drag_source(&tap, || handle);
                    drop_tabs.push((tab.id, tap.rect()));
                    menu_open |= ui.context_menu(&tap).children(|ui| {
                        command = self.pane_tab_menu(ui, handle, tab).map(|action| (handle, action));
                    }).is_some();
                    tap.rect()
                })
            };
            let reveal = ui.local_mut(
                "tab-strip-focus",
                || None,
                |last| {
                    let current = (selected, tab_width, compact);
                    last.replace(current) != Some(current)
                },
            );
            if compact && tab_width > 0. {
                drop_track = Some(render_tab(ui, current.unwrap_or(0), tab_width));
            } else if track.viewport > 0. {
                let mut scroll = ui
                    .scroll()
                    .flex_row()
                    .w(track.viewport)
                    .h(HEADER)
                    .scrollbar(Scrollbar::Never);
                let offset = scroll
                    .scroll_offset()
                    .unwrap_or(0.)
                    .clamp(0., track.extent - track.viewport);
                let target = if reveal {
                    track.reveal(offset, active)
                } else {
                    offset
                };
                let layout = track.window(target);
                let track_width = track.extent;
                let (_, area) = scroll.children_with_response(|ui| {
                    ui.container(Style::stack().size(track_width, HEADER))
                        .children(|ui| {
                            if let Some(active) = active.filter(|active| layout.contains(active)) {
                                let left = track.starts[active];
                                ui.canvas(track_width, HEADER).decorative().paint(|p| {
                                    paint_selected_tab(p, left, widths[active], palette.paper);
                                });
                            }
                            ui.container(
                                Style::row()
                                    .size(track_width, HEADER)
                                    .pl(TAB_EDGE + track.starts[layout.start])
                                    .pr(TAB_EDGE),
                            )
                            .children(|ui| {
                                for index in layout.clone() {
                                    let selected = Some(index) == active;
                                    if index > layout.start {
                                        ui.canvas(TAB_GAP, HEADER).decorative().paint(|p| {
                                            if !selected && Some(index - 1) != active {
                                                p.rect(
                                                    Rect::new(1.0, 12.0, 1.0, 12.0),
                                                    palette.border,
                                                );
                                            }
                                        });
                                    }
                                    render_tab(ui, index, widths[index]);
                                }
                            });
                        });
                });
                if target != offset {
                    ui.set_scroll_offset(&area, target);
                }
                drop_track = Some(area.rect());
            }
            if overflow_width > 0. {
                let anchor = action(ui, "所有标签", IconName::ChevronDown, palette)
                    .metrics(ACTION, 0.0, 6.0, TAB_FONT, overflow_width.min(16.0))
                    .w(overflow_width)
                    .menu_chevron()
                    .response();
                menu_open |= ui
                    .dropdown_menu(&anchor)
                    .children(|ui| {
                        for tab in &tabs {
                            if ui
                                .menu_item(&tab.title)
                                .checked(Some(tab.id) == selected)
                                .clicked()
                            {
                                activated = Some(tab.id);
                            }
                        }
                        if new_width == 0. {
                            ui.menu_separator();
                            ui.submenu("新建或打开").icon(IconName::Plus).children(|ui| {
                                new_action = self.new_document_menu(ui);
                            });
                        }
                    })
                    .is_some();
            }
            if activated.is_some() {
                // Selecting the same document from the menu or a clipped edge
                // should reveal its tab even when the active id hasn't changed.
                ui.local_mut(
                    "tab-strip-focus",
                    || None::<(Option<crate::tab::TabId>, f32, bool)>,
                    |last| *last = None,
                );
                ui.request_repaint();
            }
            if new_width > 0. {
                ui.container(Style::row().size(new_width, HEADER).pl((new_width - ACTION).clamp(0., 4.)))
                    .children(|ui| {
                        let trigger = action(ui, "新建或打开", IconName::Plus, palette)
                            .metrics(ACTION, 0.0, ACTION / 2.0, TAB_FONT, 16.0)
                            .response();
                        menu_open |= ui
                            .dropdown_menu(&trigger)
                            .children(|ui| {
                                new_action = self.new_document_menu(ui);
                            })
                            .is_some();
                    });
            }
        });
        self.panes.tab_strips.insert(group, crate::app::panes::TabStripDrop {
            area: drop_area,
            track: drop_track,
            tabs: drop_tabs,
        });
        if tab_press.is_some() {
            self.panes.tab_press = tab_press;
        }
        if let Some(id) = activated {
            self.activate_in_group(group, id, ui);
        }
        if let Some(id) = closed {
            self.close_pane_tab(DragTab(group, id), ui);
        }
        if let Some((handle, action)) = command {
            self.run_pane_tab_menu(ui, handle, action);
        }
        if let Some(action) = new_action {
            if self.panes.active != group && let Some(id) = selected {
                self.activate_in_group(group, id, ui);
            }
            if self.panes.active == group {
                self.home_action(action, ui);
            }
        }
        (menu_open, used_width)
    }
}

fn top_tab_slots(
    tabs: &[(GroupId, Rect)],
    left: f32,
    right: f32,
) -> impl Iterator<Item = (GroupId, Rect)> + '_ {
    let minimum = (NEW_WIDTH + ACTION).min((right - left) / tabs.len().max(1) as f32);
    let mut next = left;
    tabs.iter().enumerate().map(move |(index, &(group, pane))| {
        let limit = (right - (tabs.len() - index - 1) as f32 * minimum).max(next);
        let start = pane.x.clamp(next, (limit - minimum).max(next));
        let end = pane.right().clamp((start + minimum).min(limit), limit);
        next = end;
        (group, Rect::new(start, 0., end - start, HEADER))
    })
}

fn save_tone(palette: Palette, failed: bool, dirty: bool) -> Option<Color> {
    if failed {
        Some(palette.save_error)
    } else if dirty {
        Some(palette.save_pending)
    } else {
        None
    }
}

fn tab_fixed_width() -> f32 {
    TAB_LEFT + TAB_ICON + 2.0 * TAB_CONTENT_GAP + TAB_TITLE_PADDING + TAB_CLOSE + TAB_RIGHT
}

struct TabTrack {
    starts: Vec<f32>,
    extent: f32,
    viewport: f32,
}

impl TabTrack {
    fn fit(widths: &mut [f32], budget: f32) -> Self {
        if widths.is_empty() {
            return Self {
                starts: Vec::new(),
                extent: 0.,
                viewport: 0.,
            };
        }
        // Try the entire row before reserving the overflow button. Short names
        // keep their natural width. Longer ones share the remaining space.
        let fixed = 2. * TAB_EDGE + TAB_GAP * (widths.len() - 1) as f32;
        let compact = fixed + widths.iter().map(|w| w.min(TAB_COMPACT)).sum::<f32>();
        let overflow = compact > budget;
        let room = if overflow { budget - ACTION } else { budget };
        let limit = (room - 2. * TAB_EDGE).max(TAB_MIN);
        let mut available = (room.floor() - compact).max(0.);
        let mut preferred = fixed + widths.iter().sum::<f32>() - compact;
        let mut starts = Vec::with_capacity(widths.len());
        let mut x = 0.;
        for width in widths {
            let extra = (*width - TAB_COMPACT).max(0.);
            if extra > 0. {
                let share = (available * extra / preferred).round().min(extra);
                *width = TAB_COMPACT + share;
                available -= share;
                preferred -= extra;
            }
            *width = width.min(limit);
            starts.push(x);
            x += *width + TAB_GAP;
        }
        let extent = x - TAB_GAP + 2. * TAB_EDGE;
        let viewport = if room < TAB_MIN + 2. * TAB_EDGE {
            0.
        } else {
            room.min(extent)
        };
        Self {
            starts,
            extent,
            viewport,
        }
    }

    // Reveal on activation or resize only. Passive frames must never pull a
    // user who is browsing other tabs back to the active document.
    fn reveal(&self, offset: f32, active: Option<usize>) -> f32 {
        let Some(i) = active else { return offset };
        let right = self
            .starts
            .get(i + 1)
            .map_or(self.extent, |x| x - TAB_GAP + 2. * TAB_EDGE);
        offset.max(right - self.viewport).min(self.starts[i])
    }

    fn window(&self, offset: f32) -> std::ops::Range<usize> {
        // Overscan by one tab per edge. Offscreen tabs incur no icon, text
        // layout, hit testing or context-menu work.
        let first = self
            .starts
            .partition_point(|&x| x + TAB_EDGE <= offset)
            .saturating_sub(2);
        let end = self.starts.partition_point(|&x| x < offset + self.viewport);
        first..(end + 1).min(self.starts.len())
    }
}

fn document_tab(
    ui: &mut Ui<'_>,
    tab: &Tab,
    width: f32,
    compact: bool,
    selected: bool,
    reference: bool,
    pinned: bool,
    notice: Option<(&str, bool)>,
    palette: Palette,
) -> (Response, Response) {
    let (left, right, gap) = if compact {
        let padding = ((width - COMPACT_TAB_MIN) / 2.0).clamp(0.0, 4.0);
        (padding, padding, 4.0)
    } else {
        (TAB_LEFT, TAB_RIGHT, TAB_CONTENT_GAP)
    };
    let close_width = TAB_CLOSE.min(width);
    let content_width = width - left - right - close_width;
    let icon = !compact || content_width >= TAB_ICON + gap;
    let dirty = tab.dirty() && (!compact || content_width >= TAB_ICON + 6.0 + 3.0 * gap + 16.0);
    let (reference, pinned) = (reference && !compact, pinned && !compact);
    let tone = if selected { palette.ink } else { ink(palette) };
    let details = if dirty { 6.0 + gap } else { 0.0 }
        + (usize::from(reference) + usize::from(pinned)) as f32 * (12.0 + gap);
    let icon_width = if icon { TAB_ICON + gap } else { 0.0 };
    let title_width = (content_width - icon_width - details - gap).max(0.0);
    let mut close = None;
    let (tap, _) = ui
        .container(Style::stack().size(width, ACTION))
        .children_with_response(|ui| {
            let tap = ui
                .canvas(width, ACTION)
                .keys(&[Key::Enter, Key::Space])
                .aria_role(cpui::accesskit::Role::Tab)
                .aria_label(&tab.title)
                .paint(|p| {
                    if compact && selected {
                        p.rounded(Rect::new(0.0, 0.0, width, ACTION), 6.0, palette.paper);
                    } else if p.response().hovered() && !selected {
                        p.rounded(Rect::new(0.0, 0.0, width, ACTION), 10.0, hover(palette));
                    }
                });
            ui.container(
                Style::row()
                    .size(width, ACTION)
                    .pl(left)
                    .pr(right)
                    .gap(gap),
            )
            .children(|ui| {
                if dirty {
                    let dot = if palette.dark {
                        0x60a5fa
                    } else if palette.amber {
                        0xc4623e
                    } else {
                        0x2563eb
                    };
                    ui.container(Style::row().size(6, 6).rounded(3).bg(Color::hex(dot)))
                        .children(|_| ());
                }
                if icon {
                    if let Some((_, lost)) = notice {
                        let (icon, color) = if lost {
                            (IconName::Unlink, palette.save_error)
                        } else {
                            (IconName::Warning, palette.save_pending)
                        };
                        ui.icon(icon).size(TAB_ICON).text_color(color);
                    } else if tab.is_release() {
                        ui.icon(IconName::Star).size(TAB_ICON).text_color(palette.accent);
                    } else if matches!(tab.content, TabContent::Comparison(_)) {
                        ui.icon(IconName::Compare)
                            .size(TAB_ICON)
                            .text_color(Color::hex(0x10b981));
                    } else if tab.path.is_none() && tab.title.rsplit_once('.').is_none() {
                        ui.icon(tab.format.kind.icon())
                            .size(TAB_ICON)
                            .text_color(palette.accent);
                    } else {
                        ui.image(crate::file_icons::bitmap(
                            &tab.title,
                            false,
                            false,
                            palette.dark,
                        ))
                        .size(TAB_ICON, TAB_ICON);
                    }
                }
                if !compact || title_width >= 12.0 {
                    // The theme's size, as measured above; `text_size` would scale it twice.
                    ui.text(&tab.title)
                        .text_color(tone)
                        .truncate()
                        .w(title_width);
                }
                if reference {
                    ui.icon(IconName::PanelRight)
                        .size(12)
                        .text_color(palette.accent);
                }
                if pinned {
                    ui.icon(IconName::Pin).size(12).text_color(palette.muted);
                }
                close = Some(
                    action(ui, "关闭标签", IconName::Close, palette)
                        .metrics(TAB_CLOSE, 0.0, close_width / 2.0, TAB_FONT, close_width.min(12.0))
                        .w(close_width)
                        .colors(
                            tone.alpha(0.0),
                            palette.ink.alpha(0.1),
                            palette.ink.alpha(0.16),
                            tone,
                            palette.ink,
                        )
                        .response(),
                );
            });
            if tap.hovered() {
                ui.set_cursor(CursorIcon::Pointer);
            }
            tap
        });
    let path = tab
        .path
        .as_deref()
        .map_or_else(|| tab.title.clone(), display_path);
    ui.tooltip(
        &tap,
        notice.map_or(path.clone(), |(message, _)| format!("{path} · {message}")),
    );
    (
        tap,
        close.expect("a document tab always has a close button"),
    )
}

fn paint_selected_tab(p: &mut Painter<'_>, left: f32, width: f32, color: Color) {
    // The concave shoulder meets both the upright edge and workspace tangentially.
    let top = HEADER - TAB_HEIGHT;
    let radius: f32 = 10.0;
    p.rounded(
        Rect::new(left + TAB_EDGE, top, width, 2.0 * radius),
        radius,
        color,
    );
    p.rect(
        Rect::new(left + TAB_EDGE, top + radius, width, TAB_HEIGHT - radius),
        color,
    );
    for line in 0..(TAB_EDGE as usize * 2) {
        let y = line as f32 / 2.0;
        let inset = (TAB_EDGE * TAB_EDGE - (y + 0.25).powi(2)).sqrt();
        p.rect(
            Rect::new(left + inset, HEADER - TAB_EDGE + y, TAB_EDGE - inset, 0.5),
            color,
        );
        p.rect(
            Rect::new(
                left + TAB_EDGE + width,
                HEADER - TAB_EDGE + y,
                TAB_EDGE - inset,
                0.5,
            ),
            color,
        );
    }
}

pub(super) fn workspace_frame(ui: &mut Ui<'_>, width: f32, height: f32, palette: Palette) {
    let corner = 12.0_f32.min(width / 2.0).min(height);
    ui.canvas(width, height).decorative().paint(|p| {
        p.rect(
            Rect::new(corner, 0.0, width - 2.0 * corner, 1.0),
            palette.border,
        );
        p.rect(Rect::new(0.0, corner, 1.0, height - corner), palette.border);
        p.rect(
            Rect::new(width - 1.0, corner, 1.0, height - corner),
            palette.border,
        );
        for row in 0..(corner * 2.0) as usize {
            let y = row as f32 / 2.0;
            let distance = corner - y - 0.25;
            let inset = corner - (corner * corner - distance * distance).sqrt();
            let inner = ((corner - 1.0).powi(2) - distance * distance)
                .max(0.0)
                .sqrt();
            let border = (corner - inset - inner).max(1.0);
            p.rect(Rect::new(0.0, y, inset, 0.5), palette.titlebar);
            p.rect(Rect::new(width - inset, y, inset, 0.5), palette.titlebar);
            p.rect(Rect::new(inset, y, border, 0.5), palette.border);
            p.rect(
                Rect::new(width - inset - border, y, border, 0.5),
                palette.border,
            );
        }
    });
}
