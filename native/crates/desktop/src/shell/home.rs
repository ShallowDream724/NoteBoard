mod cards;
mod icons;

use cpui::{Align, IconName, Style, Ui};
use std::path::{Path, PathBuf};

use crate::{
    Palette,
    app::{
        Desktop, display_path,
        home::{MORE, NewDocument, PRIMARY},
    },
};

use cards::{Colors, activated, button, formats, tool};
use icons::Symbol;

const FORMATS_DIALOG: &str = "new-document-more-formats";
const PATH_DIALOG: &str = "open-local-path";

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
        let workspaces = self.preferences.values().file.restore_session
            && self.home.workspaces.iter().any(|root| root.root.is_some());
        let mut toggles = [false; 3];
        let page_width = (width - if width < 620. { 32. } else { 72. }).clamp(144., 872.);
        let wide = page_width >= 660.;
        let gap = (page_width * 0.064).clamp(32., 60.);
        let rail = if wide {
            (page_width * 0.294).max(224.)
        } else {
            page_width
        };
        let main = if wide {
            page_width - rail - gap
        } else {
            page_width
        };
        // Keep the first action anchored when a history or format group expands.
        let inset = if wide {
            ((height - 570.) * 0.31).clamp(24., 112.)
        } else {
            18.
        };
        ui.scroll()
            .size(width, height)
            .bg(colors.paper)
            .children(|ui| {
                ui.column()
                    .w(width)
                    .items_center()
                    .pt(inset)
                    .pb(28.)
                    .children(|ui| {
                        ui.column().w(page_width).children(|ui| {
                            action = self.welcome_header(ui, page_width, disabled, &colors);
                            ui.column().h(if wide { 24 } else { 14 });
                            separator(ui, &colors);
                            ui.column().h(if wide { 22 } else { 12 });
                            let columns = if wide {
                                Style::row().items_start().gap(gap)
                            } else {
                                Style::column().gap(18)
                            };
                            ui.container(columns.w(page_width)).children(|ui| {
                                ui.column().w(rail).children(|ui| {
                                    ui.row().h(34).px(9).w_fill().children(|ui| {
                                        title(ui, "新建", &colors);
                                    });
                                    action = formats(
                                        ui,
                                        PRIMARY,
                                        rail,
                                        wide,
                                        disabled,
                                        pure_markdown,
                                        &colors,
                                    )
                                    .or(action.take());
                                    ui.column().h(2);
                                    toggles[0] = more_formats(ui, rail, more, &colors);
                                    if more {
                                        action = formats(
                                            ui,
                                            MORE,
                                            rail,
                                            wide,
                                            disabled,
                                            pure_markdown,
                                            &colors,
                                        )
                                        .or(action.take());
                                    }
                                    ui.column().h(12);
                                    separator(ui, &colors);
                                    ui.column().h(12);
                                    let tools = if wide || rail < 326. {
                                        Style::column().gap(2)
                                    } else {
                                        Style::row().gap(2)
                                    };
                                    let item = if wide || rail < 326. {
                                        rail
                                    } else {
                                        (rail - 4.) / 3.
                                    };
                                    ui.container(tools.w_fill()).children(|ui| {
                                        if tool(
                                            ui,
                                            Symbol::Compare,
                                            "文本对比",
                                            "文本对比",
                                            item,
                                            disabled,
                                            &colors,
                                        ) {
                                            action = Some(Action::CompareText);
                                        }
                                        if tool(
                                            ui,
                                            Symbol::Example,
                                            "浏览功能示例",
                                            "功能示例",
                                            item,
                                            disabled,
                                            &colors,
                                        ) {
                                            action = Some(Action::Example);
                                        }
                                        if tool(
                                            ui,
                                            Symbol::Sparkles,
                                            "AI 编写指南",
                                            "AI 编写指南",
                                            item,
                                            false,
                                            &colors,
                                        ) {
                                            action = Some(Action::Guide);
                                        }
                                    });
                                });
                                ui.column().w(main).children(|ui| {
                                    if workspaces {
                                        toggles[1] =
                                            history_summary(ui, "继续工作区", resume, &colors);
                                        if resume {
                                            for root in self
                                                .home
                                                .workspaces
                                                .iter()
                                                .filter_map(|item| item.root.as_deref())
                                            {
                                                recent_row(
                                                    ui,
                                                    main,
                                                    root,
                                                    &colors,
                                                    disabled,
                                                    &mut action,
                                                    true,
                                                );
                                            }
                                        }
                                        ui.column().h(12);
                                    }
                                    ui.row().w_fill().flex_wrap().items_center().children(|ui| {
                                        if self.navigation.recent.is_empty() {
                                            ui.row()
                                                .h(34)
                                                .px(9)
                                                .children(|ui| title(ui, "最近文件", &colors));
                                        } else {
                                            toggles[2] =
                                                history_summary(ui, "最近文件", recent, &colors);
                                        }
                                        ui.column().w_fill();
                                        if tool(
                                            ui,
                                            Symbol::Star,
                                            "打开收藏夹",
                                            "收藏夹",
                                            83.,
                                            disabled,
                                            &colors,
                                        ) {
                                            action = Some(Action::Favorites);
                                        }
                                        if tool(
                                            ui,
                                            Symbol::Archive,
                                            "打开暂存区",
                                            "暂存区",
                                            83.,
                                            disabled,
                                            &colors,
                                        ) {
                                            action = Some(Action::Staging);
                                        }
                                    });
                                    ui.column().h(6);
                                    if self.navigation.recent.is_empty() {
                                        empty_history(ui, main, wide, &colors);
                                    } else if recent {
                                        for path in &self.navigation.recent {
                                            recent_row(
                                                ui,
                                                main,
                                                path,
                                                &colors,
                                                disabled,
                                                &mut action,
                                                false,
                                            );
                                        }
                                    }
                                });
                            });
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
                action = formats(
                    ui,
                    MORE,
                    width,
                    false,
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

impl Desktop {
    fn welcome_header(
        &self,
        ui: &mut Ui<'_>,
        width: f32,
        disabled: bool,
        colors: &Colors,
    ) -> Option<Action> {
        let mut action = None;
        let header = if width >= 438. {
            Style::row().items_center()
        } else {
            Style::column().gap(14)
        };
        ui.container(header.w_fill()).children(|ui| {
            ui.row().h(48).items_center().gap(10).children(|ui| {
                ui.image(crate::file_icons::logo())
                    .size(44, 44)
                    .alt("NoteBoard");
                ui.heading("NoteBoard")
                    .text_size(24)
                    .font_semibold()
                    .text_color(colors.heading);
            });
            if width >= 438. {
                ui.column().w_fill();
            }
            ui.row().gap(10).flex_wrap().children(|ui| {
                for (text, label, id, icon, next) in [
                    (
                        "打开文件",
                        "打开文件或文件夹",
                        "file.open",
                        IconName::FileText,
                        Action::OpenFiles,
                    ),
                    (
                        "打开文件夹",
                        "打开文件夹",
                        "file.openFolder",
                        IconName::FolderOpen,
                        Action::OpenFolder,
                    ),
                ] {
                    let shortcut = self.preferences.bindings().first(id);
                    let tooltip =
                        shortcut.map_or_else(|| label.to_owned(), |key| format!("{label}   {key}"));
                    let button = ui
                        .button(text)
                        .icon(icon)
                        .aria_label(label)
                        .disabled(disabled)
                        .metrics(35., 14., 7., 13., 16.)
                        .tooltip(tooltip);
                    let button = if matches!(next, Action::OpenFiles) {
                        button.primary()
                    } else {
                        button.outline()
                    };
                    if button.clicked() {
                        action = Some(next);
                    }
                }
            });
        });
        action
    }
}

fn separator(ui: &mut Ui<'_>, colors: &Colors) {
    ui.row().w_fill().h(1).bg(colors.border);
}

fn title(ui: &mut Ui<'_>, label: &str, colors: &Colors) {
    ui.text(label)
        .text_size(15)
        .font_semibold()
        .text_color(colors.heading);
}

fn more_formats(ui: &mut Ui<'_>, width: f32, open: bool, colors: &Colors) -> bool {
    let label = if open {
        "收起更多格式"
    } else {
        "更多格式新建"
    };
    let hit = button(ui, label, (width, 36.), colors, false, |ui| {
        ui.row()
            .size(width, 36.)
            .px(10)
            .gap(10)
            .items_center()
            .children(|ui| {
                ui.icon(IconName::Plus)
                    .size(17)
                    .text_color(colors.secondary);
                ui.text("更多格式").text_size(13).text_color(colors.ink);
                ui.column().w_fill();
                super::disclosure::indicator(ui, open, 14., colors.secondary);
            });
    });
    activated(ui, &hit)
}

fn history_summary(ui: &mut Ui<'_>, label: &str, open: bool, colors: &Colors) -> bool {
    let hit = button(ui, label, (104., 34.), colors, false, |ui| {
        ui.row()
            .size(104., 34.)
            .px(9)
            .gap(7)
            .items_center()
            .children(|ui| {
                title(ui, label, colors);
                super::disclosure::indicator(ui, open, 14., colors.secondary);
            });
    });
    activated(ui, &hit)
}

fn empty_history(ui: &mut Ui<'_>, width: f32, wide: bool, colors: &Colors) {
    let height = if wide { 286. } else { 146. };
    // The whole page accepts dropped paths; this is a hint, not a second drop target.
    ui.column()
        .size(width, height)
        .center()
        .gap(8)
        .rounded(12)
        .bg(colors.paper.mix(colors.hover, 0.45))
        .children(|ui| {
            ui.icon(IconName::FolderOpen)
                .size(32)
                .text_color(colors.accent);
            ui.column().h(3);
            ui.text("拖入文件或文件夹")
                .text_size(14)
                .font_medium()
                .text_color(colors.ink);
            ui.text("最近打开的文件会显示在这里")
                .text_size(12)
                .text_color(colors.secondary)
                .w_fill()
                .text_align(Align::Center);
        });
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
    let title = path
        .file_name()
        .map_or_else(|| display_path(path), |n| n.to_string_lossy().into_owned());
    let directory = path.parent().map(display_path).unwrap_or_default();
    let full_path = display_path(path);
    ui.key((workspace, path), |ui| {
        let h = 50.;
        ui.row()
            .size(width, h)
            .gap(4)
            .items_center()
            .children(|ui| {
                let slot = (width - 30.).max(1.);
                let hit = button(ui, &title, (slot, h), colors, disabled, |ui| {
                    ui.row()
                        .size(slot, h)
                        .items_center()
                        .px(10)
                        .gap(12)
                        .children(|ui| {
                            ui.image(crate::file_icons::bitmap(
                                &title,
                                workspace,
                                false,
                                colors.dark,
                            ))
                            .size(21, 21);
                            ui.column().w_fill().min_w(0).gap(2).children(|ui| {
                                ui.text(&title)
                                    .text_size(13)
                                    .font_medium()
                                    .text_color(colors.ink)
                                    .w_fill()
                                    .truncate();
                                ui.text(&directory)
                                    .text_size(11.5)
                                    .text_color(colors.secondary)
                                    .w_fill()
                                    .truncate();
                            });
                        });
                });
                ui.tooltip(&hit, &full_path);
                if !disabled && activated(ui, &hit) {
                    *action = Some(if workspace {
                        Action::Resume(path.to_path_buf())
                    } else {
                        Action::Recent(path.to_path_buf())
                    });
                }
                let faint = if hit.hovered() || hit.focused() {
                    colors.secondary
                } else {
                    colors.secondary.alpha(0.)
                };
                if ui
                    .button(format!("移除 {title} 的记录"))
                    .icon(IconName::Close)
                    .icon_only()
                    .ghost()
                    .metrics(26., 0., 6., 12., 13.)
                    .disabled(disabled)
                    .colors(
                        colors.paper.alpha(0.),
                        colors.hover,
                        colors.active,
                        faint,
                        colors.ink,
                    )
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
