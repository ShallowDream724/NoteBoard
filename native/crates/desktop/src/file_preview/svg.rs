use crate::{palette::ThemeName, source::SourceEditor};
use cpui::{Key, Shortcut, Ui};
use noteboard_workspace::read::{self, FileReadError};
use std::{path::Path, sync::mpsc};

const SOURCE_LIMIT: u64 = 2 * 1024 * 1024;

#[derive(Default)]
pub(super) struct SvgSource {
    pub visible: bool,
    editor: Option<SourceEditor>,
    loading: Option<mpsc::Receiver<Result<String, FileReadError>>>,
    error: Option<String>,
    find: bool,
    focus_find: bool,
    query: String,
}

impl SvgSource {
    pub(super) fn show(&mut self, ui: &mut Ui<'_>, path: &Path, width: f32, height: f32) {
        if self.editor.is_none() && self.loading.is_none() && self.error.is_none() {
            let path = path.to_owned();
            let wake = ui.waker();
            let (tx, rx) = mpsc::channel();
            match std::thread::Builder::new()
                .name("NoteBoard SVG source".into())
                .spawn(move || {
                    let text = read::read_file_with_limit(&path, Some(SOURCE_LIMIT), None)
                        .map(|f| f.content);
                    if tx.send(text).is_ok() {
                        wake.wake();
                    }
                }) {
                Ok(_) => self.loading = Some(rx),
                Err(e) => self.error = Some(e.to_string()),
            }
        }
        if let Some(job) = &self.loading {
            match job.try_recv() {
                Ok(result) => {
                    self.loading = None;
                    match result {
                        Ok(text) => self.editor = Some(SourceEditor::read_only(&text, "xml")),
                        Err(FileReadError::SizeLimitExceeded { .. }) => {
                            self.error = Some("SVG 源码超过 2 MiB，可用系统应用打开。".into())
                        }
                        Err(e) => self.error = Some(e.to_string()),
                    }
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.loading = None;
                    self.error = Some("无法读取 SVG 源码。".into());
                }
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }
        if let Some(error) = &self.error {
            ui.text(error).muted();
            if ui.button("用系统默认程序打开").clicked() {
                let _ = crate::platform::open_external(path);
            }
            return;
        }
        let Some(editor) = &mut self.editor else {
            ui.text("正在读取 SVG 源码…").muted();
            return;
        };
        if ui.input().shortcuts.contains(&Shortcut::command('f')) {
            self.find = true;
            self.focus_find = true;
        }
        let search_height = if self.find {
            let mut close = false;
            let mut find = None;
            ui.row().w_fill().h(32.).items_center().children(|ui| {
                let field = ui
                    .text_input(&mut self.query)
                    .w(180.)
                    .placeholder("查找 SVG 源码")
                    .aria_label("查找 SVG 源码")
                    .response();
                if self.focus_find {
                    ui.focus(&field);
                    self.focus_find = false;
                }
                if field.focused() && ui.input().keys.contains(&Key::Enter) {
                    find = Some(ui.input().shift);
                }
                if ui.button("上一处").ghost().clicked() {
                    find = Some(true);
                }
                if ui.button("下一处").ghost().clicked() {
                    find = Some(false);
                }
                close =
                    ui.button("关闭").ghost().clicked() || ui.input().keys.contains(&Key::Escape);
            });
            if let Some(backwards) = find {
                editor.find(&self.query, backwards);
            }
            if close {
                self.find = false;
            }
            32.
        } else {
            0.
        };
        let palette = [ThemeName::MoYe, ThemeName::HuPo, ThemeName::ChenGuang]
            .into_iter()
            .map(|name| name.palette())
            .find(|p| p.paper == ui.theme().background)
            .unwrap_or_else(|| ThemeName::ChenGuang.palette());
        editor.show(ui, palette, width, (height - search_height).max(1.), false);
    }
}
