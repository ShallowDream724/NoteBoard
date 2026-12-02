use crate::{palette::ThemeName, source::SourceEditor};
use cpui::{FileDialog, IconName, Ui};
use std::{path::PathBuf, sync::mpsc, thread};

const SAVE: &str = "save-authoring-guide";
const DIALOG: &str = "noteboard-authoring-guide";
const GUIDE: &str = include_str!("../../../../../skills/noteboard-authoring/SKILL.md");

#[derive(Default)]
pub(super) struct Guide {
    editor: Option<SourceEditor>,
    choosing: bool,
    writing: Option<mpsc::Receiver<std::io::Result<()>>>,
    message: Option<(String, bool)>,
}

impl Guide {
    pub(super) fn open(&mut self, ui: &mut Ui<'_>) {
        self.message = None;
        ui.open_dialog(DIALOG);
    }

    pub(super) fn is_open(&self, ui: &Ui<'_>) -> bool {
        ui.is_dialog_open(DIALOG) || self.choosing
    }

    pub(super) fn frame(&mut self, ui: &mut Ui<'_>, theme: ThemeName) {
        if self.choosing
            && let Some(paths) = ui.file_dialog_result(SAVE)
        {
            self.choosing = false;
            if let Some(path) = paths.first() {
                self.save(path.clone(), ui);
            }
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
                    self.content(ui, theme);
                    ui.button("关闭").ghost().clicked()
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
        ui.text("把这份 Skill 交给 AI，让它用 Markdown 和 NoteBoard 声明式语法生成可编辑内容。");
        let busy = self.writing.is_some() || self.choosing;
        ui.row().items_center().gap(8.).children(|ui| {
            if ui
                .button("复制完整 Skill")
                .icon(IconName::Copy)
                .primary()
                .clicked()
            {
                ui.copy_text(GUIDE);
                self.message = Some(("已复制完整 Skill。".into(), false));
            }
            if ui
                .button("保存 SKILL.md")
                .icon(IconName::Save)
                .outline()
                .disabled(busy)
                .clicked()
            {
                self.choosing = true;
                self.message = None;
                ui.show_file_dialog(
                    SAVE,
                    FileDialog::save_file()
                        .title("保存 AI 编写指南")
                        .file_name("SKILL.md")
                        .filter("Markdown", &["md"]),
                );
            }
        });
        if let Some((message, error)) = &self.message {
            let color = if *error {
                ui.theme().danger
            } else {
                ui.theme().muted_foreground
            };
            ui.text(message).text_color(color);
        }
        let width = ui.available_width().clamp(80., 464.);
        let height = (ui.window_size().1 * 0.38).clamp(90., 300.);
        self.editor
            .get_or_insert_with(|| SourceEditor::read_only(GUIDE, "markdown"))
            .show(ui, theme.palette(), width, height, false);
    }
}
