use crate::{
    Palette,
    app::{CLOSE_DIALOG, CloseTarget, Desktop, RenameInput, display_path},
    app::file_drop::{Explorer as DropExplorer, Layout as DropLayout, Row as DropRow},
    format::{FileFormat, FileKind},
    session::View,
    tab::{Tab, TabId},
    tree::TreeRow,
};
use cpui::{
    App, CursorIcon, Font, FontKind, IconName, Key, Rect, Response, Shortcut, Sizing, Style, Ui, Window,
};

mod editor;
mod explorer_scroll;
mod home;
mod navigation;
mod source_format;
mod source_status;
#[cfg(test)]
mod shortcut_tests;
pub(crate) mod text_stats;
#[cfg(windows)]
mod window_chrome;

#[cfg(test)]
#[path = "desktop_tests.rs"]
mod tests;
#[cfg(test)]
use crate::palette::ThemeName;
use std::path::{Path, PathBuf};

const HEADER: f32 = 36.0;
const FOOTER: f32 = 25.0;
const TREE_HEADER: f32 = 30.0;
const TREE_ROOT: f32 = 24.0;
const LINE_DIALOG: &str = "line-number";
const RENAME_DIALOG: &str = "rename-workspace-file";

enum Command {
    OpenFiles,
    OpenFolder,
    NewWindow,
    Separate(TabId),
    OpenReference(TabId),
    New(FileKind),
    Save,
    SaveAs,
    Close,
    Quit,
    Find,
    Replace,
    Home,
    OpenExternal,
    Settings,
    ToggleSidebar,
    ToggleView,
    QuickAccess(crate::navigation::Mode),
    History(bool),
    FileHistory(bool),
    #[cfg(windows)]
    Export(crate::app::export::ExportIntent),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum EmbeddedKind {
    Html,
    #[cfg(windows)]
    Specialty,
}

struct EmbeddedPane {
    id: TabId,
    kind: EmbeddedKind,
    rect: Rect,
}

enum TreeAction {
    Open(PathBuf),
    Expand(PathBuf),
    Browse,
    Refresh,
    Locate,
    Create(bool),
    Select(PathBuf),
    Rename(PathBuf),
    Move(PathBuf),
    Clipboard(PathBuf, bool),
    Paste(PathBuf),
    History(bool),
}

impl App for Desktop {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        self.begin_frame(ui);
        self.preferences.update_frame(ui);
        let show_hidden = self.preferences.values().file.show_hidden_files;
        if self.tree.show_hidden != show_hidden {
            self.tree.show_hidden = show_hidden;
            self.tree.reload(&[], &[]);
            self.refresh_tree(ui);
        }
        self.source_data_results(ui);
        self.navigation_frame();
        self.theme = self.preferences.sync_theme(ui, self.theme);

        #[cfg(windows)]
        if let Some(action) = self.html.take_action() {
            use noteboard_web_surface::PreviewAction;
            match action {
                PreviewAction::ShowSource => self.set_view(View::Source),
                PreviewAction::CloseTab => {
                    if let Some(id) = self.active {
                        self.request_close(CloseTarget::Tab(id), ui);
                    }
                }
                PreviewAction::PreviousTab => self.activate_next(true, ui),
                PreviewAction::NextTab => self.activate_next(false, ui),
                PreviewAction::QuickOpen => {
                    self.start_quick_access(crate::navigation::Mode::Files, ui)
                }
                PreviewAction::CommandPalette => {
                    self.start_quick_access(crate::navigation::Mode::Commands, ui)
                }
            }
        }

        let palette = self.theme.palette();
        let (width, height) = ui.window_size();
        #[cfg(windows)]
        let presentation = {
            if let Some(reverse) = self.specialties.take_presentation_tab_switch(self.active) {
                self.activate_next(reverse, ui);
            }
            let active = self.active.filter(|_| !self.quitting && self.pending_close.is_none());
            self.specialties.sync_presentation(active, ui)
        };
        let body_height = (height - HEADER - FOOTER - 1.0).max(1.0);
        let mut drop_layout = DropLayout {
            titlebar: Some(Rect::new(0.0, 0.0, width, HEADER)),
            ..Default::default()
        };
        let mut editor_rect = Rect::new(0.0, HEADER, self.drop_editor_width(width), body_height);
        let mut embedded = None;
        let mut menu_open = false;
        ui.container(
            Style::column()
                .size(width, height)
                .bg(palette.paper)
                .overflow_hidden(),
        )
        .children(|ui| {
            self.files.focused = false;
            #[cfg(windows)]
            if let Some(id) = presentation {
                if let Some(chrome) = crate::platform::window_handle()
                    .and_then(window_chrome::WindowChrome::attach)
                {
                    chrome.set_drag_region(None);
                }
                embedded = Some(EmbeddedPane {
                    id,
                    kind: EmbeddedKind::Specialty,
                    rect: Rect::new(0.0, 0.0, width, height),
                });
                return;
            }
            menu_open = self.header(ui, width, palette);
            if self.sidebar_hidden {
                embedded = self.workspace_editor(ui, width, body_height, palette, &mut menu_open);
            } else {
                let mut split = self.sidebar_width;
                let mut tree_action = None;
                let max_sidebar = (width - 420.0).clamp(168.0, 420.0);
                let side_width = split.clamp(168.0, max_sidebar);
                let main_width = (width - side_width - 5.0).max(1.0);
                editor_rect = Rect::new(side_width + 5.0, HEADER, self.drop_editor_width(main_width), body_height);
                ui.container(
                    Style::column()
                        .size(width, body_height)
                        .min_h(body_height)
                        .overflow_hidden(),
                )
                .children(|ui| {
                    ui.resizable(&mut split)
                        .min(168)
                        .max(max_sidebar)
                        .first(|ui| {
                            let (action, focused, covered) =
                                self.sidebar(ui, side_width, body_height, palette, &mut drop_layout);
                            tree_action = action;
                            self.files.focused = focused;
                            menu_open |= covered;
                        })
                        .second(|ui| {
                            embedded = self.workspace_editor(
                                ui,
                                main_width,
                                body_height,
                                palette,
                                &mut menu_open,
                            );
                        });
                });
                if split != self.sidebar_width {
                    ui.request_repaint();
                }
                self.sidebar_width = split;
                if let Some(action) = tree_action {
                    match action {
                        TreeAction::Open(path) => {
                            self.select_file(path.clone());
                            self.open_file(&path, ui);
                            self.focus_editor = false;
                        }
                        TreeAction::Expand(path) => {
                            self.select_file(path.clone());
                            self.toggle_folder(path, ui);
                        }
                        TreeAction::Browse => self.prompt_folder(ui),
                        TreeAction::Refresh => self.refresh_tree(ui),
                        TreeAction::Locate => self.locate_active_file(ui),
                        TreeAction::Create(folder) => self.start_create_entry(folder),
                        TreeAction::Select(path) => self.select_file(path),
                        TreeAction::Rename(path) => self.start_rename(path),
                        TreeAction::Move(path) => self.prompt_move(path, ui),
                        TreeAction::Clipboard(path, cut) => self.file_clipboard(path, cut),
                        TreeAction::Paste(path) => self.paste_files(Some(&path), ui),
                        TreeAction::History(redo) => self.file_history(redo, ui),
                    }
                }
            }
            ui.separator();
            menu_open |= self.footer(ui, width, palette);
        });

        self.observe_editor_history(ui);
        self.preferences.ui(ui, self.theme);
        if !self.files.busy
            && self.saving.is_empty()
            && self.save_dialog.is_none()
            && self.pending_close.is_none()
            && self.preferences.take_update_close_request()
        {
            self.begin_update_close(ui);
        }
        let update_wait = self.update_wait_dialog(ui);
        let closing = self.linked_dialog(ui)
            || self.close_dialog(ui)
            || self.line_dialog(ui)
            || self.rename_dialog(ui)
            || self.home_dialog(ui)
            || self.source_status_dialogs(ui)
            || self.preferences.is_open(ui)
            || self.quick_access_dialog(ui)
            || update_wait;
        let rich_dialog = self.active_tab().filter(|tab| tab.view == View::Note)
            .and_then(Tab::ready).and_then(|loaded| loaded.note.as_ref())
            .is_some_and(|note| note.view.dialog_open(ui));
        match self.active_tab() {
            None => drop_layout.home = Some(editor_rect),
            Some(tab) if tab.view == View::Note && tab.ready().is_some() && !tab.parked => {
                drop_layout.note = Some((tab.id, editor_rect));
            }
            _ => {}
        }
        drop_layout.blocked = closing || menu_open || rich_dialog || self.quitting
            || self.save_dialog.is_some() || self.move_dialog_open() || self.home.busy();
        #[cfg(windows)]
        if presentation.is_some() {
            drop_layout.blocked = true;
        }
        self.route_file_drops(ui, drop_layout);
        if !closing && rich_dialog
            && self.active_tab().is_some_and(Tab::pending_annotation)
            && self.preferences.shortcut(ui, "tab.close")
            && let Some(id) = self.active
        {
            self.request_close(CloseTarget::Tab(id), ui);
        } else if !closing && !menu_open && !rich_dialog {
            self.shortcuts(ui);
        }
        if let Err(error) = self.recovery.observe(&self.tabs, ui) {
            self.report(format!("无法暂存未保存的修改：{error}"), true);
        }
        if !closing {
            self.autosave(ui);
        }

        #[cfg(windows)]
        {
            let embedded = embedded.filter(|pane| Some(pane.id) == self.active);
            let visible = !closing
                && !menu_open
                && self.save_dialog.is_none()
                && !self.move_dialog_open()
                && !self.quitting;
            self.present_html(
                ui,
                embedded
                    .as_ref()
                    .filter(|pane| pane.kind == EmbeddedKind::Html)
                    .map(|pane| pane.rect),
                visible,
            );
            self.present_specialty(
                ui,
                embedded.filter(|pane| pane.kind == EmbeddedKind::Specialty),
                visible,
            );
        }
        #[cfg(not(windows))]
        let _ = embedded.map(|pane| (pane.id, pane.kind, pane.rect));

        if self.quitting && self.confirm_window_exit(ui) {
            if self.finish_window_close() {
                ui.close_window();
            } else {
                self.quitting = false;
                self.recovery.reset_retention();
                ui.request_repaint();
            }
        }
    }

    fn close_requested(&mut self, _: Window) -> bool {
        if self.cancel_on_system_close() {
            return false;
        }
        if !self.review_close_request(CloseTarget::Window) {
            return false;
        }
        #[cfg(windows)]
        if self.specialties.any() {
            self.specialties.closing_window = true;
            return false;
        }
        if self.managed_window() {
            self.quitting = true;
            false
        } else {
            self.finish_window_close()
        }
    }
}

impl Desktop {
    fn command(&mut self, command: Command, ui: &mut Ui<'_>) {
        match command {
            Command::OpenFiles => self.prompt_open_path(ui),
            Command::OpenFolder => self.prompt_folder(ui),
            Command::NewWindow => self.open_window(),
            Command::Separate(id) => self.separate_tab(id),
            Command::OpenReference(id) => self.open_reference(id, ui),
            Command::New(kind) => self.new_tab(kind, ui),
            Command::Quit => self.request_close(CloseTarget::Window, ui),
            Command::Find => self.open_search(false),
            Command::Replace => self.open_search(true),
            Command::Home => self.show_home(),
            Command::Settings => self.preferences.open(ui),
            Command::QuickAccess(mode) => self.start_quick_access(mode, ui),
            Command::ToggleSidebar => self.sidebar_hidden = !self.sidebar_hidden,
            Command::ToggleView => {
                self.toggle_view();
                ui.request_repaint();
            }
            Command::OpenExternal => {
                if let Some((path, _, _)) = self.external_action()
                    && let Err(error) = crate::platform::open_external(path)
                {
                    self.report(error, true);
                }
            }
            Command::History(redo) => self.history(redo, ui),
            Command::FileHistory(redo) => self.file_history(redo, ui),
            #[cfg(windows)]
            Command::Export(intent) => self.export_document(intent, ui),
            Command::Save | Command::SaveAs | Command::Close => {
                if let Some(id) = self.active {
                    match command {
                        Command::Save => {
                            self.save(id, None, ui);
                        }
                        Command::SaveAs => {
                            self.prompt_save_as(id, ui);
                        }
                        Command::Close => self.request_close(CloseTarget::Tab(id), ui),
                        _ => {}
                    }
                }
            }
        }
    }

    fn header(&mut self, ui: &mut Ui<'_>, width: f32, palette: Palette) -> bool {
        let mut command = None;
        let mut menu_open = false;
        #[cfg(windows)]
        let chrome = crate::platform::window_handle()
            .and_then(window_chrome::WindowChrome::attach);
        #[cfg(windows)]
        let caption_width = chrome.map_or(0.0, |_| window_chrome::CONTROLS_WIDTH);
        #[cfg(not(windows))]
        let caption_width = 0.0;
        ui.container(
            Style::row()
                .items_center()
                .size(width, HEADER)
                .px(6)
                .gap(3)
                .bg(palette.titlebar),
        )
        .children(|ui| {
            if ui
                .button("切换文件树")
                .icon(if self.sidebar_hidden {
                    IconName::SidebarCollapsed
                } else {
                    IconName::Sidebar
                })
                .icon_only()
                .ghost()
                .small()
                .w(29.0)
                .tooltip("切换文件树  Ctrl+Shift+B")
                .clicked()
            {
                self.sidebar_hidden = !self.sidebar_hidden;
            }
            if ui
                .button("回到主界面")
                .icon(IconName::Home)
                .icon_only()
                .ghost()
                .small()
                .w(29.0)
                .tooltip("回到主界面")
                .clicked()
            {
                self.show_home();
            }
            let can_save = self.active_tab().is_some_and(|tab| {
                !tab.parked && tab.ready().is_some() && !self.saving.contains(&tab.id)
            }) && !self.files.busy;
            if ui
                .button("保存")
                .icon(IconName::Save)
                .icon_only()
                .ghost()
                .small()
                .w(29.0)
                .disabled(!can_save)
                .tooltip("保存")
                .clicked()
            {
                command = Some(Command::Save);
            }
            let mut extra_width = 0.0;
            #[cfg(windows)]
            if self.specialties.closing_window {
                extra_width = 66.0;
            }
            let external = self.external_action().map(|(_, html, dirty)| (html, dirty));
            let extra_tools = if external.is_some() { 64.0 } else { 32.0 };
            menu_open |= self.tab_strip(
                ui,
                (width - 184.0 - extra_width - extra_tools - caption_width).max(120.0),
                palette,
            );
            let (_, drag) = ui
                .container(Style::row().fill())
                .children_with_response(|_| ());
            #[cfg(windows)]
            if let Some(chrome) = chrome {
                chrome.set_drag_region(Some(drag.rect()));
            }
            #[cfg(not(windows))]
            let _ = drag;
            #[cfg(windows)]
            if self.specialties.closing_window
                && ui.button("取消退出").ghost().small().w(62.0).clicked()
            {
                self.specialties.closing_window = false;
                self.specialties.waiting_for = None;
                self.preferences.cancel_update_close();
            }
            if let Some((html, dirty)) = external {
                let label = if html {
                    "在浏览器中打开"
                } else {
                    "用系统默认应用打开"
                };
                let tooltip = if dirty {
                    format!("{label}（打开磁盘上的版本）")
                } else {
                    label.to_owned()
                };
                if ui
                    .button(label)
                    .icon(if html {
                        IconName::Globe
                    } else {
                        IconName::ExternalLink
                    })
                    .icon_only()
                    .ghost()
                    .small()
                    .w(29.0)
                    .tooltip(tooltip)
                    .clicked()
                {
                    command = Some(Command::OpenExternal);
                }
            }
            if ui
                .button("快速打开文件")
                .icon(IconName::Search)
                .icon_only()
                .ghost()
                .small()
                .w(29.0)
                .tooltip("快速打开文件  Ctrl+Alt+P")
                .clicked()
            {
                command = Some(Command::QuickAccess(crate::navigation::Mode::Files));
            }
            let more = ui
                .button("更多操作")
                .icon(IconName::More)
                .icon_only()
                .ghost()
                .small()
                .w(29.0)
                .tooltip("更多操作")
                .response();
            menu_open |= ui
                .dropdown_menu(&more)
                .align(cpui::Align::End)
                .children(|ui| {
                    for (label, item, enabled) in [
                        (
                            "命令面板…",
                            Command::QuickAccess(crate::navigation::Mode::Commands),
                            true,
                        ),
                        ("打开文件…", Command::OpenFiles, !self.files.busy),
                        ("打开文件夹…", Command::OpenFolder, !self.files.busy),
                        ("另存为…", Command::SaveAs, can_save),
                        ("查找…    Ctrl+F", Command::Find, can_save),
                        ("关闭标签    Ctrl+W", Command::Close, self.active.is_some()),
                    ] {
                        if ui.menu_item(label).disabled(!enabled).clicked() {
                            command = Some(item);
                        }
                    }
                    let new_window = ui.menu_item("新建窗口").disabled(!self.managed_window());
                    let new_window = if let Some(binding) = self.preferences.bindings().first("window.new") {
                        new_window.shortcut(binding)
                    } else {
                        new_window
                    };
                    if new_window.clicked() {
                        command = Some(Command::NewWindow);
                    }
                    if let Some(id) = self.active
                        && ui.menu_item("在独立新窗口中打开")
                            .disabled(!self.can_separate(id))
                            .clicked()
                    {
                        command = Some(Command::Separate(id));
                    }
                    if let Some(tab) = self.active_tab().filter(|tab| crate::reference::ReferencePane::supports(tab))
                        && ui.menu_item("在右侧打开").clicked()
                    {
                        command = Some(Command::OpenReference(tab.id));
                    }
                    #[cfg(windows)]
                    for (label, id, intent) in [
                        ("导出文档…", "file.export", crate::app::export::ExportIntent::Document),
                        ("打印预览…", "file.print", crate::app::export::ExportIntent::Print),
                    ] {
                        let label = self.preferences.bindings().first(id)
                            .map_or_else(|| label.to_owned(), |binding| format!("{label}    {binding}"));
                        if ui.menu_item(&label).disabled(!self.can_export_document()).clicked() {
                            command = Some(Command::Export(intent));
                        }
                    }
                    ui.menu_separator();
                    for (label, redo) in [("撤销    Ctrl+Z", false), ("重做    Ctrl+Y", true)] {
                        if ui.menu_item(label).disabled(self.files.busy).clicked() {
                            command = Some(Command::History(redo));
                        }
                    }
                    for (label, redo) in [("撤销文件操作", false), ("重做文件操作", true)]
                    {
                        if ui
                            .menu_item(label)
                            .disabled(self.files.busy || !self.has_file_history(redo))
                            .clicked()
                        {
                            command = Some(Command::FileHistory(redo));
                        }
                    }
                    ui.menu_separator();
                    self.source_data_menu(ui);
                    if ui.menu_item("退出    Ctrl+Q").clicked() {
                        command = Some(Command::Quit);
                    }
                })
                .is_some();
            if ui
                .button("设置")
                .icon(IconName::Settings)
                .icon_only()
                .ghost()
                .small()
                .w(29.0)
                .tooltip("设置")
                .clicked()
            {
                self.preferences.open(ui);
            }
            #[cfg(windows)]
            if chrome.is_some_and(|chrome| chrome.controls(ui)) {
                command = Some(Command::Quit);
            }
        });
        if let Some(command) = command {
            self.command(command, ui);
        }
        menu_open
    }

    fn sidebar(
        &mut self,
        ui: &mut Ui<'_>,
        width: f32,
        height: f32,
        palette: Palette,
        drop_layout: &mut DropLayout,
    ) -> (Option<TreeAction>, bool, bool) {
        let mut action = None;
        let mut focused = false;
        let mut menu_open = false;
        let typography = &self.preferences.values().typography;
        let row_height = typography.explorer_line_height.clamp(18, 42) as f32;
        let row_font = Font::new(
            FontKind::Custom(1),
            typography.explorer_font_size.clamp(10, 22) as f32,
        );
        let drop_hover = self.drops.folder_hover();
        let suppress_click = self.drops.dragging(ui.pointer());
        ui.container(
            Style::column()
                .size(width, height)
                .bg(palette.sidebar)
                .overflow_hidden(),
        )
        .children(|ui| {
            let has_root = self.tree.root.is_some();
            let has_file = self.active_tab().and_then(|tab| tab.path.as_ref()).is_some();
            ui.container(
                Style::row().items_center().size(width, TREE_HEADER - 1.0).px(7).gap(2),
            ).children(|ui| {
                    ui.text(if width >= 205.0 { "资源管理器" } else { "文件" })
                        .font_semibold()
                        .text_size(13)
                        .text_color(palette.tree_ink);
                    ui.spacer();
                    for (label, icon, item, enabled) in [
                        ("定位当前打开的文件与目录", IconName::Locate, TreeAction::Locate, has_file),
                        ("新建文件", IconName::FilePlus, TreeAction::Create(false), has_root),
                        ("新建文件夹", IconName::FolderPlus, TreeAction::Create(true), has_root),
                        ("刷新目录", IconName::Refresh, TreeAction::Refresh, has_root),
                        ("打开文件夹", IconName::FolderOpen, TreeAction::Browse, true),
                    ] {
                        if ui.button(label)
                            .icon(icon)
                            .icon_only()
                            .small()
                            .ghost()
                            .w(22)
                            .disabled(!enabled || self.files.busy)
                            .tooltip(label)
                            .clicked()
                        {
                            action = Some(item);
                        }
                    }
                });
            ui.separator();
            if let Some(root) = &self.tree.root {
                let root = root.clone();
                let list_y = HEADER + TREE_HEADER + TREE_ROOT;
                let list_height = (height - TREE_HEADER - TREE_ROOT).max(1.0);
                let scrolls = self.tree.rows.len() as f32 * row_height > list_height;
                let mut explorer = DropExplorer {
                    root: root.clone(),
                    rect: Rect::new(0.0, HEADER + TREE_HEADER, width, (height - TREE_HEADER).max(0.0)),
                    rows: Vec::new(),
                    scrollbar: scrolls.then(|| Rect::new(width - 8.0, list_y, 8.0, list_height)),
                };
                let mut start_move = None;
                let name = root.file_name().map_or_else(
                    || display_path(&root),
                    |name| name.to_string_lossy().into_owned(),
                );
                let selected_root = self.files.selected.as_ref() == Some(&root);
                let drop_root = drop_hover.as_ref() == Some(&root);
                let response = ui.canvas(width, TREE_ROOT - 1.0)
                    .focusable()
                    .keys(&[Key::Enter, Key::Space])
                    .aria_role(cpui::accesskit::Role::Button)
                    .aria_label(&name)
                    .paint(|painter| {
                        if drop_root || selected_root || painter.response().hovered() {
                            let color = if drop_root { palette.accent.alpha(0.18) } else if selected_root { palette.tree_selected } else { palette.tree_hover };
                            painter.rounded(Rect::new(0.0, 0.0, width, TREE_ROOT - 1.0), 0.0, color);
                        }
                        painter.icon(IconName::FolderOpen, Rect::new(7.0, 5.0, 13.0, 13.0), folder_color(palette));
                        let font = Font::ui(12.0);
                        tree_label(painter, font, (25.0, 4.0), width - 32.0, &name, palette.tree_ink);
                    });
                if response.hovered() {
                    ui.set_cursor(CursorIcon::Pointer);
                    ui.tooltip(&response, display_path(&root));
                }
                ui.separator();
                if !suppress_click && (response.clicked() || response.secondary_clicked()
                    || ui.key_pressed_on(&response, Key::Enter) || ui.key_pressed_on(&response, Key::Space))
                {
                    action = Some(TreeAction::Select(root.clone()));
                }
                focused |= response.focused();
                menu_open |= self.tree_menu(ui, &response, &root, true, &mut action);
                let viewport = explorer_scroll::ExplorerScroll::new(
                    &mut self.tree,
                    list_height,
                    row_height,
                );
                let active = self.active_tab().and_then(|tab| tab.path.as_deref());
                let selected = self.files.selected.as_deref().or(active);
                let next_scroll = ui.key(("directory", self.tree.generation), |ui| {
                    viewport.show(ui, width, palette, |ui, index| {
                            let row = &self.tree.rows[index];
                            let response = tree_item(
                                ui, row, selected == Some(&row.path), drop_hover.as_ref() == Some(&row.path), palette, row_height, row_font,
                            );
                            explorer.rows.push(DropRow { path: row.path.clone(), folder: row.is_dir, rect: viewport.row_rect(index, width, list_y) });
                            if !self.files.busy && response.pressed() && ui.input().pressed
                                && let Some(point) = ui.pointer()
                            {
                                start_move = Some((row.path.clone(), point));
                            }
                            focused |= response.focused();
                            if !suppress_click && (response.clicked()
                                || ui.key_pressed_on(&response, Key::Enter)
                                || ui.key_pressed_on(&response, Key::Space))
                            {
                                action = Some(if row.is_dir {
                                    TreeAction::Expand(row.path.clone())
                                } else {
                                    TreeAction::Open(row.path.clone())
                                });
                            } else if response.secondary_clicked()
                                || response.focused() && selected != Some(&row.path)
                            {
                                action = Some(TreeAction::Select(row.path.clone()));
                            }
                            menu_open |=
                                self.tree_menu(ui, &response, &row.path, false, &mut action);
                        })
                });
                if let Some((path, from)) = start_move {
                    self.drops.start_move(&root, &path, from);
                }
                drop_layout.explorer = Some(explorer);
                if !menu_open && let Some(scroll) = next_scroll {
                    self.tree.scroll = scroll;
                    ui.request_repaint();
                }
            } else {
                ui.container(Style::column().w_fill().px(14).py(16).gap(8))
                    .children(|ui| {
                        if ui
                            .button("打开工作文件夹")
                            .icon(IconName::FolderOpen)
                            .outline()
                            .clicked()
                        {
                            action = Some(TreeAction::Browse);
                        }
                    });
            }
        });
        (action, focused, menu_open)
    }

    fn tree_menu(
        &self,
        ui: &mut Ui<'_>,
        response: &Response,
        path: &Path,
        is_root: bool,
        action: &mut Option<TreeAction>,
    ) -> bool {
        ui.context_menu(response)
            .children(|ui| {
                if !is_root {
                    if ui
                        .menu_item("重命名…    F2")
                        .disabled(self.files.busy)
                        .clicked()
                    {
                        *action = Some(TreeAction::Rename(path.to_path_buf()));
                    }
                    if ui.menu_item("移动到…").disabled(self.files.busy).clicked() {
                        *action = Some(TreeAction::Move(path.to_path_buf()));
                    }
                    ui.menu_separator();
                    for (label, cut) in [("剪切    Ctrl+X", true), ("复制    Ctrl+C", false)] {
                        if ui.menu_item(label).disabled(self.files.busy).clicked() {
                            *action = Some(TreeAction::Clipboard(path.to_path_buf(), cut));
                        }
                    }
                }
                if ui
                    .menu_item("粘贴    Ctrl+V")
                    .disabled(self.files.busy)
                    .clicked()
                {
                    *action = Some(TreeAction::Paste(path.to_path_buf()));
                }
                ui.menu_separator();
                for (label, redo) in [("撤销文件操作", false), ("重做文件操作", true)] {
                    if ui
                        .menu_item(label)
                        .disabled(self.files.busy || !self.has_file_history(redo))
                        .clicked()
                    {
                        *action = Some(TreeAction::History(redo));
                    }
                }
            })
            .is_some()
    }

    fn tab_strip(&mut self, ui: &mut Ui<'_>, width: f32, palette: Palette) -> bool {
        let mut activated = None;
        let mut reference = None;
        let mut separated = None;
        let mut closed = None;
        let mut new_action = None;
        let mut menu_open = false;
        let count = (((width - 66.0) / 140.0).floor() as usize).max(1);
        let active_index = self
            .tabs
            .iter()
            .position(|tab| Some(tab.id) == self.active)
            .unwrap_or(0);
        let start = active_index.saturating_add(1).saturating_sub(count);
        let tab_width =
            ((width - 66.0) / self.tabs.len().clamp(1, count) as f32).clamp(102.0, 205.0);
        let visible = (self.tabs.len() - start).min(count);
        let strip_width = 41.0 + visible as f32 * (tab_width + 2.0)
            + if self.tabs.len() > count { 29.0 } else { 0.0 };
        ui.container(
            Style::row()
                .items_center()
                .size(strip_width.min(width), HEADER)
                .pl(7)
                .pr(4)
                .gap(2)
                .bg(palette.titlebar),
        )
        .children(|ui| {
            for tab in self.tabs.iter().skip(start).take(count) {
                let active = Some(tab.id) == self.active;
                ui.key(("tab", tab.id), |ui| {
                    let style = Style::row()
                        .items_center()
                        .size(tab_width, 31)
                        .px(6)
                        .gap(5)
                        .rounded(5)
                        .bg(if active { palette.paper } else { palette.titlebar });
                    let (_, tap) = ui
                        .container(style)
                        .hover(|s| s.bg(if active { palette.paper } else { palette.hover }))
                        .children_with_response(|ui| {
                            let (icon, ink) = tab.path.as_deref().map_or(
                                (tab.format.kind.icon(), palette.accent),
                                |path| file_icon(path, palette),
                            );
                            ui.icon(icon).size(15).text_color(ink);
                            ui.text(&tab.title)
                                .text_size(13)
                                .truncate()
                                .w(tab_width - 62.0);
                            if tab.dirty() {
                                ui.text("●").text_size(9).text_color(palette.accent);
                            }
                            let close = ui
                                .button("关闭标签")
                                .icon(IconName::Close)
                                .icon_only()
                                .ghost()
                                .small()
                                .w(21)
                                .tooltip("关闭标签")
                                .response();
                            if close.clicked() {
                                closed = Some(tab.id);
                            }
                        });
                    ui.tooltip(&tap, tab.path.as_deref().map_or_else(|| tab.title.clone(), display_path));
                    if tap.hovered() {
                        ui.set_cursor(CursorIcon::Pointer);
                    }
                    if tap.clicked() {
                        activated = Some(tab.id);
                    }
                    menu_open |= ui
                        .context_menu(&tap)
                        .children(|ui| {
                            if ui
                                .menu_item("在右侧打开")
                                .disabled(!crate::reference::ReferencePane::supports(tab))
                                .clicked()
                            {
                                reference = Some(tab.id);
                            }
                            if ui.menu_item("在独立新窗口中打开")
                                .disabled(!self.can_separate(tab.id))
                                .clicked()
                            {
                                separated = Some(tab.id);
                            }
                        })
                        .is_some();
                });
            }
            if self.tabs.len() > count {
                let anchor = ui
                    .button("所有标签")
                    .icon(IconName::ChevronDown)
                    .icon_only()
                    .ghost()
                    .small()
                    .tooltip("所有标签")
                    .response();
                menu_open |= ui
                    .dropdown_menu(&anchor)
                    .children(|ui| {
                        for tab in &self.tabs {
                            if ui.menu_item(&tab.title).clicked() {
                                activated = Some(tab.id);
                            }
                        }
                    })
                    .is_some();
            }
            let trigger = ui
                .button("新建或打开")
                .icon(IconName::Plus)
                .icon_only()
                .ghost()
                .small()
                .tooltip("新建或打开")
                .response();
            menu_open |= ui
                .dropdown_menu(&trigger)
                .children(|ui| {
                    new_action = self.new_document_menu(ui);
                })
                .is_some();
        });
        if let Some(id) = activated {
            self.activate(id, ui);
        }
        if let Some(id) = separated {
            self.separate_tab(id);
        }
        if let Some(id) = reference {
            self.open_reference(id, ui);
        }
        if let Some(id) = closed {
            self.request_close(CloseTarget::Tab(id), ui);
        }
        if let Some(action) = new_action {
            self.home_action(action, ui);
        }
        menu_open
    }

    fn workspace_editor(
        &mut self,
        ui: &mut Ui<'_>,
        width: f32,
        height: f32,
        palette: Palette,
        menu_open: &mut bool,
    ) -> Option<EmbeddedPane> {
        let Some(id) = self.reference.active() else {
            return self.editor_area(ui, width, height, palette, menu_open);
        };
        if let Some(loaded) = self.tab_mut(id).and_then(crate::tab::Tab::ready_mut) {
            let _ = loaded.sync_note();
        }
        let divider = 5.0;
        let available = (width - divider).max(2.0);
        let minimum = (available / 3.0).min(205.0);
        let maximum = available - minimum;
        let mut split = self.drop_editor_width(width);
        let initial = split;
        let mut embed = None;
        let mut closed = false;
        ui.container(Style::column().size(width, height).overflow_hidden())
            .children(|ui| {
                ui.resizable(&mut split)
                    .min(minimum)
                    .max(maximum)
                    .first(|ui| {
                        embed = self.editor_area(ui, initial, height, palette, menu_open);
                    })
                    .second(|ui| {
                        closed = self.tabs.iter().find(|tab| tab.id == id).is_none_or(|tab| {
                            self.reference
                                .ui(ui, tab, available - initial, height, palette)
                        });
                    });
            });
        if split != initial {
            self.reference.set_width(available - split);
            ui.request_repaint();
        }
        if let Some(id) = self.reference.take_retry() {
            self.load_tab(id, None, ui);
        }
        if let Some(href) = self.reference.take_link() {
            self.follow_rich_link(id, &href, true, ui);
        }
        if closed {
            self.reference.close();
            ui.request_repaint();
        }
        embed
    }

    fn drop_editor_width(&self, width: f32) -> f32 {
        if self.reference.active().is_none() {
            return width;
        }
        let available = (width - 5.0).max(2.0);
        let minimum = (available / 3.0).min(205.0);
        (available - self.reference.width()).clamp(minimum, available - minimum)
    }

    fn footer(&mut self, ui: &mut Ui<'_>, width: f32, palette: Palette) -> bool {
        let mut open_line = false;
        let mut toggle_view = false;
        let mut source_action = None;
        let mut diagram_action = None;
        let mut menu_open = false;
        let statistics = self.active.and_then(|id| self.tab_mut(id))
            .filter(|tab| !tab.parked && tab.preview.is_none())
            .map(|tab| text_stats::update(ui, tab));
        let compact = statistics.is_some() && width < 920.;
        ui.container(
            Style::row()
                .items_center()
                .size(width, FOOTER)
                .min_h(FOOTER)
                .px(7)
                .gap(5)
                .bg(palette.statusbar),
        )
        .children(|ui| {
            let path_width = if compact { 100.0 } else { (width * 0.24).clamp(122.0, 340.0) };
            menu_open |= self.footer_path(ui, path_width);
            let drop_hint = self.drops.hover_path_hint();
            if let Some((status, error)) = drop_hint.as_ref().or(self.status.as_ref())
                && (status != "已保存" || self.active_tab().is_none_or(|tab| tab.ready().is_none()))
            {
                let color = if *error {
                    ui.theme().danger
                } else {
                    palette.muted
                };
                ui.text(status)
                    .text_size(12)
                    .w((width - path_width - 480.0).clamp(60.0, 255.0))
                    .truncate()
                    .text_color(color)
                    .tooltip(status);
            }
            ui.spacer();
            self.preferences.update_status(ui);
            if let Some(preview) = self.active.and_then(|id| self.tab_mut(id))
                .filter(|tab| !tab.parked).and_then(|tab| tab.preview.as_mut()) {
                    let svg_source = preview.svg_source_mode();
                    if let Some(source) = svg_source {
                        toggle_view = ui
                            .button(if source {
                                "SVG · 源码"
                            } else {
                                "SVG · 预览"
                            })
                            .icon(if source {
                                IconName::Code
                            } else {
                                IconName::Eye
                            })
                            .small()
                            .ghost()
                            .tooltip("切换视图  Ctrl+/")
                            .clicked();
                    }
                    ui.key("primary-file-controls", |ui| preview.status_controls(ui));
            } else if let Some(tab) = self.active_tab().filter(|tab| !tab.parked) {
                if let Some(loaded) = tab.ready() {
                    let busy = self.files.busy || self.saving.contains(&tab.id) || self.save_dialog.is_some();
                    let source_visible = tab.view == View::Source && loaded.diagram.as_ref()
                        .is_none_or(|d| d.mode != crate::diagram_editor::Mode::Preview);
                    if let (Some(diagram), Some(language)) = (&loaded.diagram, tab.format.diagram()) {
                        let (open, action) = diagram.controls(ui, language, busy);
                        menu_open |= open;
                        diagram_action = action.map(|action| (tab.id, action));
                    }
                    let view_label = match (tab.format.kind, tab.view) {
                        (FileKind::Markdown, View::Note) => Some("Markdown · 正文"),
                        (FileKind::Markdown, _) => Some("Markdown · 源码"),
                        (FileKind::NoteBoard, View::Note) => Some("NoteBoard · 正文"),
                        (FileKind::NoteBoard, _) => Some("NoteBoard · 源码"),
                        (FileKind::Html, View::Html) => Some("HTML · 预览"),
                        (FileKind::Html, _) if cfg!(windows) => Some("HTML · 源码"),
                        (FileKind::Delimited, View::Delimited) => Some("表格"),
                        (FileKind::Delimited, _) => Some("表格 · 源码"),
                        _ => None,
                    };
                    if let Some(label) = view_label {
                        toggle_view = ui
                            .button(label)
                            .icon(if tab.view == View::Source {
                                IconName::Code
                            } else {
                                IconName::Eye
                            })
                            .small()
                            .ghost()
                            .disabled(self.saving.contains(&tab.id) || self.files.busy)
                            .tooltip("切换视图  Ctrl+/")
                            .clicked();
                    }
                    if let Some(statistics) = statistics {
                        text_stats::show(ui, statistics, compact);
                    }
                    if source_visible {
                        let (row, column) = loaded.source.position();
                        open_line = ui
                            .button(format!("{row} 行，{column} 列"))
                            .small()
                            .ghost()
                            .tooltip("转到行  Ctrl+Alt+G")
                            .clicked();
                    }
                    let (open, action) = source_status::status(ui, tab, busy, source_visible);
                    menu_open |= open;
                    source_action = action.map(|action| (tab.id, action));
                }
            }
            self.reference.status_controls(ui);
            if let Some(tab) = self.active_tab().filter(|tab| !tab.parked && tab.preview.is_none())
                && let Some(loaded) = tab.ready()
            {
                let save = if self.saving.contains(&tab.id) {
                    Some(("正在保存", palette.accent, "正在写入文件"))
                } else if let Some(error) = loaded.save_error.as_deref() {
                    Some(("保存失败", ui.theme().danger, error))
                } else if tab.path.is_none() {
                    Some(("未保存", palette.accent, "选择文件位置以保存文档"))
                } else if tab.dirty() {
                    Some(("未保存", palette.accent, "按 Ctrl+S 保存修改"))
                } else if !text_stats::is_code(tab) {
                    Some(("已保存", palette.muted, "文件已保存"))
                } else {
                    None
                };
                if let Some((status, color, description)) = save {
                    ui.text(status).text_size(12).text_color(color).tooltip(description);
                }
            }
        });
        if toggle_view {
            self.toggle_view();
            ui.request_repaint();
        }
        if let Some((id, control)) = diagram_action {
            self.set_diagram_control(id, control);
            ui.request_repaint();
        }
        if open_line {
            self.open_line_input();
        }
        if let Some((id, action)) = source_action {
            self.source_status_action(id, action, ui);
        }
        menu_open
    }

    fn autosave(&mut self, ui: &mut Ui<'_>) {
        if self.files.busy || self.quitting || self.save_dialog.is_some() {
            return;
        }
        let settings = &self.preferences.values().file;
        if settings.force_manual_save {
            return;
        }
        let candidates: Vec<_> = self
            .tabs
            .iter()
            .filter_map(|tab| {
                if tab.path.is_none() || tab.parked || !tab.dirty() || tab.pending_annotation() || self.saving.contains(&tab.id)
                {
                    return None;
                }
                let enabled = if tab.format.kind.note().is_some() {
                    settings.auto_save_markdown
                } else {
                    settings.auto_save_other
                };
                let loaded = tab.ready()?;
                (enabled && loaded.block.is_none() && !loaded.source.is_composing())
                    .then_some((tab.id, loaded.source.revision()))
            })
            .collect();
        if let Some(id) = self.preferences.autosave_due(ui, &candidates) {
            self.save(id, None, ui);
        }
    }

    fn close_dialog(&mut self, ui: &mut Ui<'_>) -> bool {
        let Some(review) = &self.pending_close else {
            if ui.is_dialog_open(CLOSE_DIALOG) {
                ui.close_dialog(CLOSE_DIALOG);
            }
            return false;
        };
        if !ui.is_dialog_open(CLOSE_DIALOG) {
            ui.open_dialog(CLOSE_DIALOG);
        }
        let title = match review.target {
            CloseTarget::Window => "保存未保存的文档？",
            CloseTarget::Tab(_) => "保存此文档的修改？",
        };
        let window = matches!(review.target, CloseTarget::Window);
        let list_height = (review.documents.len().min(9) as f32 * 25.0).max(25.0);
        let has_annotation = review.annotation_tab().is_some();
        let mut action = None;
        ui.dialog(CLOSE_DIALOG).title(title).children(|ui| {
            ui.key((review.target, &review.documents), |ui| {
                if review.updated {
                    ui.text("未保存的修改已变化，请重新确认。").muted();
                }
                if window {
                    ui.text(format!("以下 {} 个文档尚未保存。", review.documents.len()));
                }
                if has_annotation {
                    ui.text("保存正文前请先处理未保存的说明。暂存会保留说明草稿。").muted();
                }
                ui.list(review.documents.len())
                    .w(Sizing::FILL)
                    .h(list_height)
                    .row_height(25.0)
                    .show(|ui, index| {
                        if let Some(tab) = self.tab(review.documents[index].id) {
                            ui.text(&tab.title).truncate().w_fill().tooltip(
                                tab.path
                                    .as_ref()
                                    .map_or_else(|| tab.title.clone(), |path| display_path(path)),
                            );
                        }
                    });
                if window {
                    ui.text("全部放弃会丢弃上方所有未保存的修改，并关闭窗口。")
                        .muted();
                }
                ui.container(Style::row().items_center().w_fill().gap(7))
                    .children(|ui| {
                        if ui.button("取消").ghost().clicked() {
                            action = Some(0);
                        }
                        ui.spacer();
                        if ui
                            .button(if window {
                                "全部放弃"
                            } else {
                                "放弃修改"
                            })
                            .outline()
                            .clicked()
                        {
                            action = Some(1);
                        }
                        if self.recovery.available() && ui.button("暂存并关闭").outline().clicked() {
                            action = Some(3);
                        }
                        if ui
                            .button(if window {
                                "全部保存并关闭"
                            } else {
                                "保存并关闭"
                            })
                            .primary()
                            .disabled(has_annotation)
                            .clicked()
                        {
                            action = Some(2);
                        }
                    });
            });
        });
        if let Some(action) = action
            && let Some(review) = self.pending_close.take()
        {
            ui.close_dialog(CLOSE_DIALOG);
            match action {
                1 => self.close_approved(review, ui),
                2 => self.save_and_close(review, ui),
                3 => self.stage_and_close(review, ui),
                _ => {
                    self.preferences.cancel_update_close();
                    self.focus_editor = true;
                }
            }
        } else if !ui.is_dialog_open(CLOSE_DIALOG) {
            self.pending_close = None;
            self.preferences.cancel_update_close();
            self.focus_editor = true;
        }
        true
    }

    fn line_dialog(&mut self, ui: &mut Ui<'_>) -> bool {
        let Some(value) = &mut self.line_input else {
            return false;
        };
        if !ui.is_dialog_open(LINE_DIALOG) {
            ui.open_dialog(LINE_DIALOG);
        }
        let mut selected = None;
        ui.dialog(LINE_DIALOG).title("转到行").children(|ui| {
            let input = ui.text_input(value).placeholder("行号").w_fill().response();
            if std::mem::take(&mut self.focus_line_input) {
                ui.focus(&input);
            }
            let line = value.trim().parse::<usize>().ok().filter(|line| *line > 0);
            if ui
                .button("转到")
                .primary()
                .disabled(line.is_none())
                .clicked()
                || input.submitted()
            {
                selected = line;
            }
        });
        if let Some(line) = selected {
            ui.close_dialog(LINE_DIALOG);
            self.line_input = None;
            self.go_to_line(line);
        } else if !ui.is_dialog_open(LINE_DIALOG) {
            self.line_input = None;
            self.focus_editor = true;
        }
        true
    }

    fn rename_dialog(&mut self, ui: &mut Ui<'_>) -> bool {
        let Some(RenameInput {
            intent,
            name,
            focus,
            error, ..
        }) = &mut self.files.rename
        else {
            return false;
        };
        if !ui.is_dialog_open(RENAME_DIALOG) {
            ui.open_dialog(RENAME_DIALOG);
        }
        let mut submit = false;
        let mut cancel = false;
        let title = intent.title();
        ui.dialog(RENAME_DIALOG).title(title).children(|ui| {
            let input = ui
                .text_input(name)
                .w_fill()
                .placeholder("文件名")
                .response();
            if std::mem::take(focus) {
                ui.focus(&input);
            }
            if let Some(error) = error {
                let danger = ui.theme().danger;
                ui.text(error).text_color(danger);
            }
            ui.container(Style::row().items_center().w_fill().gap(8))
                .children(|ui| {
                    cancel = ui.button("取消").ghost().clicked();
                    ui.spacer();
                    submit = ui
                        .button(title)
                        .primary()
                        .disabled(name.is_empty())
                        .clicked()
                        || input.submitted() && !name.is_empty();
                });
        });
        if submit {
            let mut input = self.files.rename.take().expect("entry name dialog");
            match self.submit_entry_name(&input, ui) {
                Ok(()) => {
                    ui.close_dialog(RENAME_DIALOG);
                    self.files.rename = None;
                }
                Err(error) => {
                    input.error = Some(error);
                    self.files.rename = Some(input);
                }
            }
        } else if cancel || !ui.is_dialog_open(RENAME_DIALOG) {
            ui.close_dialog(RENAME_DIALOG);
            self.files.rename = None;
        }
        true
    }

    fn shortcuts(&mut self, ui: &mut Ui<'_>) {
        if !ui.input().preedit.is_empty() {
            return;
        }
        if let Some(mode) = self.quick_access_shortcut(ui) {
            self.start_quick_access(mode, ui);
            return;
        }
        if self.source_data_shortcuts(ui) {
            return;
        }
        let command = |key| ui.shortcut_pressed(Shortcut::command(key));
        let bindings = self.preferences.bindings().clone();
        let pressed = |id| bindings.pressed(ui, id);
        #[cfg(windows)]
        for (id, intent) in [
            ("file.export", crate::app::export::ExportIntent::Document),
            ("file.print", crate::app::export::ExportIntent::Print),
        ] {
            if self.can_export_document() && pressed(id) {
                self.export_document(intent, ui);
                return;
            }
        }
        let action = if pressed("file.openFolder") {
            Some(Command::OpenFolder)
        } else if pressed("file.open") {
            Some(Command::OpenFiles)
        } else if pressed("file.saveAs") {
            Some(Command::SaveAs)
        } else if pressed("file.save") {
            Some(Command::Save)
        } else if pressed("tab.close") {
            Some(Command::Close)
        } else if pressed("layout.explorer") {
            Some(Command::ToggleSidebar)
        } else if pressed("search.find") {
            Some(Command::Find)
        } else if pressed("search.replace") {
            Some(Command::Replace)
        } else {
            None
        };
        if let Some(action) = action {
            self.command(action, ui);
        } else if pressed("markdown.mode") && self.active_tab().is_some_and(|tab| {
            tab.format.kind.note().is_some()
                || crate::tab::default_view(tab.format.kind) != View::Source
                || tab.preview.as_ref().and_then(|preview| preview.svg_source_mode()).is_some()
        }) {
            self.toggle_view();
            ui.request_repaint();
        } else if pressed("layout.outline") {
            if let Some(id) = self.active
                && let Some(note) = self.tab_mut(id).filter(|tab| tab.view == View::Note)
                    .and_then(Tab::ready_mut).and_then(|loaded| loaded.note.as_mut())
            {
                note.view.toggle_outline(&note.document);
                ui.request_repaint();
            }
        } else if self.files.focused && pressed("explorer.rename") {
            if let Some(path) = self.files.selected.clone() {
                self.start_rename(path);
            }
        } else if self.files.focused
            && let Some(path) = self.files.selected.clone()
            && (pressed("explorer.cutFiles") || pressed("explorer.copyFiles") || pressed("explorer.pasteFiles"))
        {
            if pressed("explorer.pasteFiles") {
                self.paste_files(Some(&path), ui);
            } else {
                self.file_clipboard(path, pressed("explorer.cutFiles"));
            }
        } else if (!self.search.open || !self.search.focused) && pressed("edit.redo") {
            self.history(true, ui);
            ui.request_repaint();
        } else if (!self.search.open || !self.search.focused) && pressed("edit.undo") {
            self.history(false, ui);
            ui.request_repaint();
        } else if self.managed_window() && pressed("window.new") {
            self.command(Command::NewWindow, ui);
        } else if command('n') {
            self.command(Command::New(FileKind::Markdown), ui);
        } else if command('q') {
            self.command(Command::Quit, ui);
        } else if ui.shortcut_pressed(Shortcut::command('g').alt()) {
            self.open_line_input();
            ui.request_repaint();
        } else if ui.shortcut_pressed(Shortcut::command(Key::PageDown)) {
            self.activate_next(false, ui);
        } else if ui.shortcut_pressed(Shortcut::command(Key::PageUp)) {
            self.activate_next(true, ui);
        } else if self.search.open && ui.key_pressed(Key::Escape) {
            self.search.open = false;
            self.focus_editor = true;
        }
    }

    #[cfg(windows)]
    fn present_html(&mut self, ui: &mut Ui<'_>, rect: Option<Rect>, visible: bool) {
        let Some(rect) = rect else {
            self.html.shutdown();
            return;
        };
        let Some(tab) = self.active_tab().filter(|tab| tab.view == View::Html) else {
            self.html.shutdown();
            return;
        };
        let Some(loaded) = tab.ready() else { return };
        let revision = loaded.source.revision();
        let project_root = self.tree.root.as_ref().filter(|root| {
            tab.path
                .as_deref()
                .is_some_and(|path| path.starts_with(root))
        });
        let content = self
            .html
            .needs_content(
                tab.id,
                revision,
                tab.path.as_deref(),
                project_root.map(PathBuf::as_path),
            )
            .then(|| crate::platform::HtmlContent {
                tab: tab.id,
                revision,
                path: tab.path.clone(),
                project_root: project_root.cloned(),
                source: loaded.source.text(),
            });
        let result = self.html.show(
            rect,
            visible && self.save_dialog.is_none(),
            ui.waker(),
            content,
        );
        if let Err(error) = result.or_else(|error| Err(self.html.take_error().unwrap_or(error))) {
            self.report(format!("无法显示 HTML：{error}"), true);
            self.set_view(View::Source);
            self.html.shutdown();
            ui.request_repaint();
        } else if let Some(error) = self.html.take_error() {
            self.report(format!("无法显示 HTML：{error}"), true);
            self.set_view(View::Source);
            self.html.shutdown();
            ui.request_repaint();
        }
    }

    #[cfg(windows)]
    fn present_specialty(&mut self, ui: &mut Ui<'_>, pane: Option<EmbeddedPane>, visible: bool) {
        let id = pane.as_ref().map(|pane| pane.id);
        if self.specialties.present(id, visible && !self.quitting) {
            ui.request_repaint();
        }
        if let Some(pane) = pane {
            let path = self.tab(pane.id).and_then(|tab| tab.path.clone());
            if let Err(error) =
                self.specialties
                    .show(pane.id, path.as_deref(), pane.rect, visible, ui.waker())
            {
                self.specialties.errors.insert(pane.id, error);
                ui.request_repaint();
            }
        }
    }
}

fn tree_item(
    ui: &mut Ui<'_>,
    row: &TreeRow,
    selected: bool,
    drop_hover: bool,
    palette: Palette,
    row_height: f32,
    font: Font,
) -> Response {
    ui.key(&row.path, |ui| {
        let response = ui
            .canvas(Sizing::FILL, row_height)
            .keys(&[Key::Enter, Key::Space])
            .aria_role(cpui::accesskit::Role::TreeItem)
            .aria_label(&row.name)
            .paint(|painter| {
                let (width, height) = painter.size();
                let center = height * 0.5;
                let response = painter.response();
                if drop_hover || selected || response.hovered() {
                    let color = if drop_hover {
                        palette.accent.alpha(0.18)
                    } else if selected {
                        palette.tree_selected
                    } else {
                        palette.tree_hover
                    };
                    painter.rounded(Rect::new(0.0, 0.0, width, height), 0.0, color);
                }
                if selected {
                    painter.rounded(Rect::new(0.0, 0.0, 2.0, height), 0.0, palette.accent);
                }
                let depth = row.depth.min(14);
                let x = 9.0 + f32::from(depth) * 12.0;
                let guide = if selected { palette.tree_muted } else { palette.border };
                for level in 0..depth {
                    let edge = 14.0 + f32::from(level) * 12.0;
                    painter.line((edge, 0.0), (edge, height), 0.75, guide);
                }
                if row.is_dir {
                    let icon = if row.expanded {
                        IconName::ChevronDown
                    } else {
                        IconName::ChevronRight
                    };
                    painter.icon(icon, Rect::new(x, center - 6.0, 12.0, 12.0), palette.tree_muted);
                }
                let (icon, color) = if row.is_dir && row.expanded {
                    (IconName::FolderOpen, folder_color(palette))
                } else if row.is_dir {
                    (IconName::Folder, folder_color(palette))
                } else {
                    file_icon(&row.path, palette)
                };
                painter.icon(icon, Rect::new(x + 15.0, center - 7.0, 14.0, 14.0), color);
                let text_y = (height - font.size * 1.3).max(0.0) * 0.5;
                tree_label(painter, font, (x + 34.0, text_y), width - x - 44.0, &row.name, palette.tree_ink);
            });
        if response.hovered() {
            ui.set_cursor(CursorIcon::Pointer);
            ui.tooltip(&response, &row.name);
        }
        response
    })
}

fn tree_label(
    painter: &mut cpui::Painter<'_>,
    font: Font,
    at: (f32, f32),
    width: f32,
    mut title: &str,
    color: cpui::Color,
) {
    if painter.measure(font, title) <= width {
        painter.text(font, at, title, color);
        return;
    }
    let limit = width - painter.measure(font, "…");
    if limit < 0.0 {
        return;
    }
    while let Some((boundary, _)) = title.char_indices().next_back() {
        title = &title[..boundary];
        if painter.measure(font, title) <= limit {
            break;
        }
    }
    painter.text(font, at, format!("{title}…"), color);
}

fn folder_color(palette: Palette) -> cpui::Color {
    cpui::Color::hex(if palette.dark { 0xf0aa72 } else { 0xc56e24 })
}

fn file_icon(path: &Path, palette: Palette) -> (IconName, cpui::Color) {
    let format = FileFormat::for_path(path);
    let extension = path.extension().and_then(|part| part.to_str()).unwrap_or("");
    let default = format.kind.icon();
    let (icon, color) = match (format.kind, format.language, extension.to_ascii_lowercase().as_str()) {
        (FileKind::NoteBoard, _, _) => (default, 0x7362d8),
        (FileKind::Markdown, _, _) | (FileKind::External, _, "doc" | "docx") => (IconName::FileText, 0x2783c6),
        (FileKind::Html, _, _) => (IconName::Hash, 0xc66c2b),
        (_, "json", _) => (IconName::Braces, 0xc66c2b),
        (FileKind::Delimited, _, _) | (FileKind::External, _, "xls" | "xlsx") => (IconName::Table, 0x248b62),
        (_, "python", _) => (IconName::FileCode, 0x267db3),
        (_, "javascript" | "typescript", _) => (IconName::FileCode, 0xb48515),
        (FileKind::External, _, "pdf") => (IconName::FileText, 0xca4954),
        _ => return (default, palette.tree_muted),
    };
    let color = cpui::Color::hex(color);
    (icon, if palette.dark { color.mix(palette.ink, 0.18) } else { color })
}
