mod cards;
mod icons;

use std::path::{Path, PathBuf};

use cpui::{Align, IconName, Style, Ui};

use crate::{
    Palette,
    app::{
        Desktop, display_path,
        home::{MORE, NewDocument, PRIMARY},
    },
};

use cards::{Colors, button, new_grid, open_grid};

const FORMATS_DIALOG: &str = "new-document-more-formats";
const PATH_DIALOG: &str = "open-local-path";
const PAGE_PADDING: f32 = 32.0;
const BRAND_HEIGHT: f32 = 197.0;
const DISCLOSURE_HEIGHT: f32 = 38.0;
const HISTORY_SUMMARY: f32 = 29.0;
const HISTORY_ROW: f32 = 33.0;

pub(super) enum Action {
    New(NewDocument),
    More,
    OpenFiles,
    OpenFolder,
    Staging,
    CompareText,
    Favorites,
    Example,
    Guide,
    Recent(PathBuf),
    Resume(PathBuf),
    ForgetFile(PathBuf),
    ForgetWorkspace(PathBuf),
}

impl Desktop {
    pub(super) fn welcome(&mut self, ui: &mut Ui<'_>, width: f32, height: f32, palette: Palette) {
        let colors = Colors::from(palette);
        let mut action = None;
        let more = ui.local("home-more-formats", || false);
        let resume = ui.local("home-resume-workspace", || false);
        let recent = ui.local("home-recent-files", || true);
        let disabled = self.files.busy || self.home.busy();
        let pure_markdown = self.preferences.values().editor.pure_markdown;
        let workspaces = if self.preferences.values().file.restore_session {
            self.home.workspaces.len()
        } else {
            0
        };
        let recent_files = self.navigation.recent.len();
        let primary_count = PRIMARY
            .iter()
            .filter(|entry| entry.visible(pure_markdown))
            .count()
            + 1;
        let more_count = MORE
            .iter()
            .filter(|entry| entry.visible(pure_markdown))
            .count();
        let content_height = BRAND_HEIGHT
            + 26.0
            + cards::grid_height(primary_count, 3, false)
            + 12.0
            + DISCLOSURE_HEIGHT
            + if more {
                10.0 + 24.0 + cards::grid_height(more_count, 3, true)
            } else {
                0.0
            }
            + 12.0
            + cards::grid_height(4, 2, false)
            + history_height(workspaces, resume)
            + history_height(recent_files, recent);
        let scroll_gutter = if content_height + 2.0 * PAGE_PADDING > height {
            10.0
        } else {
            0.0
        };
        let viewport_width = (width - scroll_gutter).max(1.0);
        let content_width = (viewport_width - 48.0).clamp(150.0, 840.0);
        let font_size = ui.theme().font_size;
        let mut toggles = [false; 3];
        ui.scroll()
            .focus_offscreen()
            .size(width, height)
            .bg(colors.paper)
            .children(|ui| {
                ui.container(
                    Style::column()
                        .w(viewport_width)
                        .min_h(height)
                        .py(PAGE_PADDING)
                        .items_center()
                        .justify_center(),
                )
                .children(|ui| {
                    ui.column().w(content_width).items_center().children(|ui| {
                        action = brand(ui, content_width, font_size, disabled, &colors);
                        ui.column().h(26);
                        action = new_grid(
                            ui,
                            PRIMARY,
                            content_width,
                            false,
                            disabled,
                            pure_markdown,
                            &colors,
                        )
                        .or(action.take());
                        ui.column().h(12);
                        toggles[0] = more_formats(ui, content_width, more, &colors);
                        if more {
                            ui.column().h(10);
                            ui.container(colors.panel()).children(|ui| {
                                action = new_grid(
                                    ui,
                                    MORE,
                                    content_width - 24.0,
                                    true,
                                    disabled,
                                    pure_markdown,
                                    &colors,
                                )
                                .or(action.take());
                            });
                        }
                        ui.column().h(12);
                        action = open_grid(ui, content_width, disabled, &colors, |id| {
                            self.preferences
                                .bindings()
                                .first(id)
                                .map(|shortcut| shortcut.to_string())
                        })
                        .or(action.take());
                        if workspaces > 0 {
                            ui.column().h(12);
                            toggles[1] = history_summary(ui, "继续工作区", resume, &colors);
                            if resume {
                                ui.column().h(4);
                                for root in self
                                    .home
                                    .workspaces
                                    .iter()
                                    .filter_map(|item| item.root.as_deref())
                                {
                                    recent_row(
                                        ui,
                                        content_width,
                                        root,
                                        &colors,
                                        disabled,
                                        &mut action,
                                        true,
                                    );
                                }
                            }
                        }
                        if recent_files > 0 {
                            ui.column().h(12);
                            toggles[2] = history_summary(ui, "最近文件", recent, &colors);
                            if recent {
                                ui.column().h(4);
                                for path in &self.navigation.recent {
                                    recent_row(
                                        ui,
                                        content_width,
                                        path,
                                        &colors,
                                        disabled,
                                        &mut action,
                                        false,
                                    );
                                }
                            }
                        }
                    });
                });
            });
        for ((id, initial), toggled) in [
            ("home-more-formats", false),
            ("home-resume-workspace", false),
            ("home-recent-files", true),
        ]
        .into_iter()
        .zip(toggles)
        {
            if toggled {
                ui.local_mut(id, || initial, |open| *open = !*open);
                ui.request_repaint();
            }
        }
        if let Some(action) = action {
            self.home_action(action, ui);
        }
    }

    pub(super) fn new_document_menu(&self, ui: &mut Ui<'_>) -> Option<Action> {
        let disabled = self.files.busy || self.home.busy();
        let pure_markdown = self.preferences.values().editor.pure_markdown;
        for &entry in PRIMARY.iter().filter(|item| item.visible(pure_markdown)) {
            if ui
                .menu_item(entry.label())
                .icon(entry.icon)
                .disabled(disabled)
                .clicked()
            {
                return Some(Action::New(entry));
            }
        }
        ui.menu_separator();
        if ui
            .menu_item("更多新建格式…")
            .icon(IconName::FileCode)
            .disabled(disabled)
            .clicked()
        {
            return Some(Action::More);
        }
        ui.menu_separator();
        for (label, icon, action) in open_actions() {
            if ui.menu_item(label).icon(icon).disabled(disabled).clicked() {
                return Some(action);
            }
        }
        None
    }

    pub(super) fn home_dialog(&mut self, ui: &mut Ui<'_>) -> bool {
        if ui.is_dialog_open(PATH_DIALOG) {
            self.home_path_dialog(ui);
            return true;
        }
        if ui.is_dialog_open(crate::favorites::DIALOG) {
            let active = self.active_tab().and_then(|tab| tab.path.clone());
            if let Some(path) = self.favorites.show(ui, active.as_deref()) {
                self.open_file(&path, ui);
            }
            return true;
        }
        if !ui.is_dialog_open(FORMATS_DIALOG) {
            return false;
        }
        let mut action = None;
        let pure_markdown = self.preferences.values().editor.pure_markdown;
        let colors = Colors::from(self.theme.palette());
        let width = (ui.window_size().0 - 120.0).clamp(350.0, 670.0);
        ui.dialog(FORMATS_DIALOG)
            .title("更多新建格式")
            .children(|ui| {
                action = new_grid(
                    ui,
                    MORE,
                    width,
                    true,
                    self.files.busy || self.home.busy(),
                    pure_markdown,
                    &colors,
                );
            });
        if let Some(action) = action {
            ui.close_dialog(FORMATS_DIALOG);
            self.home_action(action, ui);
        }
        true
    }

    pub(super) fn home_action(&mut self, action: Action, ui: &mut Ui<'_>) {
        match action {
            Action::New(entry) => self.create_document(entry, ui),
            Action::More => ui.open_dialog(FORMATS_DIALOG),
            Action::OpenFiles => self.prompt_open_path(ui),
            Action::OpenFolder => self.prompt_folder(ui),
            Action::Staging => self.open_staging_area(ui),
            Action::CompareText => self.open_comparison(ui),
            Action::Favorites => self.favorites.open(ui),
            Action::Example => self.open_showcase(ui),
            Action::Guide => self.preferences.open_guide(ui),
            Action::Recent(path) => self.open_file(&path, ui),
            Action::Resume(path) => self.resume_workspace(&path, ui),
            Action::ForgetFile(path) => self.navigation.forget(&path),
            Action::ForgetWorkspace(path) => self.remove_workspace(&path),
        }
    }

    pub(super) fn prompt_open_path(&mut self, ui: &mut Ui<'_>) {
        if self.files.busy || self.home.busy() || ui.is_dialog_open(PATH_DIALOG) {
            return;
        }
        self.home.path_input.clear();
        self.home.path_error = None;
        self.home.path_focus = true;
        ui.open_dialog(PATH_DIALOG);
    }

    fn home_path_dialog(&mut self, ui: &mut Ui<'_>) {
        let mut submit = false;
        let mut browse_files = false;
        let mut browse_folder = false;
        let width = (ui.window_size().0 - 108.0).clamp(340.0, 442.0);
        ui.dialog(PATH_DIALOG)
            .title("打开文件或文件夹")
            .children(|ui| {
                ui.column().w(width).gap(14).children(|ui| {
                    ui.text("粘贴路径即可打开，也可以浏览本地文件或文件夹。")
                        .text_size(13)
                        .muted()
                        .w_fill();
                    let before = self.home.path_input.clone();
                    let input = ui
                        .text_input(&mut self.home.path_input)
                        .aria_label("文件或文件夹路径")
                        .placeholder(r"C:\笔记\文档.md 或 C:\笔记")
                        .w_fill()
                        .response();
                    if std::mem::take(&mut self.home.path_focus) {
                        ui.focus(&input);
                    }
                    if before != self.home.path_input {
                        self.home.path_error = None;
                    }
                    if let Some(error) = self.home.path_error {
                        let danger = ui.theme().danger;
                        ui.text(error).text_size(13).text_color(danger).w_fill();
                    }
                    ui.row().w_fill().justify_end().gap(8).children(|ui| {
                        browse_files = ui.button("浏览文件…").outline().clicked();
                        browse_folder = ui.button("浏览文件夹…").outline().clicked();
                        submit = ui.button("打开").primary().clicked() || input.submitted();
                    });
                });
            });
        let browse_files = browse_files || (submit && self.home.path_input.trim().is_empty());
        if browse_files || browse_folder {
            ui.close_dialog(PATH_DIALOG);
        }
        if browse_files {
            self.prompt_files(ui);
        } else if browse_folder {
            self.prompt_folder(ui);
        } else if submit {
            match self.open_home_path(ui) {
                Ok(()) => ui.close_dialog(PATH_DIALOG),
                Err(error) => {
                    self.home.path_error = Some(error);
                    self.home.path_focus = true;
                    ui.request_repaint();
                }
            }
        }
    }
}

fn open_actions() -> [(&'static str, IconName, Action); 5] {
    [
        ("打开文件", IconName::Search, Action::OpenFiles),
        ("打开文件夹", IconName::FolderOpen, Action::OpenFolder),
        ("打开暂存区", IconName::Archive, Action::Staging),
        ("文本对比", IconName::ArrowLeftRight, Action::CompareText),
        ("收藏夹", IconName::Star, Action::Favorites),
    ]
}

fn brand(
    ui: &mut Ui<'_>,
    width: f32,
    font_size: f32,
    disabled: bool,
    colors: &Colors,
) -> Option<Action> {
    let mut action = None;
    ui.column().w_fill().items_center().gap(12).children(|ui| {
        let logo_size = icons::BRAND_SIZE;
        let shadow_size = icons::BRAND_WITH_SHADOW_SIZE;
        let offset = (logo_size - shadow_size) / 2.0;
        ui.stack()
            .size(logo_size, logo_size)
            .center()
            .children(|ui| {
                ui.image(icons::brand())
                    .size(shadow_size, shadow_size)
                    .offset(offset, offset)
                    .alt("NoteBoard");
            });
        ui.stack().h(42).w_fill().center().children(|ui| {
            ui.heading("NoteBoard")
                .text_size(26)
                .font_semibold()
                .text_color(colors.heading);
        });
        ui.stack().h(21).w_fill().center().children(|ui| {
            ui.text("轻量双模笔记、思维导图与专业图表工作台")
                .text_size(13)
                .text_color(colors.muted)
                .text_align(Align::Center)
                .w_fill()
                .truncate();
        });
        ui.row()
            .w_fill()
            .justify_center()
            .flex_wrap()
            .gap(8)
            .children(|ui| {
                for (label, size, intent) in [
                    ("浏览功能示例", font_size * 8.0, Action::Example),
                    ("AI 编写指南", font_size * 5.1 + 26.0, Action::Guide),
                ] {
                    let size = size.min(width);
                    if button(
                        ui,
                        label,
                        (size, 34.0),
                        colors.button(colors.surface, 6.0),
                        disabled && matches!(intent, Action::Example),
                        |ui| {
                            ui.stack().size(size, 34).center().children(|ui| {
                                ui.text(label).text_size(font_size).text_color(colors.ink);
                            });
                        },
                    ) {
                        action = Some(intent);
                    }
                }
            });
    });
    action
}

fn more_formats(ui: &mut Ui<'_>, width: f32, open: bool, colors: &Colors) -> bool {
    let label = if open {
        "收起更多格式"
    } else {
        "更多格式新建"
    };
    button(
        ui,
        label,
        (width, DISCLOSURE_HEIGHT),
        colors.disclosure(open),
        false,
        |ui| {
            ui.row()
                .size(width, DISCLOSURE_HEIGHT)
                .center()
                .gap(8)
                .children(|ui| {
                    icons::Symbol::Sparkles.show(ui, 14.0, colors.accent, colors.theme);
                    ui.text(label)
                        .text_size(12)
                        .font_medium()
                        .text_color(colors.ink);
                    ui.icon(if open {
                        IconName::ChevronDown
                    } else {
                        IconName::ChevronRight
                    })
                    .size(14)
                    .text_color(colors.muted);
                });
        },
    )
}

fn history_height(items: usize, expanded: bool) -> f32 {
    if items == 0 {
        return 0.0;
    }
    12.0 + HISTORY_SUMMARY
        + if expanded {
            4.0 + HISTORY_ROW * items as f32
        } else {
            0.0
        }
}

fn history_summary(ui: &mut Ui<'_>, label: &str, open: bool, colors: &Colors) -> bool {
    ui.row().w_fill().children(|ui| {
        button(
            ui,
            label,
            (96.0, HISTORY_SUMMARY),
            colors.history(),
            false,
            |ui| {
                ui.row().size(96, HISTORY_SUMMARY).gap(5).children(|ui| {
                    ui.icon(if open {
                        IconName::ChevronDown
                    } else {
                        IconName::ChevronRight
                    })
                    .size(12)
                    .text_color(colors.secondary);
                    ui.text(label).text_size(13).text_color(colors.secondary);
                });
            },
        )
    })
}

fn recent_row(
    ui: &mut Ui<'_>,
    width: f32,
    path: &Path,
    colors: &Colors,
    disabled: bool,
    action: &mut Option<Action>,
    workspace: bool,
) {
    let title = path.file_name().map_or_else(
        || display_path(path),
        |name| name.to_string_lossy().into_owned(),
    );
    ui.key(path, |ui| {
        ui.row()
            .items_center()
            .w_fill()
            .gap(4)
            .h(HISTORY_ROW)
            .children(|ui| {
                let full_path = display_path(path);
                let row_width = width - 34.0;
                if button(
                    ui,
                    &title,
                    (row_width, HISTORY_ROW - 2.0),
                    colors.history(),
                    disabled,
                    |ui| {
                        ui.row()
                            .size(row_width, HISTORY_ROW - 2.0)
                            .px(8)
                            .gap(10)
                            .children(|ui| {
                                ui.text(&title)
                                    .font_bold()
                                    .text_size(13)
                                    .text_color(colors.ink)
                                    .w((row_width * 0.4).min(184.0))
                                    .truncate();
                                ui.text(&full_path)
                                    .w_fill()
                                    .truncate()
                                    .text_size(11)
                                    .text_color(colors.muted);
                                ui.icon(IconName::ChevronRight)
                                    .size(14)
                                    .text_color(colors.secondary);
                            });
                    },
                ) {
                    *action = Some(if workspace {
                        Action::Resume(path.to_path_buf())
                    } else {
                        Action::Recent(path.to_path_buf())
                    });
                }
                if ui
                    .button(format!("移除 {title} 的记录"))
                    .icon(IconName::Close)
                    .icon_only()
                    .ghost()
                    .small()
                    .disabled(disabled)
                    .tooltip("移除记录")
                    .clicked()
                {
                    *action = Some(if workspace {
                        Action::ForgetWorkspace(path.to_path_buf())
                    } else {
                        Action::ForgetFile(path.to_path_buf())
                    });
                }
            });
    });
}
