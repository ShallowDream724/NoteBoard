use super::{Action, Crumb, statusbar};
use crate::{app::same_path, file_icons, navigation::Navigator};
use cpui::{Font, IconName, Key, Style, Ui};
use noteboard_workspace::{DirectoryEntry, navigation::FolderMenu};
use std::{path::Path, sync::Arc, time::Duration};

const ROW: f32 = 24.;
const RULE: f32 = 9.;
const MIN_WIDTH: f32 = 150.;
const MAX_WIDTH: f32 = 410.;

pub(super) fn ancestors(
    ui: &mut Ui<'_>,
    nav: &mut Navigator,
    parts: &[Crumb],
    hidden: bool,
    active: &Path,
    action: &mut Option<Action>,
) {
    let width = menu_width(ui, parts.iter().map(|c| (c.label.as_str(), true)));
    let size = height(ui, ROW * parts.len() as f32);
    ui.list(parts.len())
        .row_height(ROW)
        .w(width)
        .h(size)
        .show(|ui, i| {
            let part = &parts[i];
            ui.submenu(&part.label)
                .icon(IconName::Folder)
                .leading_check(false)
                .children(|ui| {
                    contents(ui, nav, &part.path, hidden, active, action);
                });
        });
}

fn height(ui: &Ui<'_>, natural: f32) -> f32 {
    natural.min((ui.window_size().1 - statusbar::height(ui) - 34.).max(ROW))
}

fn menu_width<'a>(ui: &mut Ui<'_>, entries: impl Iterator<Item = (&'a str, bool)>) -> f32 {
    let font = Font::ui(ui.theme().font_size);
    let max = MAX_WIDTH.min((ui.window_size().0 - 32.).max(1.));
    let mut width = MIN_WIDTH.min(max);
    // A bounded sample keeps an enormous folder's first frame independent of its size.
    for (name, dir) in entries.take(512) {
        width = width.max(ui.measure_text(font, name).ceil() + if dir { 76. } else { 58. });
        if width >= max {
            return max;
        }
    }
    width
}

fn message(ui: &mut Ui<'_>, label: &str) {
    ui.container(Style::row().w(MIN_WIDTH).h(ROW).items_center().pl(24))
        .children(|ui| {
            ui.text(label).muted().truncate().w_fill();
        });
}

pub(super) fn contents(
    ui: &mut Ui<'_>,
    nav: &mut Navigator,
    path: &Path,
    hidden: bool,
    active: &Path,
    action: &mut Option<Action>,
) {
    // A fading branch must not cancel a newer request while it paints its last frames.
    let key = ("directory", path);
    let menu = if ui.is_inert() {
        ui.local(key, || None::<Arc<FolderMenu>>)
    } else {
        match nav.folder(path, hidden, ui.waker()) {
            None => None,
            Some(Err(_)) => return message(ui, "无法读取文件夹"),
            Some(Ok(folder)) => Some(ui.local_mut(
                key,
                || None,
                |last| {
                    *last = Some(Arc::clone(folder));
                    Arc::clone(folder)
                },
            )),
        }
    };
    let Some(menu) = menu else {
        return message(ui, "正在读取…");
    };
    let entries = &menu.entries;
    if entries.is_empty() {
        return message(ui, "此文件夹为空");
    }
    ui.key((path, Arc::as_ptr(&menu)), |ui| {
        let current = ui.local("current", || {
            let child = active
                .ancestors()
                .find(|p| p.parent().is_some_and(|parent| same_path(path, parent)))?;
            entries
                .iter()
                .position(|e| e.path == child)
                .or_else(|| entries.iter().position(|e| same_path(&e.path, child)))
        });
        let mut cursor = ui.local("cursor", || Cursor::new(current));
        let sizing = (
            "width",
            ui.theme().font_size.to_bits(),
            ui.window_size().0.to_bits(),
        );
        let width = ui.local(sizing, || None).unwrap_or_else(|| {
            let width = menu_width(ui, entries.iter().map(|e| (e.name.as_str(), e.is_dir)));
            ui.local_mut(sizing, || None, |value| *value = Some(width));
            width
        });
        let n = entries.len();
        let folders = entries.partition_point(|e| e.is_dir);
        let divider = if folders > 0 && folders < n {
            folders
        } else {
            n
        };
        let separate = divider < n;
        let count = n + usize::from(separate);
        let size = height(ui, ROW * n as f32 + if separate { RULE } else { 0. });
        let dark = ui.theme().is_dark();
        let mut expanded = false;
        let mut focused = None;
        let mut target = None;
        let list = ui
            .list(count)
            .estimated_row_height(ROW)
            .w(width)
            .h(size)
            .show(|ui, row| {
                if row == divider {
                    ui.container(Style::column().w_fill().h(RULE).px(5).py(4))
                        .children(|ui| ui.separator());
                    return;
                }
                let i = row - usize::from(row > divider);
                let e = &entries[i];
                let selected = current == Some(i);
                let response = if e.is_dir {
                    let (_, response) = ui
                        .submenu(&e.name)
                        .leading_check(selected)
                        .icon(IconName::Folder)
                        .children_with_response(|ui| {
                            expanded |= !ui.is_inert();
                            contents(ui, nav, &e.path, hidden, active, action);
                        });
                    response
                } else {
                    let row = ui
                        .menu_item(&e.name)
                        .leading_check(selected)
                        .icon(file_icons::bitmap(&e.name, false, false, dark))
                        .response();
                    if row.clicked() && !ui.is_inert() {
                        *action = Some(Action::Open(e.path.clone()));
                    }
                    row
                };
                if response.focused() {
                    focused = Some(i);
                }
                if cursor.pending == Some(i) {
                    target = Some(response);
                }
                if response.hovered() {
                    ui.set_cursor(cpui::CursorIcon::Pointer);
                    if ui.measure_text(Font::ui(ui.theme().font_size), &e.name)
                        > width - if e.is_dir { 76. } else { 58. }
                    {
                        ui.tooltip_with(&response, &e.name)
                            .delay(Duration::from_millis(650));
                    }
                }
            });
        if ui.is_inert() {
            return;
        }
        if !expanded {
            if let Some(i) = focused.filter(|_| cursor.pending.is_none()) {
                cursor.index = i;
            }
            if let Some(response) = target {
                ui.focus(&response);
                cursor.pending = None;
            }
            if let Some(index) = cursor.navigate(ui, entries) {
                cursor.pending = Some(index);
                ui.request_repaint();
            }
            if cursor.pending.is_some() || cursor.first {
                ui.scroll_to_row(&list, cursor.index + usize::from(cursor.index >= divider));
            }
        }
        cursor.first = false;
        ui.local_mut("cursor", || Cursor::new(current), |state| *state = cursor);
    });
}

#[derive(Clone)]
struct Cursor {
    index: usize,
    pending: Option<usize>,
    first: bool,
    prefix: String,
    typed: Duration,
}

impl Cursor {
    fn new(current: Option<usize>) -> Self {
        let index = current.unwrap_or_default();
        Self {
            index,
            pending: Some(index),
            first: true,
            prefix: String::new(),
            typed: Duration::ZERO,
        }
    }

    // Move in logical rows, including entries outside the virtualized viewport.
    fn navigate(&mut self, ui: &mut Ui<'_>, entries: &[DirectoryEntry]) -> Option<usize> {
        let n = entries.len();
        let next = if ui.take_key(Key::Home) {
            0
        } else if ui.take_key(Key::End) {
            n - 1
        } else if ui.take_key(Key::Down) {
            (self.index + 1) % n
        } else if ui.take_key(Key::Up) {
            (self.index + n - 1) % n
        } else {
            let input = ui.input();
            if input.command || !input.preedit.is_empty() || input.text.trim().is_empty() {
                return None;
            }
            let text = input.text.to_lowercase();
            let now = ui.elapsed();
            if now.saturating_sub(self.typed) > Duration::from_millis(700) || self.prefix == text {
                self.prefix.clear();
            }
            self.typed = now;
            let start = self.index + usize::from(self.prefix.is_empty());
            self.prefix.push_str(&text);
            (0..n)
                .map(|offset| (start + offset) % n)
                .find(|&i| entries[i].name.to_lowercase().starts_with(&self.prefix))?
        };
        self.index = next;
        Some(next)
    }
}
