use super::layout;
use crate::{palette::ThemeName, source::SourceEditor};
use cpui::{FileDialog, IconName, Ui};
use std::{path::PathBuf, sync::mpsc, thread};

const SAVE: &str = "save-authoring-guide";
const DIALOG: &str = "noteboard-authoring-guide";
const GUIDE: &str = include_str!("../../../../../skills/noteboard-authoring/SKILL.md");

#[derive(Default)]
pub(super) struct Guide {
    editor: Option<SourceEditor>,
    writing: Option<mpsc::Receiver<std::io::Result<()>>>,
    message: Option<(String, bool)>,
}

impl Guide {
    pub(super) fn open(&mut self, ui: &mut Ui<'_>) {
        self.message = None;
        ui.open_dialog(DIALOG);
    }

    pub(super) fn is_open(&self, ui: &Ui<'_>) -> bool {
        ui.is_dialog_open(DIALOG)
    }

    pub(super) fn frame(&mut self, ui: &mut Ui<'_>, theme: ThemeName) {
        if let Some(path) = ui.file_dialog_result(SAVE).and_then(|paths| paths.first()) {
            self.save(path.clone(), ui);
        }
        if let Some(writing) = &self.writing {
            match writing.try_recv() {
                Ok(result) => {
                    self.writing = None;
                    self.message = Some(match result {
                        Ok(()) => ("已保存 SKILL.md。".into(), false),
                        Err(error) => (format!("保存失败：{error}"), true),
                    });
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.writing = None;
                    self.message = Some(("保存中断，请重试。".into(), true));
                }
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }
        if ui.is_dialog_open(DIALOG) {
            let close = ui
                .dialog(DIALOG)
                .title("NoteBoard · AI 编写指南")
                .children(|ui| {
                    let width = ui.available_width().clamp(80., 464.);
                    self.guide(ui, theme, width, false);
                    ui.row()
                        .w_fill()
                        .justify_end()
                        .children(|ui| ui.button("关闭").ghost().clicked())
                });
            if close == Some(true) {
                ui.close_dialog(DIALOG);
            }
        }
    }

    fn save(&mut self, path: PathBuf, ui: &Ui<'_>) {
        let (output, result) = mpsc::channel();
        let wake = ui.waker();
        match thread::Builder::new()
            .name("NoteBoard authoring guide".into())
            .spawn(move || {
                if output
                    .send(noteboard_workspace::write_state(&path, GUIDE.as_bytes()))
                    .is_ok()
                {
                    wake.wake();
                }
            }) {
            Ok(_) => self.writing = Some(result),
            Err(error) => self.message = Some((format!("保存失败：{error}"), true)),
        }
    }

    pub(super) fn content(&mut self, ui: &mut Ui<'_>, theme: ThemeName) {
        let width = layout::content_width(ui);
        self.guide(ui, theme, width, true);
    }

    fn guide(&mut self, ui: &mut Ui<'_>, theme: ThemeName, width: f32, nested: bool) {
        ui.column().w_fill().gap(12).children(|ui| {
            layout::hint(ui, "把指南交给 AI，即可生成适合粘贴到源码模式的正文，或直接读写 NB 文档。");
            self.actions(ui);
        });
        let height = (ui.window_size().1 * 0.42).clamp(90., 340.);
        layout::section(ui, "指南预览", |ui| {
            let editor = self.editor
                .get_or_insert_with(|| SourceEditor::read_only(GUIDE, "markdown"));
            if nested {
                editor.show_nested_preview(ui, theme.palette(), width, height);
            } else {
                editor.show(ui, theme.palette(), width, height, false);
            }
        });
    }

    fn actions(&mut self, ui: &mut Ui<'_>) {
        let busy = self.writing.is_some();
        ui.row()
            .w_fill()
            .flex_wrap()
            .items_center()
            .gap(8.)
            .children(|ui| {
                if ui
                    .button("复制指南")
                    .icon(IconName::Copy)
                    .small()
                    .primary()
                    .clicked()
                {
                    ui.copy_text(GUIDE);
                    self.message = Some(("已复制完整指南".into(), false));
                }
                if ui
                    .button(if busy {
                        "正在保存…"
                    } else {
                        "保存 SKILL.md"
                    })
                    .icon(IconName::Save)
                    .small()
                    .outline()
                    .disabled(busy)
                    .clicked()
                {
                    self.message = None;
                    ui.show_file_dialog(
                        SAVE,
                        FileDialog::save_file()
                            .title("保存 AI 编写指南")
                            .file_name("SKILL.md")
                            .filter("Markdown", &["md"]),
                    );
                }
                if let Some((message, false)) = &self.message {
                    ui.text(message).text_sm().muted();
                }
            });
        if let Some((message, true)) = &self.message {
            let danger = ui.theme().danger;
            ui.text(message).text_sm().text_color(danger).w_fill();
        }
    }
}
