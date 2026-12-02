use std::path::{Path, PathBuf};

use cpui::{IconName, Style, Ui};

use crate::{
    Palette,
    app::{
        Desktop, display_path,
        home::{MORE, NewDocument, PRIMARY},
    },
};

const FORMATS_DIALOG: &str = "new-document-more-formats";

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
        let mut action = None;
        let content_width = (width - 40.0).clamp(220.0, 840.0);
        let disabled = self.files.busy || self.home.busy();
        let pure_markdown = self.preferences.values().editor.pure_markdown;
        ui.container(
            Style::column()
                .size(width, height)
                .bg(palette.paper)
                .overflow_hidden(),
        )
        .children(|ui| {
            ui.scroll().w_fill().h(height).children(|ui| {
                ui.container(
                    Style::column()
                        .w_fill()
                        .items_center()
                        .px(18)
                        .py(26)
                        .gap(18),
                )
                .children(|ui| {
                    ui.container(Style::column().items_center().gap(8))
                        .children(|ui| {
                            ui.icon(IconName::FileText)
                                .size(42)
                                .text_color(palette.accent);
                            ui.heading("NoteBoard").text_size(26).font_semibold();
                            ui.row().gap(8).children(|ui| {
                                if ui.button("浏览功能示例").ghost().clicked() {
                                    action = Some(Action::Example);
                                }
                                if ui.button("AI 编写指南").ghost().clicked() {
                                    action = Some(Action::Guide);
                                }
                            });
                        });
                    ui.container(Style::column().w(content_width).gap(9))
                        .children(|ui| {
                            new_cards(
                                ui,
                                PRIMARY,
                                content_width,
                                pure_markdown,
                                disabled,
                                &mut action,
                            );
                            if disclosure(ui, "更多新建格式", false) {
                                new_cards(
                                    ui,
                                    MORE,
                                    content_width,
                                    pure_markdown,
                                    disabled,
                                    &mut action,
                                );
                            }
                            let card_width = (content_width - 8.0) * 0.5;
                            ui.row().w_fill().flex_wrap().gap(8).children(|ui| {
                                for (label, icon, intent) in open_actions() {
                                    if ui
                                        .button(label)
                                        .icon(icon)
                                        .outline()
                                        .w(card_width)
                                        .disabled(disabled)
                                        .clicked()
                                    {
                                        action = Some(intent);
                                    }
                                }
                            });
                            self.home_recents(ui, content_width, disabled, &mut action);
                        });
                });
            });
        });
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
        ui.dialog(FORMATS_DIALOG)
            .title("更多新建格式")
            .children(|ui| {
                new_cards(
                    ui,
                    MORE,
                    382.0,
                    pure_markdown,
                    self.files.busy || self.home.busy(),
                    &mut action,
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
            Action::OpenFiles => self.prompt_files(ui),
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

    fn home_recents(
        &self,
        ui: &mut Ui<'_>,
        width: f32,
        disabled: bool,
        action: &mut Option<Action>,
    ) {
        if self.preferences.values().file.restore_session
            && !self.home.workspaces.is_empty()
            && disclosure(ui, "继续工作区", false)
        {
            for root in self
                .home
                .workspaces
                .iter()
                .filter_map(|item| item.root.as_deref())
            {
                recent_row(ui, width, root, IconName::Folder, disabled, action, true);
            }
        }
        if !self.navigation.recent.is_empty() && disclosure(ui, "最近文件", true) {
            for path in &self.navigation.recent {
                recent_row(ui, width, path, IconName::FileText, disabled, action, false);
            }
        }
    }
}

fn disclosure(ui: &mut Ui<'_>, label: &'static str, default_open: bool) -> bool {
    let key = ("home-disclosure", label);
    let open = ui.local(key, || default_open);
    let icon = if open {
        IconName::ChevronDown
    } else {
        IconName::ChevronRight
    };
    if ui.button(label).icon(icon).small().ghost().clicked() {
        ui.local_mut(key, || default_open, |state| *state = !open);
        !open
    } else {
        open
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

fn new_cards(
    ui: &mut Ui<'_>,
    entries: &[NewDocument],
    width: f32,
    pure_markdown: bool,
    disabled: bool,
    action: &mut Option<Action>,
) {
    let columns = if width >= 610.0 {
        3.0
    } else if width >= 400.0 {
        2.0
    } else {
        1.0
    };
    let card_width = (width - (columns - 1.0) * 8.0) / columns;
    ui.row().w_fill().flex_wrap().gap(8).children(|ui| {
        for &entry in entries.iter().filter(|item| item.visible(pure_markdown)) {
            if ui
                .button(entry.label())
                .icon(entry.icon)
                .outline()
                .w(card_width)
                .disabled(disabled)
                .clicked()
            {
                *action = Some(Action::New(entry));
            }
        }
    });
}

fn recent_row(
    ui: &mut Ui<'_>,
    width: f32,
    path: &Path,
    icon: IconName,
    disabled: bool,
    action: &mut Option<Action>,
    workspace: bool,
) {
    let title = path.file_name().map_or_else(
        || display_path(path),
        |name| name.to_string_lossy().into_owned(),
    );
    ui.key(path, |ui| {
        ui.row().items_center().w_fill().gap(4).children(|ui| {
            let full_path = display_path(path);
            if ui
                .button(&title)
                .icon(icon)
                .ghost()
                .small()
                .disabled(disabled)
                .tooltip(&full_path)
                .clicked()
            {
                *action = Some(if workspace {
                    Action::Resume(path.to_path_buf())
                } else {
                    Action::Recent(path.to_path_buf())
                });
            }
            if width > 460.0 {
                ui.text(&full_path)
                    .truncate()
                    .w_fill()
                    .text_size(12)
                    .muted();
            } else {
                ui.spacer();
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
