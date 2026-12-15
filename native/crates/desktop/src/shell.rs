use crate::{
    Palette,
    app::{CLOSE_DIALOG, CloseTarget, Desktop, EntryNameIntent, MAX_SIDEBAR_WIDTH, MIN_SIDEBAR_WIDTH, RenameInput, display_path},
    app::file_drop::Layout as DropLayout,
    format::FileKind,
    session::View,
    tab::{Tab, TabId},
};
use cpui::{
    App, IconName, Key, Rect, Shortcut, Sizing, Style, Ui, Window,
};

pub(crate) mod disclosure;
mod editor;
mod explorer;
mod explorer_scroll;
mod home;
mod navigation;
mod source_format;
mod source_status;
mod statusbar;
mod titlebar;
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
use std::path::PathBuf;

const HEADER: f32 = 36.0;
const SIDEBAR_DIVIDER: f32 = 2.0;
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
    Navigate(PathBuf),
    Refresh,
    Locate,
    Create(bool),
    Focus(PathBuf),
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
        let body_height = (height - HEADER - statusbar::height(ui) - 1.0).max(1.0);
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
            ui.container(Style::stack().size(width, body_height))
                .children(|ui| {
                    if self.sidebar_hidden {
                        embedded =
                            self.workspace_editor(ui, width, body_height, palette, &mut menu_open);
                    } else {
                        let mut split = self.sidebar_width;
                        let mut tree_action = None;
                        let max_sidebar = (width - MIN_SIDEBAR_WIDTH - SIDEBAR_DIVIDER)
                            .clamp(MIN_SIDEBAR_WIDTH, MAX_SIDEBAR_WIDTH);
                        let side_width = split.clamp(MIN_SIDEBAR_WIDTH, max_sidebar);
                        let editor_x = side_width + SIDEBAR_DIVIDER;
                        let main_width = (width - editor_x).max(1.0);
                        editor_rect = Rect::new(
                            editor_x,
                            HEADER,
                            self.drop_editor_width(main_width),
                            body_height,
                        );
                        ui.container(
                            Style::column()
                                .size(width, body_height)
                                .min_h(body_height)
                                .overflow_hidden(),
                        )
                        .children(|ui| {
                            ui.resizable(&mut split)
                                .min(MIN_SIDEBAR_WIDTH)
                                .max(max_sidebar)
                                .divider(
                                    SIDEBAR_DIVIDER,
                                    10.0,
                                    palette.tree_border,
                                    palette.accent_strong,
                                )
                                .first(|ui| {
                                    let (action, focused, covered) = self.sidebar(
                                        ui,
                                        side_width,
                                        body_height,
                                        palette,
                                        &mut drop_layout,
                                    );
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
                                TreeAction::Navigate(path) => {
                                    self.browse_explorer_directory(path, ui)
                                }
                                TreeAction::Refresh => self.refresh_tree(ui),
                                TreeAction::Locate => self.locate_active_file(ui),
                                TreeAction::Create(folder) => {
                                    self.start_create_entry(folder);
                                    ui.request_repaint();
                                }
                                TreeAction::Focus(path) => {
                                    self.select_file(path.clone());
                                    self.tree.locate = Some(path.clone());
                                    self.tree.focus_request = Some(path);
                                    ui.request_repaint();
                                }
                                TreeAction::Select(path) => self.select_file(path),
                                TreeAction::Rename(path) => self.start_rename(path),
                                TreeAction::Move(path) => self.prompt_move(path, ui),
                                TreeAction::Clipboard(path, cut) => self.file_clipboard(path, cut),
                                TreeAction::Paste(path) => self.paste_files(Some(&path), ui),
                                TreeAction::History(redo) => self.file_history(redo, ui),
                            }
                        }
                    }
                    titlebar::workspace_frame(ui, width, body_height, palette);
                });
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
        let footer_height = statusbar::height(ui);
        let font_size = statusbar::font_size(ui);
        let statistics = self
            .active
            .and_then(|id| self.tab_mut(id))
            .filter(|tab| !tab.parked && tab.preview.is_none())
            .map(|tab| text_stats::update(ui, tab));
        let compact = statistics.is_some() && width < 920.;
        ui.container(
            Style::row()
                .items_center()
                .size(width, footer_height)
                .min_h(footer_height)
                .overflow_hidden()
                .bg(palette.statusbar),
        )
        .children(|ui| {
            ui.container(
                Style::row()
                    .w_fill()
                    .h(footer_height)
                    .pl(9.0)
                    .gap(8.0)
                    .overflow_hidden(),
            )
            .children(|ui| {
                let available = (ui.available_width() - 9.0).max(0.0);
                let drop_hint = self.drops.hover_path_hint();
                let status = drop_hint
                    .as_ref()
                    .or(self.status.as_ref())
                    .filter(|(status, _)| {
                        status != "已保存"
                            && self
                                .active_tab()
                                .and_then(Tab::ready)
                                .and_then(|loaded| loaded.save_error.as_deref())
                                .is_none_or(|error| error != status)
                    })
                    .cloned();
                let hint_width = if status.is_some() {
                    (available * 0.4).min(230.0)
                } else {
                    0.0
                };
                let path_width =
                    (available - hint_width - if status.is_some() { 8.0 } else { 0.0 }).max(0.0);
                menu_open |= self.footer_path(ui, path_width);
                if let Some((message, error)) = status {
                    ui.text(&message)
                        .text_size(font_size)
                        .w(hint_width)
                        .truncate()
                        .text_color(if error {
                            palette.save_error
                        } else {
                            palette.muted
                        })
                        .tooltip(&message);
                }
            });
            ui.container(Style::row().h(footer_height)).children(|ui| {
                self.reference.status_controls(ui);
                if let Some(preview) = self
                    .active
                    .and_then(|id| self.tab_mut(id))
                    .filter(|tab| !tab.parked)
                    .and_then(|tab| tab.preview.as_mut())
                {
                    let svg_source = preview.svg_source_mode();
                    if let Some(source) = svg_source {
                        toggle_view = statusbar::button(
                            ui,
                            if source {
                                "SVG · 源码"
                            } else {
                                "SVG · 预览"
                            },
                        )
                        .icon(if source {
                            IconName::Code
                        } else {
                            IconName::Eye
                        })
                        .tooltip("切换视图  Ctrl+/")
                        .clicked();
                    }
                    ui.key("primary-file-controls", |ui| preview.status_controls(ui));
                } else if let Some(tab) = self.active_tab().filter(|tab| !tab.parked) {
                    if let Some(loaded) = tab.ready() {
                        let busy = self.files.busy
                            || self.saving.contains(&tab.id)
                            || self.save_dialog.is_some();
                        let source_visible = tab.view == View::Source
                            && loaded
                                .diagram
                                .as_ref()
                                .is_none_or(|d| d.mode != crate::diagram_editor::Mode::Preview);
                        if let (Some(diagram), Some(language)) =
                            (&loaded.diagram, tab.format.diagram())
                        {
                            let (open, action) = diagram.controls(ui, language, busy);
                            menu_open |= open;
                            diagram_action = action.map(|action| (tab.id, action));
                        }
                        let view_label = match (tab.format.kind, tab.view) {
                            (FileKind::Markdown, View::Note) => Some("Markdown (可视化)"),
                            (FileKind::Markdown, _) => Some("Markdown (源码)"),
                            (FileKind::NoteBoard, View::Note) => Some("NoteBoard 文档 (可视化)"),
                            (FileKind::NoteBoard, _) => Some("NoteBoard 文档 (源码)"),
                            (FileKind::Html, View::Html) => Some("HTML · 预览"),
                            (FileKind::Html, _) if cfg!(windows) => Some("HTML · 源码"),
                            (FileKind::Delimited, View::Delimited) => Some("表格"),
                            (FileKind::Delimited, _) => Some("表格 · 源码"),
                            _ => None,
                        };
                        if let Some(label) = view_label {
                            toggle_view = statusbar::button(ui, label)
                                .icon(if tab.view == View::Source {
                                    IconName::Code
                                } else {
                                    IconName::Eye
                                })
                                .disabled(self.saving.contains(&tab.id) || self.files.busy)
                                .tooltip("切换视图  Ctrl+/")
                                .clicked();
                        }
                        if let Some(statistics) = statistics {
                            if (statistics.0.is_some() || statistics.1.is_some())
                                && view_label.is_some()
                            {
                                statusbar::divider(ui);
                            }
                            text_stats::show(ui, statistics, compact);
                        }
                        if source_visible {
                            let (row, column) = loaded.source.position();
                            statusbar::divider(ui);
                            open_line = statusbar::button(ui, &format!("{row} 行，{column} 列"))
                                .tooltip("转到行  Ctrl+Alt+G")
                                .clicked();
                        }
                        let (open, action) = source_status::status(ui, tab, busy, source_visible);
                        menu_open |= open;
                        source_action = action.map(|action| (tab.id, action));
                    }
                }
                if let Some(tab) = self
                    .active_tab()
                    .filter(|tab| !tab.parked && tab.preview.is_none())
                    && let Some(loaded) = tab.ready()
                {
                    let save = if self.saving.contains(&tab.id) {
                        Some(("正在保存", palette.accent, "正在写入文件"))
                    } else if let Some(error) = loaded.save_error.as_deref() {
                        Some(("保存失败", palette.save_error, error))
                    } else if tab.path.is_none() {
                        Some(("未保存", palette.save_pending, "选择文件位置以保存文档"))
                    } else if tab.dirty() {
                        Some(("未保存", palette.save_pending, "按 Ctrl+S 保存修改"))
                    } else if !text_stats::is_code(tab) {
                        Some(("已保存", palette.muted, "文件已保存"))
                    } else {
                        None
                    };
                    if let Some((message, lost)) = self.external_tab_notice(tab.id) {
                        statusbar::divider(ui);
                        statusbar::field(
                            ui,
                            if lost {
                                "外部文件不可用"
                            } else {
                                "外部修改"
                            },
                            if lost {
                                palette.save_error
                            } else {
                                palette.save_pending
                            },
                            message,
                        );
                    }
                    if let Some((status, color, description)) = save {
                        statusbar::divider(ui);
                        statusbar::field(ui, status, color, description);
                    }
                }
                self.preferences.update_status(ui);
            });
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
            self.save_committed_revision(id, None, ui);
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
        if !self.sidebar_hidden && self.tree.root.is_some()
            && self.files.rename.as_ref().is_some_and(|input| !matches!(input.intent, EntryNameIntent::Rename))
        {
            return false;
        }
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
