use super::{Command, Desktop, display_path};
mod document;
use crate::{
    file_icons,
    format::FileKind,
    navigation::{IndexKey, Mode, RESULT_LIMIT, score, search_terms, unique_paths},
    source::{DataAction, DataScope},
    tab::TabId,
};
use cpui::{IconName, Key, Scrollbar, Style, Ui};
use document::{DocumentCommand, DocumentScope};
use noteboard_settings::shortcuts;
use std::path::{Path, PathBuf};

const QUICK_ACCESS: &str = "quick-access";
const RESULT_HEIGHT: f32 = 36.0;
const MAX_RESULT_HEIGHT: f32 = RESULT_HEIGHT * 8.0;

enum Target {
    OpenTab(TabId),
    File(PathBuf),
    Command(Command),
    DataFormat(TabId, DataAction, DataScope),
    Document(DocumentScope, DocumentCommand),
}

struct Choice {
    label: String,
    detail: String,
    target: Target,
}

impl Desktop {
    pub(super) fn start_quick_access(&mut self, mode: Mode, ui: &mut Ui<'_>) {
        self.navigation.show(mode);
        ui.open_dialog(QUICK_ACCESS);
    }

    pub(super) fn quick_access_shortcut(&self, ui: &Ui<'_>) -> Option<Mode> {
        if self.preferences.shortcut(ui, "workspace.commandPalette") {
            Some(Mode::Commands)
        } else if self.preferences.shortcut(ui, "workspace.quickOpen") {
            Some(Mode::Files)
        } else {
            None
        }
    }

    pub(super) fn navigation_frame(&mut self) {
        self.navigation.poll();
        if self
            .navigation
            .recent
            .front()
            .is_some_and(|path| self.active_tab().and_then(|tab| tab.path.as_ref()) == Some(path))
        {
            return;
        }
        if let Some(path) = self
            .active_tab()
            .filter(|tab| !tab.parked)
            .and_then(|tab| tab.path.clone())
        {
            self.navigation.remember(&path);
        }
    }

    pub(super) fn quick_access_dialog(&mut self, ui: &mut Ui<'_>) -> bool {
        let Some(mode) = self.navigation.mode else {
            return false;
        };
        if !ui.is_dialog_open(QUICK_ACCESS) {
            self.navigation.close();
            return false;
        }
        let hidden = self.preferences.values().file.show_hidden_files;
        let scope = self.tree.root.as_ref().map(|root| IndexKey {
            root: root.clone(),
            generation: self.tree.generation,
            show_hidden: hidden,
        });
        let document_scope = self.document_navigation_scope();
        let document_context = document_scope.map(|scope| (scope.tab, scope.view));
        let context_changed =
            mode == Mode::Document && self.navigation.document_context != document_context;
        if context_changed {
            self.navigation.selection = 0;
        }
        self.navigation.document_context = document_context;
        let title = match mode {
            Mode::Files => "快速打开文件",
            Mode::Commands => "命令面板",
            Mode::Document => "文档导航",
        };
        let placeholder = match mode {
            Mode::Files => "输入文件名或路径",
            Mode::Commands => "输入命令名称",
            Mode::Document => "输入标题、书签或代码符号",
        };
        let mut activated = None;
        let mut switch = None;
        let mut query_after_switch = None;
        let max_result_height =
            (ui.window_size().1 - 192.0).clamp(RESULT_HEIGHT, MAX_RESULT_HEIGHT);
        ui.dialog(QUICK_ACCESS).title(title).children(|ui| {
            switch = self.quick_access_shortcut(ui).filter(|new| *new != mode);
            ui.container(Style::column().w_fill().gap(8))
                .children(|ui| {
                    let mut current = mode;
                    if ui
                        .segmented(&mut current)
                        .small()
                        .aria_label("快速查找模式")
                        .children(|group| {
                            group.item(Mode::Files, "文件");
                            group.item(Mode::Commands, "命令");
                            if document_scope.is_some() || mode == Mode::Document {
                                group.item(Mode::Document, "导航");
                            }
                        })
                    {
                        switch = Some(current);
                    }
                    let last = self.navigation.query.clone();
                    let input = ui
                        .text_input(&mut self.navigation.query)
                        .icon(IconName::Search)
                        .placeholder(placeholder)
                        .aria_label(placeholder)
                        .w_fill()
                        .response();
                    let focus = std::mem::take(&mut self.navigation.focus);
                    if focus {
                        ui.focus(&input);
                    }
                    let query_changed = last != self.navigation.query;
                    if query_changed {
                        self.navigation.selection = 0;
                        if mode == Mode::Files {
                            let target = match self.navigation.query.as_bytes().first() {
                                Some(b'@') if document_scope.is_some() => Some(Mode::Document),
                                Some(b'>') => Some(Mode::Commands),
                                _ => None,
                            };
                            if let Some(target) = target {
                                switch = Some(target);
                                query_after_switch =
                                    Some(self.navigation.query[1..].trim_start().to_owned());
                            }
                        }
                    }
                    if switch.is_none() {
                        self.navigation.request_index(scope, ui.waker());
                    }
                    let (mut choices, document_status) = match mode {
                        Mode::Files => (self.quick_files(), None),
                        Mode::Commands => (self.quick_commands(), None),
                        Mode::Document => self.quick_document(document_scope, ui.waker()),
                    };
                    let status = document_status.or(match (mode, self.navigation.index()) {
                        (Mode::Files, _) if self.navigation.loading_index() => {
                            Some("正在查找文件…")
                        }
                        (Mode::Files, Some(Ok(index))) if index.limited => {
                            Some("已达到工作区查找上限。可以在路径菜单中浏览其他文件。")
                        }
                        (Mode::Files, Some(Err(_))) => Some("无法读取工作区文件。"),
                        _ if choices.is_empty() && !self.navigation.query.trim().is_empty() => {
                            Some("无匹配结果")
                        }
                        _ if mode == Mode::Files && choices.is_empty() => {
                            Some("搜索工作区文件，或先打开工作文件夹。")
                        }
                        _ => None,
                    });
                    let page_rows = (max_result_height / RESULT_HEIGHT) as usize;
                    let mut navigating = false;
                    if input.focused()
                        && !ui.input().command
                        && !ui.input().shift
                        && ui.input().preedit.is_empty()
                    {
                        let step = ui.input().keys.iter().find_map(|key| match key {
                            Key::Up => Some(-1),
                            Key::Down => Some(1),
                            Key::PageUp => Some(-(page_rows as isize)),
                            Key::PageDown => Some(page_rows as isize),
                            _ => None,
                        });
                        if let Some(step) = step {
                            self.navigation.selection =
                                self.navigation.selection.saturating_add_signed(step);
                            navigating = true;
                        }
                    }
                    let selected = self
                        .navigation
                        .selection
                        .min(choices.len().saturating_sub(1));
                    let reveal = navigating || selected != self.navigation.selection;
                    self.navigation.selection = selected;
                    let clicked = result_list(
                        ui,
                        &choices,
                        selected,
                        max_result_height,
                        focus || query_changed || context_changed,
                        reveal,
                    );
                    if let Some(status) = status {
                        ui.text(status).text_sm().muted().w_fill().line_clamp(2);
                    }
                    if let Some(preview) = choices
                        .get(selected)
                        .and_then(|item| match &item.target {
                            Target::Document(_, DocumentCommand::Jump(destination)) => {
                                Some(destination.preview.as_str())
                            }
                            _ => None,
                        })
                        .filter(|preview| !preview.is_empty())
                    {
                        ui.text(preview).text_sm().muted().w_fill().truncate();
                    }
                    if let Some(index) = clicked.or_else(|| input.submitted().then_some(selected))
                        && index < choices.len()
                    {
                        activated = Some(choices.swap_remove(index));
                    }
                });
        });
        if let Some(mode) = switch {
            self.navigation.show(mode);
            if let Some(query) = query_after_switch {
                self.navigation.query = query;
            }
            ui.request_repaint();
        } else if let Some(item) = activated {
            self.navigation.close();
            ui.close_dialog(QUICK_ACCESS);
            match item.target {
                Target::OpenTab(id) => self.activate(id, ui),
                Target::File(path) => self.open_file(&path, ui),
                Target::Command(command) => self.command(command, ui),
                Target::DataFormat(id, action, scope) => {
                    self.request_source_data_format(id, action, scope, ui)
                }
                Target::Document(scope, command) => {
                    self.apply_document_navigation(scope, command, ui)
                }
            }
        }
        true
    }

    fn quick_files(&mut self) -> Vec<Choice> {
        let terms = search_terms(&self.navigation.query);
        let mut ranked = Vec::new();
        let mut seen = Vec::new();
        for tab in self
            .active_tab()
            .into_iter()
            .chain(self.tabs.iter().filter(|tab| Some(tab.id) != self.active))
        {
            if tab.parked {
                continue;
            }
            if let Some(path) = &tab.path {
                seen.push(path.clone());
            }
            let path = tab.path.as_deref().map(display_path).unwrap_or_default();
            if let Some(score) = score(&terms, &tab.title, &path) {
                ranked.push((
                    score,
                    Choice {
                        label: tab.title.clone(),
                        detail: if path.is_empty() {
                            "已打开".into()
                        } else {
                            path
                        },
                        target: Target::OpenTab(tab.id),
                    },
                ));
            }
        }
        let recent = self.navigation.recent.clone();
        let workspace = self.navigation.workspace_matches();
        let paths = unique_paths(seen.iter().chain(&recent).chain(workspace)).skip(seen.len());
        for path in paths {
            let label = file_name(path);
            let detail = display_path(path);
            if let Some(score) = score(&terms, &label, &detail) {
                ranked.push((
                    score,
                    Choice {
                        label,
                        detail,
                        target: Target::File(path.clone()),
                    },
                ));
            }
        }
        ranked.sort_by_key(|(score, _)| *score);
        ranked
            .into_iter()
            .take(RESULT_LIMIT)
            .map(|(_, item)| item)
            .collect()
    }

    fn quick_commands(&self) -> Vec<Choice> {
        let active = self.active_tab();
        let editor = active.is_some_and(|tab| !tab.parked && tab.ready().is_some());
        let available = !self.files.busy;
        let save = editor && available && active.is_some_and(|tab| !self.saving.contains(&tab.id));
        let terms = search_terms(&self.navigation.query);
        let mut choices = Vec::new();
        let mut add = |id: &str, label: &str, action: Command, enabled: bool| {
            if !enabled {
                return;
            }
            let definition = shortcuts::definitions().iter().find(|entry| entry.id == id);
            let label = definition
                .map_or(label, |entry| entry.label.as_str())
                .to_string();
            let key = definition.and_then(|entry| {
                self.preferences
                    .values()
                    .shortcuts
                    .overrides
                    .get(id)
                    .unwrap_or(&entry.defaults)
                    .first()
            });
            let group = definition.map_or("", |entry| entry.group.as_str());
            let detail = key.map_or(group.to_owned(), |key| format!("{group}  ·  {key}"));
            if let Some(score) = score(&terms, &label, &detail) {
                choices.push((
                    score,
                    Choice {
                        label,
                        detail,
                        target: Target::Command(action),
                    },
                ));
            }
        };
        add("file.open", "", Command::OpenFiles, available);
        add("file.openFolder", "", Command::OpenFolder, available);
        add(
            "",
            "新建 Markdown",
            Command::New(FileKind::Markdown),
            available,
        );
        add(
            "",
            "新建 NoteBoard",
            Command::New(FileKind::NoteBoard),
            available,
        );
        add("", "新建纯文本", Command::New(FileKind::Source), available);
        add("file.save", "", Command::Save, save);
        add("file.saveAs", "", Command::SaveAs, save);
        add("tab.close", "", Command::Close, active.is_some());
        add(
            "window.new",
            "新建窗口",
            Command::NewWindow,
            self.managed_window(),
        );
        if let Some(tab) = active {
            add(
                "",
                "在独立新窗口中打开",
                Command::Separate(tab.id),
                self.can_separate(tab.id),
            );
            add(
                "",
                "在右侧打开只读视图",
                Command::OpenReference(tab.id),
                crate::reference::ReferencePane::supports(tab),
            );
        }
        add("layout.explorer", "", Command::ToggleSidebar, true);
        add("search.find", "", Command::Find, editor);
        add("search.replace", "", Command::Replace, editor);
        add(
            "edit.undo",
            "",
            Command::History(false),
            editor || self.has_file_history(false),
        );
        add(
            "edit.redo",
            "",
            Command::History(true),
            editor || self.has_file_history(true),
        );
        add(
            "",
            "撤销文件操作",
            Command::FileHistory(false),
            self.has_file_history(false),
        );
        add(
            "",
            "重做文件操作",
            Command::FileHistory(true),
            self.has_file_history(true),
        );
        add(
            "",
            "切换源码与预览",
            Command::ToggleView,
            active.is_some_and(|tab| {
                tab.preview
                    .as_ref()
                    .and_then(|preview| preview.svg_source_mode())
                    .is_some()
                    || tab.ready().is_some()
                        && crate::tab::default_view(tab.format.kind) != crate::session::View::Source
            }),
        );
        #[cfg(windows)]
        if self.can_export_document() {
            use crate::app::export::ExportIntent;
            add(
                "file.export",
                "",
                Command::Export(ExportIntent::Document),
                true,
            );
            add("file.print", "", Command::Export(ExportIntent::Print), true);
        }
        add(
            "",
            "使用系统默认应用打开",
            Command::OpenExternal,
            self.external_action().is_some(),
        );
        add("", "打开设置", Command::Settings, true);
        add("", "回到主界面", Command::Home, true);
        add("", "退出", Command::Quit, true);
        if save && let Some((id, actions)) = self.active_source_actions() {
            for (action, _) in actions {
                let (label, detail) = action.selection_command();
                if let Some(score) = score(&terms, label, detail) {
                    choices.push((
                        score,
                        Choice {
                            label: label.into(),
                            detail: detail.into(),
                            target: Target::DataFormat(id, action, DataScope::Selection),
                        },
                    ));
                }
                let label = action.label();
                let detail = "整个文件";
                if let Some(score) = score(&terms, label, detail) {
                    choices.push((
                        score,
                        Choice {
                            label: label.into(),
                            detail: detail.into(),
                            target: Target::DataFormat(id, action, DataScope::Document),
                        },
                    ));
                }
            }
        }
        choices.sort_by_key(|(score, _)| *score);
        choices.into_iter().map(|(_, item)| item).collect()
    }

    pub(super) fn external_action(&self) -> Option<(&Path, bool, bool)> {
        let tab = self.active_tab().filter(|tab| {
            !tab.parked
                && (tab.preview.is_some()
                    || matches!(
                        tab.format.kind,
                        FileKind::Source
                            | FileKind::Html
                            | FileKind::Delimited
                            | FileKind::External
                    ))
        })?;
        Some((
            tab.path.as_deref()?,
            tab.format.kind == FileKind::Html,
            tab.dirty(),
        ))
    }
}

fn result_list(
    ui: &mut Ui<'_>,
    choices: &[Choice],
    selected: usize,
    max_height: f32,
    reset: bool,
    reveal: bool,
) -> Option<usize> {
    let total_height = choices.len() as f32 * RESULT_HEIGHT;
    let height = max_height.min(total_height);
    let mut scroll = ui.scroll().w_fill().h(height).scrollbar(Scrollbar::Auto);
    if total_height > height {
        scroll = scroll.scrollbar_gutter();
    }
    let previous = scroll.scroll_offset().unwrap_or_default();
    let top = selected as f32 * RESULT_HEIGHT;
    let offset = if reset {
        0.
    } else if reveal {
        previous.min(top).max(top + RESULT_HEIGHT - height)
    } else {
        previous
    }
    .clamp(0., total_height - height);
    if offset != previous {
        scroll = scroll.scroll_to_offset(offset);
    }
    // Mount the visible rows plus a small margin. The spacers keep a continuous
    // scroll range while wheel and thumb movement pick a new visible window.
    let start = ((offset / RESULT_HEIGHT) as usize).saturating_sub(2);
    let end = ((((offset + height) / RESULT_HEIGHT).ceil() as usize) + 2).min(choices.len());
    scroll.children(|ui| {
        let mut clicked = None;
        if start > 0 {
            ui.column().h(start as f32 * RESULT_HEIGHT).children(|_| {});
        }
        for (index, item) in choices.iter().enumerate().take(end).skip(start) {
            if ui.key(index, |ui| result_row(ui, item, index == selected)) {
                clicked = Some(index);
            }
        }
        if end < choices.len() {
            ui.column()
                .h((choices.len() - end) as f32 * RESULT_HEIGHT)
                .children(|_| {});
        }
        clicked
    })
}

fn result_row(ui: &mut Ui<'_>, item: &Choice, selected: bool) -> bool {
    let colors = ui.theme();
    let style = Style::row()
        .w_fill()
        .h(RESULT_HEIGHT)
        .items_center()
        .px(7)
        .gap(7)
        .rounded(4)
        .overflow_hidden()
        .bg(if selected {
            colors.background.mix(colors.accent, 0.15)
        } else {
            colors.background
        });
    let (_, response) = ui
        .container(style)
        .hover(|style| {
            style.bg(colors
                .background
                .mix(colors.accent, if selected { 0.18 } else { 0.07 }))
        })
        .children_with_response(|ui| {
            match &item.target {
                Target::File(_) | Target::OpenTab(_) => {
                    let icon = file_icons::bitmap(&item.label, false, false, colors.is_dark());
                    ui.image(icon).size(16, 16);
                }
                Target::Command(_) | Target::DataFormat(..) => {
                    ui.icon(IconName::Code).size(16);
                }
                Target::Document(_, command) => {
                    ui.icon(command.icon()).size(16);
                }
            }
            ui.container(Style::column().w_fill()).children(|ui| {
                ui.text(&item.label)
                    .aria_label(&item.label)
                    .w_fill()
                    .truncate();
                if !item.detail.is_empty() {
                    ui.text(&item.detail).text_sm().muted().w_fill().truncate();
                }
            });
        });
    if response.hovered() {
        ui.set_cursor(cpui::CursorIcon::Pointer);
        ui.tooltip(
            &response,
            if item.detail.is_empty() {
                &item.label
            } else {
                &item.detail
            },
        );
    }
    response.clicked()
}

fn file_name(path: &Path) -> String {
    path.file_name().map_or_else(
        || display_path(path),
        |name| name.to_string_lossy().into_owned(),
    )
}
