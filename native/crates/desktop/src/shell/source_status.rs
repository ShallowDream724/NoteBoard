use cpui::{Align, Side, Ui};
use noteboard_workspace::Encoding;

use super::statusbar;

use crate::{
    app::{Desktop, EncodingAction},
    format::FileKind,
    source::LineEnding,
    tab::{Tab, TabId},
};

const ENCODING_DIALOG: &str = "source-encoding";
const REOPEN_DIALOG: &str = "confirm-source-encoding";

const LANGUAGES: &[(&str, &str)] = &[
    ("plaintext", "纯文本"),
    ("bash", "Bash / Shell"),
    ("c", "C"),
    ("cpp", "C++"),
    ("csharp", "C#"),
    ("css", "CSS"),
    ("dart", "Dart"),
    ("dockerfile", "Dockerfile"),
    ("go", "Go"),
    ("html", "HTML"),
    ("ini", "INI"),
    ("java", "Java"),
    ("javascript", "JavaScript"),
    ("json", "JSON"),
    ("kotlin", "Kotlin"),
    ("latex", "LaTeX"),
    ("lua", "Lua"),
    ("markdown", "Markdown"),
    ("matlab", "MATLAB"),
    ("mermaid", "Mermaid"),
    ("noteboard", "NoteBoard"),
    ("php", "PHP"),
    ("plantuml", "PlantUML"),
    ("powershell", "PowerShell"),
    ("python", "Python"),
    ("r", "R"),
    ("ruby", "Ruby"),
    ("rust", "Rust"),
    ("sql", "SQL"),
    ("swift", "Swift"),
    ("toml", "TOML"),
    ("typescript", "TypeScript"),
    ("xml", "XML"),
    ("yaml", "YAML"),
];

const ENCODINGS: &[Encoding] = &[
    Encoding::Utf8,
    Encoding::Utf8Bom,
    Encoding::Utf16Le,
    Encoding::Utf16Be,
    Encoding::Gb18030,
    Encoding::Gbk,
    Encoding::Big5,
    Encoding::ShiftJis,
    Encoding::EucJp,
    Encoding::EucKr,
    Encoding::Windows1250,
    Encoding::Windows1251,
    Encoding::Windows1252,
    Encoding::Windows1253,
    Encoding::Windows1254,
    Encoding::Windows1255,
    Encoding::Windows1256,
    Encoding::Windows1257,
    Encoding::Windows1258,
    Encoding::Windows874,
    Encoding::Koi8R,
    Encoding::MacRoman,
];

pub(super) enum SourceAction {
    Language(&'static str),
    IndentStyle(bool),
    IndentWidth(usize),
    ConvertIndent(bool),
    DetectIndent,
    LineEnding(LineEnding),
    Reading,
    Encoding(EncodingAction),
}

fn code_controls(ui: &mut Ui<'_>, tab: &Tab, busy: bool) -> (bool, Option<SourceAction>) {
    let Some(loaded) = tab.ready() else {
        return (false, None);
    };
    let source = &loaded.source;
    let language = source.language();
    let label = LANGUAGES
        .iter()
        .find(|(id, _)| *id == language)
        .map_or(language, |(_, label)| *label);
    let mut picked = None;
    statusbar::divider(ui);
    let trigger = statusbar::button(ui, label)
        .disabled(busy)
        .tooltip("语法高亮语言")
        .response();
    let mut open = ui
        .popover(&trigger)
        .side(Side::Top)
        .align(Align::End)
        .w(205.0)
        .children(|ui| {
            if tab.path.is_some() {
                if ui.menu_item("按文件名识别").clicked() {
                    picked = Some(SourceAction::Language(tab.format.source_language()));
                }
                ui.menu_separator();
            }
            ui.scroll().w_fill().h(278.0).children(|ui| {
                for &(id, label) in LANGUAGES {
                    if ui.menu_item(label).checked(id == language).clicked() {
                        picked = Some(SourceAction::Language(id));
                    }
                }
            });
            if picked.is_some() {
                ui.close_popover();
            }
        })
        .is_some();

    let indent = source.indentation();
    let label = format!(
        "{} {}",
        if indent.spaces { "空格" } else { "Tab" },
        indent.width
    );
    statusbar::divider(ui);
    let trigger = statusbar::button(ui, &label)
        .disabled(busy)
        .tooltip("缩进设置")
        .response();
    open |= ui
        .popover(&trigger)
        .side(Side::Top)
        .align(Align::End)
        .w(278.0)
        .children(|ui| {
            for (spaces, label) in [(true, "使用空格缩进"), (false, "使用制表符缩进")]
            {
                if ui
                    .menu_item(label)
                    .checked(indent.spaces == spaces)
                    .clicked()
                {
                    picked = Some(SourceAction::IndentStyle(spaces));
                }
            }
            ui.menu_separator();
            ui.menu_label("缩进大小");
            ui.row().gap(3).children(|ui| {
                for width in 1..=8 {
                    let button = ui.button(width).small().w(27.0);
                    let button = if width == indent.width {
                        button.outline()
                    } else {
                        button.ghost()
                    };
                    if button.clicked() {
                        picked = Some(SourceAction::IndentWidth(width));
                    }
                }
            });
            ui.menu_separator();
            for (spaces, label) in [(true, "将缩进转换为空格"), (false, "将缩进转换为制表符")]
            {
                if ui.menu_item(label).clicked() {
                    picked = Some(SourceAction::ConvertIndent(spaces));
                }
            }
            if ui.menu_item("从内容中检测缩进方式").clicked() {
                picked = Some(SourceAction::DetectIndent);
            }
            if picked.is_some() {
                ui.close_popover();
            }
        })
        .is_some();

    (open, picked)
}

pub(super) fn status(
    ui: &mut Ui<'_>,
    tab: &Tab,
    busy: bool,
    source_mode: bool,
) -> (bool, Option<SourceAction>) {
    let Some(loaded) = tab.ready() else {
        return (false, None);
    };
    let mut picked = None;
    let encoding = loaded
        .file
        .as_ref()
        .map_or("UTF-8", |file| file.encoding_label());
    statusbar::divider(ui);
    let trigger = statusbar::button(ui, encoding)
        .disabled(busy)
        .tooltip("文件编码")
        .response();
    // Keep each menu's rows under their trigger while the adjacent menu fades out.
    let mut open = ui.key("footer-encoding-menu", |ui| ui
        .dropdown_menu(&trigger)
        .side(Side::Top)
        .align(Align::End)
        .children(|ui| {
            if ui
                .menu_item("通过编码重新打开…")
                .disabled(tab.path.is_none())
                .clicked()
            {
                picked = Some(SourceAction::Encoding(EncodingAction::Reopen));
            }
            if ui.menu_item("通过编码保存…").clicked() {
                picked = Some(SourceAction::Encoding(EncodingAction::Save));
            }
        })
        .is_some());

    let ending = loaded.source.line_ending();
    statusbar::divider(ui);
    let trigger = statusbar::button(ui, ending.label())
        .disabled(busy)
        .tooltip("行尾符")
        .response();
    open |= ui.key("footer-line-ending-menu", |ui| ui
        .dropdown_menu(&trigger)
        .side(Side::Top)
        .align(Align::End)
        .children(|ui| {
            for value in [LineEnding::Lf, LineEnding::Crlf] {
                if ui
                    .menu_item(value.label())
                    .checked(ending == value)
                    .clicked()
                {
                    picked = Some(SourceAction::LineEnding(value));
                }
            }
        })
        .is_some());
    if source_mode
        && tab.format.kind.note().is_none()
        && let Some(active) = loaded.source.reading_status()
    {
        statusbar::divider(ui);
        let label = if active {
            "结束阅读"
        } else {
            "长行阅读"
        };
        let tooltip = if active {
            "恢复当前文件的编辑布局"
        } else {
            "展开当前文件的长行，仅改变显示"
        };
        if statusbar::button(ui, label)
            .disabled(busy)
            .tooltip(tooltip)
            .clicked()
        {
            picked = Some(SourceAction::Reading);
        }
    }
    if source_mode {
        let (code_open, code_action) = code_controls(ui, tab, busy);
        open |= code_open;
        picked = code_action.or(picked);
    }
    (open, picked)
}

impl Desktop {
    pub(super) fn source_status_action(
        &mut self,
        id: TabId,
        action: SourceAction,
        ui: &mut Ui<'_>,
    ) {
        let require_write = matches!(
            action,
            SourceAction::LineEnding(_)
                | SourceAction::ConvertIndent(_)
                | SourceAction::Encoding(EncodingAction::Save)
        );
        if !self.can_edit_source_format(id, require_write) {
            return;
        }
        if let SourceAction::Encoding(action) = action {
            self.source_formats.choice = Some((id, action));
            ui.open_dialog(ENCODING_DIALOG);
            return;
        }
        let Some(loaded) = self.tab_mut(id).and_then(Tab::ready_mut) else {
            return;
        };
        let source = &mut loaded.source;
        let mut indentation = source.indentation();
        let message = match action {
            SourceAction::Reading => {
                source.toggle_reading(ui.waker());
                None
            }
            SourceAction::Language(language) => {
                source.set_language(language);
                None
            }
            SourceAction::IndentStyle(spaces) => {
                indentation.spaces = spaces;
                source.set_indentation(indentation);
                None
            }
            SourceAction::IndentWidth(width) => {
                indentation.width = width;
                source.set_indentation(indentation);
                None
            }
            SourceAction::LineEnding(ending) => {
                source.convert_line_ending(ending);
                None
            }
            SourceAction::ConvertIndent(spaces) => match source.convert_indentation(spaces) {
                Ok(true) => None,
                Ok(false) => Some(("当前文件没有需要转换的缩进", false)),
                Err(error) => Some((error, true)),
            },
            SourceAction::DetectIndent => match source.detect_indentation() {
                Ok(Some(detected)) => {
                    source.set_indentation(detected);
                    None
                }
                Ok(None) => Some(("未检测到明确的缩进格式", false)),
                Err(error) => Some((error, true)),
            },
            SourceAction::Encoding(_) => unreachable!(),
        };
        if let Some((message, error)) = message {
            self.report(message, error);
        }
        self.focus_editor = true;
        ui.request_repaint();
    }

    pub(super) fn source_status_dialogs(&mut self, ui: &mut Ui<'_>) -> bool {
        if let Some((id, action)) = self.source_formats.choice {
            let current = self
                .tab(id)
                .and_then(Tab::ready)
                .and_then(|loaded| loaded.file.as_ref())
                .map(|file| file.encoding());
            let native = self
                .tab(id)
                .is_some_and(|tab| tab.format.kind == FileKind::NoteBoard);
            let choices = if native && action == EncodingAction::Save {
                &ENCODINGS[..1]
            } else {
                ENCODINGS
            };
            let title = if action == EncodingAction::Save {
                "通过编码保存"
            } else {
                "通过编码重新打开"
            };
            let picked = ui
                .dialog(ENCODING_DIALOG)
                .title(title)
                .children(|ui| {
                    let mut picked = None;
                    ui.column().gap(4).children(|ui| {
                        for row in choices.chunks(3) {
                            ui.row().gap(5).children(|ui| {
                                for &encoding in row {
                                    let button = ui.button(encoding.label()).small().w(112.0);
                                    let button = if current == Some(encoding) {
                                        button.outline()
                                    } else {
                                        button.ghost()
                                    };
                                    if button.clicked() {
                                        picked = Some(encoding);
                                    }
                                }
                            });
                        }
                        if ui.button("取消").ghost().clicked() {
                            ui.close_dialog(ENCODING_DIALOG);
                        }
                    });
                    picked
                })
                .flatten();
            if let Some(encoding) = picked {
                ui.close_dialog(ENCODING_DIALOG);
                self.choose_encoding(id, action, encoding, ui);
                if self.source_formats.confirm_reopen.is_some() {
                    ui.open_dialog(REOPEN_DIALOG);
                }
            }
            if !ui.is_dialog_open(ENCODING_DIALOG) {
                self.source_formats.choice = None;
            }
        }
        if let Some(request) = self.source_formats.confirm_reopen.as_ref() {
            let title = self
                .tab(request.id)
                .map_or("文档", |tab| tab.title.as_str());
            let confirmed = ui
                .dialog(REOPEN_DIALOG)
                .title("重新打开文件？")
                .children(|ui| {
                    ui.text(format!("重新打开“{title}”将丢弃未保存的修改。"));
                    let mut confirmed = false;
                    ui.row().gap(8).children(|ui| {
                        if ui.button("取消").ghost().clicked() {
                            ui.close_dialog(REOPEN_DIALOG);
                        }
                        confirmed = ui.button("重新打开").primary().clicked();
                    });
                    confirmed
                })
                == Some(true);
            if confirmed {
                ui.close_dialog(REOPEN_DIALOG);
                if let Some(request) = self.source_formats.confirm_reopen.take() {
                    self.reopen_encoded(request, ui);
                }
            } else if !ui.is_dialog_open(REOPEN_DIALOG) {
                self.source_formats.confirm_reopen = None;
            }
        }
        ui.is_dialog_open(ENCODING_DIALOG) || ui.is_dialog_open(REOPEN_DIALOG)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{format::FileFormat, palette::ThemeName};
    use cpui::{Context, Offscreen, Shortcut, accesskit::Role};

    fn click(ctx: &mut Context, target: &mut Offscreen, desktop: &mut Desktop, label: &str) {
        let tree = ctx.accessibility();
        let (_, node) = tree
            .nodes
            .iter()
            .find(|(_, node)| {
                node.label() == Some(label)
                    && matches!(
                        node.role(),
                        Role::Button | Role::MenuItem | Role::MenuItemCheckBox
                    )
            })
            .unwrap_or_else(|| panic!("could not find {label}"));
        let rect = node.bounds().unwrap();
        ctx.input.pointer = Some((
            ((rect.x0 + rect.x1) * 0.5) as f32,
            ((rect.y0 + rect.y1) * 0.5) as f32,
        ));
        ctx.input.pressed = true;
        ctx.input.down = true;
        ctx.frame(target, desktop);
        ctx.input.down = false;
        ctx.input.released = true;
        ctx.frame(target, desktop);
        ctx.frame(target, desktop);
    }

    #[test]
    fn footer_controls_apply_source_settings_by_click() {
        let mut desktop = Desktop::new(Vec::new(), false);
        desktop.active = Some(1);
        let mut tab = Tab::draft(1, FileFormat::draft(FileKind::Source));
        tab.ready_mut().unwrap().source.replace(0..0, "上\n下");
        desktop.tabs.push(tab);
        let mut context = Context::new(ThemeName::ChenGuang.theme());
        let mut target = Offscreen::new(1000.0, 720.0, 1.0).unwrap();
        context.frame(&mut target, &mut desktop);

        click(&mut context, &mut target, &mut desktop, "空格 2");
        click(&mut context, &mut target, &mut desktop, "使用制表符缩进");
        assert!(
            !desktop
                .active_tab()
                .unwrap()
                .ready()
                .unwrap()
                .source
                .indentation()
                .spaces
        );
        click(&mut context, &mut target, &mut desktop, "LF");
        click(&mut context, &mut target, &mut desktop, "CRLF");
        assert_eq!(
            desktop.active_tab().unwrap().ready().unwrap().source.text(),
            "上\r\n下"
        );

        click(&mut context, &mut target, &mut desktop, "UTF-8");
        click(&mut context, &mut target, &mut desktop, "通过编码保存…");
        click(&mut context, &mut target, &mut desktop, "UTF-16 LE");
        assert_eq!(desktop.save_dialog, Some(1));
    }

    #[test]
    fn long_line_reading_footer_preserves_copy_save_and_cancel_bytes() {
        use std::time::{Duration, Instant};

        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("sample.js");
        let original = "console.log('长行 ; { }');".repeat(30);
        std::fs::write(&path, &original).unwrap();
        let mut desktop = Desktop::new(vec![path.clone()], false);
        let mut context = Context::new(ThemeName::ChenGuang.theme());
        let mut target = Offscreen::new(1000., 720., 1.).unwrap();
        let deadline = Instant::now() + Duration::from_secs(8);
        loop {
            context.frame(&mut target, &mut desktop);
            if context
                .accessibility()
                .nodes
                .iter()
                .any(|(_, node)| node.label() == Some("长行阅读"))
            {
                break;
            }
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(3));
        }
        let id = desktop.active.unwrap();
        let source = &mut desktop.tab_mut(id).unwrap().ready_mut().unwrap().source;
        let revised = format!("{original} ");
        source.replace(original.len()..original.len(), " ");
        source.select_range(0..revised.len());
        let revision = source.revision();
        context.frame(&mut target, &mut desktop);
        click(&mut context, &mut target, &mut desktop, "长行阅读");
        assert_eq!(
            desktop
                .tab(id)
                .unwrap()
                .ready()
                .unwrap()
                .source
                .reading_status(),
            Some(true)
        );
        context.input.keys.push(cpui::Key::Copy);
        assert_eq!(
            context
                .frame(&mut target, &mut desktop)
                .clipboard
                .as_deref(),
            Some(revised.as_str())
        );
        context.input.shortcuts.push(Shortcut::command('s'));
        context.frame(&mut target, &mut desktop);
        let deadline = Instant::now() + Duration::from_secs(8);
        while desktop.tab(id).unwrap().dirty() {
            assert!(Instant::now() < deadline, "{:?}", desktop.status);
            context.frame(&mut target, &mut desktop);
            std::thread::sleep(Duration::from_millis(3));
        }
        assert_eq!(std::fs::read(&path).unwrap(), revised.as_bytes());
        click(&mut context, &mut target, &mut desktop, "结束阅读");
        let source = &desktop.tab(id).unwrap().ready().unwrap().source;
        assert_eq!(source.reading_status(), Some(false));
        assert_eq!(source.text(), revised);
        assert_eq!(source.revision(), revision);
        assert_eq!(source.selection(), 0..revised.len());
    }
}
