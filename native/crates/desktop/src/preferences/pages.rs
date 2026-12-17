use super::{
    choice,
    layout::{content_width, hint, row, section},
};
use cpui::{FileDialog, Ui};
use noteboard_settings::{
    EditorSettings, FileSettings, NavigationPanelMode, TableColumnResizeMode, TypographySettings,
};
use noteboard_workspace::pandoc::{self, Status};
use std::{
    ops::RangeInclusive,
    sync::{Arc, mpsc},
    time::{Duration, Instant},
};

const PANDOC_PICKER: &str = "preferences-pandoc-program";
const WIDTHS: &[(&str, &str)] = &[
    ("narrow", "窄"),
    ("standard", "标准"),
    ("wide", "宽屏"),
    ("full", "全宽"),
];

fn control_width(ui: &Ui<'_>) -> f32 {
    (ui.theme().font_size * 12. + 28.).min(content_width(ui) * 0.61)
}

pub(super) fn typography(
    ui: &mut Ui<'_>,
    t: &mut TypographySettings,
    fonts: &mut super::fonts::Picker,
) {
    let width = control_width(ui);
    section(ui, "界面与文件树", |ui| {
        number(ui, "界面字号", &mut t.ui_font_size, 12..=18, "px");
        number(
            ui,
            "文件树字号",
            &mut t.explorer_font_size,
            TypographySettings::EXPLORER_FONT_RANGE,
            "px",
        );
        number(
            ui,
            "文件树行高",
            &mut t.explorer_line_height,
            TypographySettings::EXPLORER_HEIGHT_RANGE,
            "px",
        );
        ui.row().w_fill().items_center().gap(8).children(|ui| {
            ui.column().w_fill().children(|ui| {
                hint(ui, "双指捏合或 Ctrl + 滚轮缩放文件名");
            });
            if ui
                .button("恢复文件树默认大小")
                .small()
                .ghost()
                .disabled(t.explorer_size() == TypographySettings::DEFAULT_EXPLORER_SIZE)
                .clicked()
            {
                (t.explorer_font_size, t.explorer_line_height) =
                    TypographySettings::DEFAULT_EXPLORER_SIZE;
            }
        });
    });
    section(ui, "正文", |ui| {
        number(ui, "正文字号", &mut t.content_font_size, 12..=26, "px");
        leading(ui, "正文行高", &mut t.content_line_height, 13..=24);
        choice(ui, "正文宽度", &mut t.content_width, WIDTHS, width);
    });
    section(ui, "源码与纯文本", |ui| {
        number(ui, "源码字号", &mut t.mono_font_size, 10..=24, "px");
        leading(ui, "源码行高", &mut t.mono_line_height, 12..=22);
        choice(ui, "源码宽度", &mut t.mono_content_width, WIDTHS, width);
    });
    section(ui, "字体", |ui| fonts.ui(ui, t));
}

fn leading(ui: &mut Ui<'_>, label: &str, value: &mut f64, range: RangeInclusive<u32>) {
    let mut tenths = (*value * 10.).round() as u32;
    if slider(ui, label, &mut tenths, range, |n| {
        format!("{:.1} 倍", f64::from(n) / 10.)
    }) {
        *value = f64::from(tenths) / 10.;
    }
}

fn number(ui: &mut Ui<'_>, label: &str, value: &mut u32, range: RangeInclusive<u32>, unit: &str) {
    slider(ui, label, value, range, |n| format!("{n} {unit}"));
}

fn slider(
    ui: &mut Ui<'_>,
    label: &str,
    value: &mut u32,
    range: RangeInclusive<u32>,
    format_value: impl FnOnce(u32) -> String,
) -> bool {
    let width = control_width(ui);
    let readout = ui.theme().font_size * 4.4;
    row(ui, label, "", |ui| {
        ui.row().items_center().gap(8).children(|ui| {
            let changed = ui
                .slider(value, range)
                .w((width - readout - 8.).max(54.))
                .min_h(26)
                .aria_label(label)
                .changed();
            ui.text(format_value(*value))
                .w(readout)
                .text_align(cpui::Align::End);
            changed
        })
    })
}

fn toggle(ui: &mut Ui<'_>, label: &str, help: &str, value: &mut bool) {
    // The child switch owns its click and keyboard focus. The surrounding
    // label and whitespace remain one additional pointer target.
    let (_, hit) = ui.column().w_fill().children_with_response(|ui| {
        row(ui, label, help, |ui| {
            ui.switch(value, "").min_h(26).aria_label(label);
        });
    });
    if hit.hovered() {
        ui.set_cursor(cpui::CursorIcon::Pointer);
    }
    if hit.clicked() {
        *value = !*value;
        ui.request_repaint();
    }
}

pub(super) fn editor(ui: &mut Ui<'_>, e: &mut EditorSettings) {
    let width = control_width(ui);
    section(ui, "视图与导航", |ui| {
        choice(
            ui,
            "默认视图",
            &mut e.default_view_mode,
            &[("visual", "可视化模式"), ("source", "源码模式")],
            width,
        );
        row(ui, "大纲与书签", "", |ui| {
            ui.select(
                &mut e.navigation_panel_mode,
                &[
                    (NavigationPanelMode::Floating, "浮动面板"),
                    (NavigationPanelMode::Docked, "右侧栏"),
                ],
            )
            .aria_label("大纲与书签")
            .w(width);
        });
        toggle(
            ui,
            "纯 Markdown 模式",
            "隐藏首页的 .nb 新建入口和笔记专属工具。",
            &mut e.pure_markdown,
        );
    });
    section(ui, "可视化编辑", |ui| {
        choice(
            ui,
            "选区工具栏",
            &mut e.selection_toolbar_position,
            &[("above", "选区上方"), ("below", "选区下方")],
            width,
        );
        row(ui, "拖动表格列宽时", "", |ui| {
            ui.select(
                &mut e.table_column_resize_mode,
                &[
                    (TableColumnResizeMode::Grow, "随列宽调整整表"),
                    (TableColumnResizeMode::Adjacent, "调整相邻列"),
                ],
            )
            .aria_label("拖动表格列宽时")
            .w(width);
        });
        toggle(ui, "显示块把手", "", &mut e.enable_block_handle);
        toggle(ui, "渲染数学公式", "", &mut e.enable_math);
        toggle(ui, "渲染 Mermaid 图表", "", &mut e.enable_mermaid);
    });
    section(ui, "源码与纯文本", |ui| {
        toggle(ui, "自动折行", "", &mut e.soft_wrap);
        toggle(ui, "显示行号", "", &mut e.show_line_numbers);
        toggle(ui, "显示空格与制表符", "", &mut e.show_whitespace);
        toggle(ui, "显示换行符", "", &mut e.show_line_endings);
        toggle(ui, "显示缩进导线", "", &mut e.show_indent_guides);
        number(ui, "Tab 宽度", &mut e.tab_size, 1..=8, "格");
        toggle(ui, "用空格代替 Tab", "", &mut e.insert_spaces);
    });
}

pub(super) fn files(ui: &mut Ui<'_>, f: &mut FileSettings) {
    section(ui, "保存方式", |ui| {
        toggle(
            ui,
            "仅手动保存",
            "开启后暂停自动保存，保留下方各项设置。",
            &mut f.force_manual_save,
        );
        for (label, value) in [
            ("自动保存笔记", &mut f.auto_save_markdown),
            ("自动保存自由画板", &mut f.auto_save_board),
            ("自动保存代码与纯文本", &mut f.auto_save_other),
        ] {
            toggle(ui, label, "", value);
        }
    });
    section(ui, "打开与浏览", |ui| {
        toggle(ui, "启动时恢复上次会话", "", &mut f.restore_session);
        toggle(ui, "显示隐藏文件", "", &mut f.show_hidden_files);
        number(
            ui,
            "打开大文件时确认",
            &mut f.large_file_confirm_mb,
            1..=100,
            "MB",
        );
        row(ui, "图片目录名称", "", |ui| {
            let width = control_width(ui);
            ui.text_input(&mut f.image_dir_name)
                .aria_label("图片目录名称")
                .max_length(32767)
                .placeholder("img")
                .w(width);
        });
    });
}

#[derive(Default)]
pub(super) struct Pandoc {
    pending: Option<PandocProbe>,
    result: Option<Status>,
    checked: Option<String>,
    check_at: Option<Instant>,
    selecting: bool,
    error: Option<String>,
}

struct PandocProbe {
    process: Arc<pandoc::Process>,
    response: mpsc::Receiver<Status>,
}

impl Drop for PandocProbe {
    fn drop(&mut self) {
        self.process.cancel();
    }
}

impl Pandoc {
    const EDIT_DELAY: Duration = Duration::from_millis(300);

    fn observe(&mut self, path: &str, now: Instant, immediate: bool) {
        let path = path.trim();
        if !immediate && self.checked.as_deref() == Some(path) {
            return;
        }
        let first = self.checked.is_none();
        self.checked = Some(path.to_owned());
        self.check_at = Some(if immediate || first {
            now
        } else {
            now + Self::EDIT_DELAY
        });
        self.pending = None;
        self.result = None;
        self.error = None;
    }

    pub(super) fn leave(&mut self) {
        self.pending = None;
        self.result = None;
        self.checked = None;
        self.check_at = None;
        self.error = None;
    }

    fn check(&mut self, ui: &Ui<'_>) {
        let (send, receive) = mpsc::channel();
        let path = self.checked.clone().expect("scheduled Pandoc path");
        let process = Arc::new(pandoc::Process::default());
        let worker = process.clone();
        let wake = ui.waker();
        match std::thread::Builder::new()
            .name("NoteBoard Pandoc probe".into())
            .spawn(move || {
                if send
                    .send(pandoc::probe_with_process(&path, &worker))
                    .is_ok()
                {
                    wake.wake();
                }
            }) {
            Ok(_) => {
                self.pending = Some(PandocProbe {
                    process,
                    response: receive,
                })
            }
            Err(error) => self.error = Some(error.to_string()),
        }
    }

    pub(super) fn ui(&mut self, ui: &mut Ui<'_>, path: &mut String) {
        let mut check = false;
        section(ui, "Pandoc", |ui| {
            hint(ui, "导出 Word、HTML 和 LaTeX 需要 Pandoc。PDF 可直接导出。");
            ui.row()
                .w_fill()
                .items_center()
                .py(12)
                .gap(8)
                .children(|ui| {
                    ui.text_input(path)
                        .aria_label("Pandoc 路径")
                        .max_length(32767)
                        .placeholder("留空时自动查找 Pandoc")
                        .w_fill();
                    if ui
                        .button("选择程序")
                        .outline()
                        .disabled(self.selecting)
                        .clicked()
                    {
                        self.selecting = true;
                        ui.show_file_dialog(
                            PANDOC_PICKER,
                            FileDialog::open_file()
                                .title("选择 Pandoc")
                                .filter("Pandoc", &["exe"]),
                        );
                    }
                });
            ui.row().w_fill().gap(8).items_center().children(|ui| {
                check |= ui.button("检查").small().outline().clicked();
                if !path.is_empty() && ui.button("自动查找").small().ghost().clicked() {
                    path.clear();
                    check = true;
                }
                ui.spacer();
                if ui.button("下载 Pandoc").small().ghost().clicked()
                    && let Err(error) =
                        crate::platform::open_link("https://pandoc.org/installing.html")
                {
                    self.error = Some(error);
                }
            });
        });
        if self.selecting
            && let Some(paths) = ui.file_dialog_result(PANDOC_PICKER)
        {
            self.selecting = false;
            if let Some(program) = paths.first() {
                *path = program.to_string_lossy().into_owned();
                check = true;
            }
        }
        let now = Instant::now();
        self.observe(path, now, check);
        if let Some(at) = self.check_at {
            if at <= now {
                self.check_at = None;
                self.check(ui);
            } else {
                ui.request_repaint_after(at.saturating_duration_since(now));
            }
        }
        if let Some(pending) = &self.pending {
            match pending.response.try_recv() {
                Ok(result) => {
                    self.result = Some(result);
                    self.pending = None;
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.error = Some("检查中断，请重试。".into());
                    self.pending = None;
                }
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }
        section(ui, "检查结果", |ui| {
            if let Some(error) = &self.error {
                let danger = ui.theme().danger;
                ui.text(error).text_color(danger);
            } else if self.pending.is_some() || self.check_at.is_some() {
                hint(ui, "正在查找 Pandoc…");
            } else if let Some(result) = &self.result {
                if result.available {
                    ui.text(&result.version);
                    if let Some(path) = &result.resolved_path {
                        ui.text(path).w_fill().selectable().muted();
                    }
                } else {
                    hint(
                        ui,
                        "未找到可运行的 Pandoc，请选择已安装的程序或下载后重试。",
                    );
                }
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn switch_and_its_label_each_toggle_exactly_once() {
        struct Page(FileSettings);
        impl cpui::App for Page {
            fn ui(&mut self, ui: &mut Ui<'_>) {
                files(ui, &mut self.0);
            }
        }
        let mut page = Page(FileSettings::default());
        let mut context = cpui::Context::new(cpui::Theme::light());
        let mut target = cpui::Offscreen::new(600., 520., 1.).unwrap();
        context.frame(&mut target, &mut page);
        let bounds = context
            .accessibility()
            .nodes
            .iter()
            .find(|(_, node)| {
                node.role() == cpui::accesskit::Role::Switch && node.label() == Some("仅手动保存")
            })
            .and_then(|(_, node)| node.bounds())
            .unwrap();
        let y = (bounds.y0 + bounds.y1) as f32 / 2.;
        let before = page.0.force_manual_save;
        for (x, expected) in [(20., !before), (bounds.x0 as f32 + 18., before)] {
            context.input.pointer = Some((x, y));
            context.input.pressed = true;
            context.input.down = true;
            context.frame(&mut target, &mut page);
            context.input.down = false;
            context.input.released = true;
            context.frame(&mut target, &mut page);
            assert_eq!(page.0.force_manual_save, expected);
        }
    }

    #[test]
    fn pandoc_edits_debounce_and_cancel_a_probe_for_the_previous_path() {
        let now = Instant::now();
        let mut pandoc = Pandoc::default();
        pandoc.observe(" old.exe  ", now, false);
        assert_eq!(pandoc.checked.as_deref(), Some("old.exe"));
        assert_eq!(pandoc.check_at, Some(now));
        let process = Arc::new(pandoc::Process::default());
        let (send, response) = mpsc::channel();
        pandoc.pending = Some(PandocProbe {
            process: process.clone(),
            response,
        });

        pandoc.observe("new", now, false);
        assert!(process.check().is_err());
        assert!(
            send.send(Status {
                available: true,
                version: "old".into(),
                resolved_path: None
            })
            .is_err()
        );
        assert_eq!(pandoc.check_at, Some(now + Pandoc::EDIT_DELAY));
        let second = now + Duration::from_millis(100);
        pandoc.observe("new.exe", second, false);
        assert_eq!(pandoc.check_at, Some(second + Pandoc::EDIT_DELAY));
        pandoc.observe("new.exe", second, true);
        assert_eq!(pandoc.check_at, Some(second));
        pandoc.leave();
        assert!(pandoc.check_at.is_none());
    }
}
