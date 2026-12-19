use std::path::{Path, PathBuf};

use cpui::{FileDialog, Font, IconName, Ui};

use super::layout;
use crate::{platform, recovery::locations};

const PICKER: &str = "preferences-staging-folder";

#[derive(Default)]
pub(super) struct Editor {
    selecting: bool,
    previous: Option<Vec<PathBuf>>,
    error: Option<String>,
}

impl Editor {
    pub(super) fn ui(&mut self, ui: &mut Ui<'_>, path: &mut String) {
        layout::section(ui, "未保存文件暂存区", |ui| self.location(ui, path));
    }

    fn location(&mut self, ui: &mut Ui<'_>, path: &mut String) {
        let current = locations::configured_path(path);
        let default = noteboard_settings::default_staging_directory();
        let shown = display_path(&current);
        let control = layout::control_width(ui);
        let size = ui.theme().font_size - 1.;
        let room = layout::content_width(ui) - control - 16.;
        let hint = shortened(ui, Font::ui(size), &shown, room);
        let name = current
            .file_name()
            .map_or_else(|| shown.clone(), |name| name.to_string_lossy().into_owned());
        let mut action = None;
        layout::row(ui, "暂存位置", &hint, |ui| {
            let trigger = folder_button(ui, &name, &shown, control, self.selecting);
            action = ui
                .dropdown_menu(&trigger)
                .children(|ui| {
                    let mut chosen = None;
                    if ui.menu_item("在资源管理器中打开").icon(IconName::FolderOpen).clicked() {
                        chosen = Some(Action::Open);
                    }
                    if ui.menu_item("选择其他文件夹…").icon(IconName::Folder).clicked() {
                        chosen = Some(Action::Choose);
                    }
                    if ui.menu_item("复制完整路径").icon(IconName::Copy).clicked() {
                        chosen = Some(Action::Copy);
                    }
                    ui.menu_separator();
                    let history = if self.previous.is_some() {
                        "收起历史暂存位置"
                    } else {
                        "查看历史暂存位置"
                    };
                    if ui.menu_item(history).icon(IconName::History).clicked() {
                        chosen = Some(Action::History);
                    }
                    if ui
                        .menu_item("恢复默认位置")
                        .icon(IconName::RotateCcw)
                        .disabled(current == PathBuf::from(&default))
                        .clicked()
                    {
                        chosen = Some(Action::Reset);
                    }
                    chosen
                })
                .flatten();
        });
        match action {
            Some(Action::Open) => {
                self.error = locations::ensure(path)
                    .map_err(|error| error.to_string())
                    .and_then(|folder| platform::open_external(&folder))
                    .err();
            }
            Some(Action::Choose) => {
                let mut dialog = FileDialog::open_folder().title("选择未保存文件暂存区");
                if current.is_dir() {
                    dialog = dialog.directory(&current);
                }
                self.selecting = true;
                self.error = None;
                ui.show_file_dialog(PICKER, dialog);
            }
            Some(Action::Copy) => ui.copy_text(&shown),
            Some(Action::History) => {
                if self.previous.take().is_none() {
                    match locations::previous_paths(&current) {
                        Ok(paths) => self.previous = Some(paths),
                        Err(error) => self.error = Some(error.to_string()),
                    }
                }
            }
            Some(Action::Reset) => {
                *path = default;
                self.previous = None;
                self.error = None;
            }
            None => {}
        }
        if self.selecting
            && let Some(result) = ui.file_dialog_result(PICKER)
        {
            self.selecting = false;
            if let Some(folder) = result.first() {
                *path = folder.to_string_lossy().into_owned();
                self.previous = None;
            }
        }
        if let Some(previous) = &self.previous {
            ui.column().w_fill().gap(2).pt(2).pb(6).children(|ui| {
                ui.text("历史暂存位置").text_size(size).muted();
                if previous.is_empty() {
                    layout::hint(ui, "暂无其他暂存位置");
                }
                for folder in previous {
                    let shown = display_path(folder);
                    let text = shortened(ui, Font::ui(size), &shown, room + control - 40.);
                    ui.row().w_fill().items_center().gap(8.).children(|ui| {
                        let muted = ui.theme().muted_foreground;
                        ui.icon(IconName::Folder).size(size + 1.).text_color(muted);
                        ui.text(text).text_size(size).muted().w_fill();
                        if layout::link(ui, "打开").tooltip(&shown).clicked() {
                            self.error = platform::open_external(folder).err();
                        }
                    });
                }
            });
        }
        if let Some(error) = &self.error {
            let danger = ui.theme().danger;
            ui.text(error).text_sm().text_color(danger).w_fill();
        }
    }
}

/// A folder chooser drawn like the selects beside it: the folder's icon and name on the left, the
/// chevron on the right. The menu it opens holds the actions on the folder.
fn folder_button(ui: &mut Ui<'_>, name: &str, path: &str, width: f32, busy: bool) -> cpui::Response {
    let theme = ui.theme();
    let height = theme.control_height;
    // The frame of a text field, so it lines up with the inputs and selects of the page.
    let frame = cpui::Style::default()
        .size(width, height)
        .rounded(theme.radius)
        .border(1, theme.border)
        .bg(theme.surface);
    ui.stack().size(width, height).children(|ui| {
        ui.container(frame).children(|_| {});
        let hit = ui
            .button("")
            .ghost()
            .metrics(height, 0., theme.radius, theme.font_size, 14.)
            .w(width)
            .disabled(busy)
            .aria_label(format!("暂存位置，{path}"))
            .tooltip(path)
            .response();
        ui.row()
            .size(width, height)
            .items_center()
            .px(10)
            .gap(8)
            .children(|ui| {
                let theme = ui.theme();
                ui.icon(IconName::Folder)
                    .size(15.)
                    .text_color(theme.muted_foreground);
                ui.text(name).truncate().text_color(theme.foreground).w_fill();
                ui.canvas(10., 6.).decorative().paint(|p| {
                    let ink = p.theme().muted_foreground;
                    p.line((1., 1.), (5., 5.), 1.5, ink);
                    p.line((5., 5.), (9., 1.), 1.5, ink);
                });
            });
        hit
    })
}

#[derive(Clone, Copy)]
enum Action {
    Open,
    Choose,
    Copy,
    History,
    Reset,
}

/// The path as Windows writes it: one kind of separator throughout.
fn display_path(path: &Path) -> String {
    let text = path.to_string_lossy();
    if cfg!(windows) {
        text.replace('/', "\\")
    } else {
        text.into_owned()
    }
}

/// `path` in `width`, folders dropped from the middle first: the drive and the folder itself
/// stay, as a path bar shows them.
fn shortened(ui: &Ui<'_>, font: Font, path: &str, width: f32) -> String {
    if ui.measure_text(font, path) <= width {
        return path.to_owned();
    }
    let separator = if cfg!(windows) { '\\' } else { '/' };
    let parts: Vec<&str> = path.split(separator).collect();
    let join = |head: usize, tail: usize| {
        let mut text = parts[..head].join(&separator.to_string());
        text.push(separator);
        text.push('…');
        for part in &parts[parts.len() - tail..] {
            text.push(separator);
            text.push_str(part);
        }
        text
    };
    for tail in (1..=3.min(parts.len().saturating_sub(2))).rev() {
        for head in (1..=3.min(parts.len() - tail - 1)).rev() {
            let text = join(head, tail);
            if ui.measure_text(font, &text) <= width {
                return text;
            }
        }
    }
    parts.last().map_or_else(String::new, |last| format!("…{separator}{last}"))
}

pub(super) fn prepare_change(path: &str) -> Result<(), String> {
    let current = noteboard_settings::load().file.staging_directory;
    locations::remember(&current, path).map_err(|error| format!("无法更改暂存区：{error}"))
}
