use std::path::PathBuf;

use cpui::{FileDialog, Ui};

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
        let current = locations::configured_path(path);
        let default = noteboard_settings::default_staging_directory();
        ui.text("未保存文件暂存区");
        ui.text(current.to_string_lossy()).selectable().muted();
        ui.row().gap(4.).children(|ui| {
            if ui
                .button("选择文件夹")
                .small()
                .ghost()
                .disabled(self.selecting)
                .clicked()
            {
                let mut dialog = FileDialog::open_folder().title("选择未保存文件暂存区");
                if current.is_dir() {
                    dialog = dialog.directory(&current);
                }
                self.selecting = true;
                self.error = None;
                ui.show_file_dialog(PICKER, dialog);
            }
            if ui
                .button("恢复默认")
                .small()
                .ghost()
                .disabled(current == PathBuf::from(&default))
                .clicked()
            {
                *path = default;
                self.previous = None;
                self.error = None;
            }
            if ui.button("打开暂存区").small().ghost().clicked() {
                self.error = locations::ensure(path)
                    .map_err(|error| error.to_string())
                    .and_then(|folder| platform::open_external(&folder))
                    .err();
            }
        });
        if self.selecting
            && let Some(result) = ui.file_dialog_result(PICKER)
        {
            self.selecting = false;
            if let Some(folder) = result.first() {
                *path = folder.to_string_lossy().into_owned();
                self.previous = None;
            }
        }
        if ui.button("历史暂存位置").small().ghost().clicked() {
            if self.previous.take().is_none() {
                match locations::previous_paths(&current) {
                    Ok(paths) => self.previous = Some(paths),
                    Err(error) => self.error = Some(error.to_string()),
                }
            }
        }
        if let Some(previous) = &self.previous {
            if previous.is_empty() {
                ui.text("暂无其他暂存位置").muted();
            }
            for folder in previous {
                ui.row().items_center().gap(4.).children(|ui| {
                    ui.text(folder.to_string_lossy())
                        .selectable()
                        .muted()
                        .w_fill();
                    if ui.button("打开").small().ghost().clicked() {
                        self.error = platform::open_external(folder).err();
                    }
                });
            }
        }
        if let Some(error) = &self.error {
            let danger = ui.theme().danger;
            ui.text(error).text_color(danger);
        }
    }
}

pub(super) fn prepare_change(path: &str) -> Result<(), String> {
    let current = noteboard_settings::load().file.staging_directory;
    locations::remember(&current, path).map_err(|error| format!("无法更改暂存区：{error}"))
}
