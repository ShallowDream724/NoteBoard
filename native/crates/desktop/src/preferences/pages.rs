use super::{choice, field};
use cpui::{FileDialog, Ui};
use noteboard_settings::{
    EditorSettings, FileSettings, NavigationPanelMode, TableColumnResizeMode, TypographySettings,
};
use noteboard_workspace::pandoc::{self, Status};
use std::sync::mpsc;

const PANDOC_PICKER: &str = "preferences-pandoc-program";
const WIDTHS: &[(&str, &str)] = &[
    ("narrow", "窄"),
    ("standard", "标准"),
    ("wide", "宽屏"),
    ("full", "全宽"),
];

pub(super) fn typography(ui: &mut Ui<'_>, t: &mut TypographySettings) {
    for (label, value, min, max) in [
        ("界面字号", &mut t.ui_font_size, 12, 18),
        ("正文字号", &mut t.content_font_size, 12, 26),
        ("源码字号", &mut t.mono_font_size, 10, 24),
        ("文件树字号", &mut t.explorer_font_size, 11, 18),
        ("文件树行高", &mut t.explorer_line_height, 20, 36),
    ] {
        number(ui, label, value, min, max);
    }
    for (label, value, min, max) in [
        ("正文行高", &mut t.content_line_height, 13, 24),
        ("源码行高", &mut t.mono_line_height, 12, 22),
    ] {
        ui.row().items_center().gap(6.).children(|ui| {
            ui.text(label).w(88.);
            let mut tenths = (*value * 10.).round() as u32;
            if ui.slider(&mut tenths, min..=max).w(108.).changed() {
                *value = f64::from(tenths) / 10.;
            }
            ui.text(format!("{:.1}", *value));
        });
    }
    choice(ui, "正文宽度", &mut t.content_width, WIDTHS);
    choice(ui, "源码宽度", &mut t.mono_content_width, WIDTHS);
    for (label, value) in [
        ("正文字体", &mut t.content_font_family),
        ("正文中文字体", &mut t.content_font_family_zh),
        ("源码字体", &mut t.mono_font_family),
        ("源码中文字体", &mut t.mono_font_family_zh),
        ("文件树字体", &mut t.explorer_font_family),
        ("文件树中文字体", &mut t.explorer_font_family_zh),
        ("界面字体", &mut t.ui_font_family),
        ("界面中文字体", &mut t.ui_font_family_zh),
    ] {
        field(ui, label, value, "系统默认");
    }
    ui.text("字体在下次启动时生效。").muted();
}

fn number(ui: &mut Ui<'_>, label: &str, value: &mut u32, min: u32, max: u32) {
    ui.row().items_center().gap(6.).children(|ui| {
        ui.text(label).w(88.);
        ui.slider(value, min..=max).w(108.);
        ui.text(*value);
    });
}

pub(super) fn editor(ui: &mut Ui<'_>, e: &mut EditorSettings) {
    choice(
        ui,
        "默认视图",
        &mut e.default_view_mode,
        &[("visual", "可视化模式"), ("source", "源码模式")],
    );
    ui.checkbox(&mut e.pure_markdown, "纯 Markdown 偏好");
    choice(
        ui,
        "选区工具栏",
        &mut e.selection_toolbar_position,
        &[("above", "选区上方"), ("below", "选区下方")],
    );
    ui.row().items_center().gap(6.).children(|ui| {
        ui.text("大纲与书签").w(88.);
        ui.select(
            &mut e.navigation_panel_mode,
            &[
                (NavigationPanelMode::Floating, "浮动面板"),
                (NavigationPanelMode::Docked, "右侧栏"),
            ],
        )
        .w(156.);
    });
    ui.checkbox(&mut e.enable_math, "数学公式渲染");
    ui.checkbox(&mut e.enable_mermaid, "Mermaid 图表渲染");
    ui.checkbox(&mut e.enable_block_handle, "显示块把手");
    ui.row().items_center().gap(6.).children(|ui| {
        ui.text("列宽拖动").w(88.);
        ui.select(
            &mut e.table_column_resize_mode,
            &[
                (TableColumnResizeMode::Grow, "随列宽调整整表"),
                (TableColumnResizeMode::Adjacent, "调整相邻列"),
            ],
        )
        .w(156.);
    });
    ui.checkbox(&mut e.show_line_numbers, "显示行号");
    ui.checkbox(&mut e.soft_wrap, "自动折行");
    ui.checkbox(&mut e.show_whitespace, "显示空格与制表符");
    ui.checkbox(&mut e.show_line_endings, "显示换行符");
    ui.checkbox(&mut e.show_indent_guides, "显示缩进导线");
    number(ui, "Tab 宽度", &mut e.tab_size, 1, 8);
    ui.checkbox(&mut e.insert_spaces, "空格代替 Tab");
}

pub(super) fn files(ui: &mut Ui<'_>, f: &mut FileSettings) {
    ui.checkbox(&mut f.auto_save_markdown, "自动保存笔记");
    ui.checkbox(&mut f.auto_save_board, "自动保存自由画板");
    ui.checkbox(&mut f.auto_save_other, "自动保存代码与纯文本");
    ui.checkbox(&mut f.force_manual_save, "只在手动保存时写入文件");
    ui.checkbox(&mut f.show_hidden_files, "显示隐藏文件");
    ui.checkbox(&mut f.restore_session, "启动时恢复上次会话");
    number(ui, "大文件阈值 (MB)", &mut f.large_file_confirm_mb, 1, 100);
    field(ui, "图片目录名称", &mut f.image_dir_name, "img");
}

#[derive(Default)]
pub(super) struct Pandoc {
    pending: Option<mpsc::Receiver<Status>>,
    result: Option<Status>,
    checked: Option<String>,
    selecting: bool,
    error: Option<String>,
}

impl Pandoc {
    fn check(&mut self, ui: &Ui<'_>, path: &str) {
        let (send, receive) = mpsc::channel();
        let path = path.trim().to_owned();
        self.checked = Some(path.clone());
        self.result = None;
        self.error = None;
        let wake = ui.waker();
        match std::thread::Builder::new()
            .name("NoteBoard Pandoc probe".into())
            .spawn(move || {
                if send.send(pandoc::probe(&path)).is_ok() {
                    wake.wake();
                }
            }) {
            Ok(_) => self.pending = Some(receive),
            Err(error) => self.error = Some(error.to_string()),
        }
    }

    pub(super) fn ui(&mut self, ui: &mut Ui<'_>, path: &mut String) {
        ui.text("PDF 可直接导出，Word、HTML 和 LaTeX 使用 Pandoc。");
        field(ui, "Pandoc 路径", path, "留空时自动查找");
        let mut check = self.checked.is_none();
        ui.row().gap(4.).children(|ui| {
            if ui
                .button("选择程序")
                .small()
                .ghost()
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
            check |= ui
                .button("检查")
                .small()
                .ghost()
                .disabled(self.pending.is_some())
                .clicked();
            if !path.is_empty() && ui.button("自动查找").small().ghost().clicked() {
                path.clear();
                check = true;
            }
            if ui.button("下载 Pandoc").small().ghost().clicked()
                && let Err(error) = crate::platform::open_link("https://pandoc.org/installing.html")
            {
                self.error = Some(error);
            }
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
        if check {
            self.check(ui, path);
        }
        if let Some(pending) = &self.pending {
            match pending.try_recv() {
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
        if self.checked.as_deref() != Some(path.trim()) {
            return;
        }
        if let Some(error) = &self.error {
            ui.text(error).muted();
        } else if self.pending.is_some() {
            ui.text("正在查找 Pandoc…").muted();
        } else if let Some(result) = &self.result {
            if result.available {
                ui.text(&result.version);
                if let Some(path) = &result.resolved_path {
                    ui.text(path).selectable().muted();
                }
            } else {
                ui.text("未找到可运行的 Pandoc，请选择程序或安装。").muted();
            }
        }
    }
}
