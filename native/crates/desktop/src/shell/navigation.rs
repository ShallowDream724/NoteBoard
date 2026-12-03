use super::{Command, Desktop, display_path};
mod document;
use document::{DocumentCommand, DocumentScope};
use crate::{
    format::{FileFormat, FileKind},
    navigation::{IndexKey, Mode, RESULT_LIMIT, score, search_terms, unique_paths},
    source::{DataAction, DataScope},
    tab::TabId,
};
use cpui::{IconName, Key, Side, Sizing, Style, Ui};
use noteboard_settings::shortcuts;
use std::path::{Path, PathBuf};

const QUICK_ACCESS: &str = "quick-access";
const PAGE_ROWS: usize = 8;
const RESULT_HEIGHT: f32 = 36.0;
const FOLDER_ROW: f32 = 27.0;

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

enum BrowseAction {
    File(PathBuf),
    Folder(Option<PathBuf>),
    Reveal(PathBuf),
    Locate(PathBuf),
}

struct Crumb {
    target: PathBuf,
    folder: PathBuf,
    label: String,
}

impl Desktop {
    pub(super) fn start_quick_access(&mut self, mode: Mode, ui: &mut Ui<'_>) {
        self.navigation.show(mode);
        ui.open_dialog(QUICK_ACCESS);
    }

    pub(super) fn quick_access_shortcut(&self, ui: &Ui<'_>) -> Option<Mode> {
        if self.preferences.shortcut(ui, "workspace.commandPalette") {
            Some(Mode::Commands)
        } else if self
            .preferences
            .shortcut(ui, "workspace.quickOpen")
        {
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
        self.navigation.request_index(scope.clone(), ui.waker());
        let document_scope = self.document_navigation_scope();
        let document_context = document_scope.map(|scope| (scope.tab, scope.view));
        if mode == Mode::Document && self.navigation.document_context != document_context {
            self.navigation.selection = 0;
        }
        self.navigation.document_context = document_context;
        let mut document_status = None;
        let choices = match mode {
            Mode::Files => self.quick_files(),
            Mode::Commands => self.quick_commands(),
            Mode::Document => {
                let (choices, status) = self.quick_document(document_scope, ui.waker());
                document_status = status;
                choices
            }
        };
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
        let status = document_status.or(match (mode, self.navigation.index()) {
            (Mode::Files, _) if self.navigation.loading_index() => Some("正在查找文件…"),
            (Mode::Files, Some(Ok(index))) if index.limited => {
                Some("已达到工作区查找上限。可以在路径菜单中浏览其他文件。")
            }
            (Mode::Files, Some(Err(_))) => Some("无法读取工作区文件。"),
            _ if choices.is_empty() && !self.navigation.query.is_empty() => Some("无匹配结果"),
            _ if mode == Mode::Files && choices.is_empty() => {
                Some("搜索工作区文件，或先打开工作文件夹。")
            }
            _ => None,
        });
        let mut activated = None;
        let mut switch = None;
        let mut query_after_switch = None;
        let width = (ui.window_size().0 - 150.0).clamp(320.0, 570.0);
        ui.dialog(QUICK_ACCESS).title(title).children(|ui| {
            switch = self.quick_access_shortcut(ui).filter(|new| *new != mode);
            ui.container(Style::column().w(width).gap(8))
                .children(|ui| {
                    ui.container(Style::row().gap(5)).children(|ui| {
                        for (label, target) in [
                            ("文件", Mode::Files),
                            ("命令", Mode::Commands),
                            ("导航", Mode::Document),
                        ].into_iter().filter(|(_, target)| {
                            *target != Mode::Document || document_scope.is_some() || mode == Mode::Document
                        }) {
                            let button = ui.button(label).small();
                            let selected = target == mode;
                            if (if selected {
                                button.outline()
                            } else {
                                button.ghost()
                            })
                            .clicked()
                            {
                                switch = (!selected).then_some(target);
                            }
                        }
                    });
                    let last = self.navigation.query.clone();
                    let input = ui
                        .text_input(&mut self.navigation.query)
                        .icon(IconName::Search)
                        .placeholder(placeholder)
                        .aria_label(placeholder)
                        .w_fill()
                        .response();
                    if std::mem::take(&mut self.navigation.focus) {
                        ui.focus(&input);
                    }
                    if last != self.navigation.query {
                        self.navigation.selection = 0;
                        if mode == Mode::Files
                            && let Some(stripped) = self.navigation.query.strip_prefix('@')
                            && document_scope.is_some()
                        {
                            switch = Some(Mode::Document);
                            query_after_switch = Some(stripped.trim_start().to_owned());
                        } else {
                            self.navigation.request_index(scope.clone(), ui.waker());
                        }
                        ui.request_repaint();
                        return;
                    }
                    if input.focused()
                        && !ui.input().command
                        && !ui.input().shift
                        && ui.input().preedit.is_empty()
                    {
                        if ui.input().keys.contains(&Key::Up) {
                            self.navigation.selection = self.navigation.selection.saturating_sub(1);
                        }
                        if ui.input().keys.contains(&Key::Down) {
                            self.navigation.selection += 1;
                        }
                    }
                    self.navigation.selection = self
                        .navigation
                        .selection
                        .min(choices.len().saturating_sub(1));
                    let page = self.navigation.selection / PAGE_ROWS * PAGE_ROWS;
                    for (index, item) in choices.iter().enumerate().skip(page).take(PAGE_ROWS) {
                        let selected = index == self.navigation.selection;
                        if result_row(ui, item, selected, width) {
                            activated = Some(index);
                        }
                    }
                    if input.submitted() && !choices.is_empty() {
                        activated = Some(self.navigation.selection);
                    }
                    if choices.len() > PAGE_ROWS {
                        ui.container(Style::row().w_fill().items_center().gap(5))
                            .children(|ui| {
                                ui.spacer();
                                if ui
                                    .button("上一组结果")
                                    .icon(IconName::ChevronLeft)
                                    .icon_only()
                            .tooltip("上一组结果")
                                    .ghost()
                                    .small()
                                    .disabled(page == 0)
                                    .clicked()
                                {
                                    self.navigation.selection = page.saturating_sub(PAGE_ROWS);
                                    self.navigation.focus = true;
                                    ui.request_repaint();
                                }
                                ui.text(format!(
                                    "{}–{} / {}",
                                    page + 1,
                                    (page + PAGE_ROWS).min(choices.len()),
                                    choices.len()
                                ))
                                .muted()
                                .text_sm();
                                if ui
                                    .button("下一组结果")
                                    .icon(IconName::ChevronRight)
                                    .icon_only()
                            .tooltip("下一组结果")
                                    .ghost()
                                    .small()
                                    .disabled(page + PAGE_ROWS >= choices.len())
                                    .clicked()
                                {
                                    self.navigation.selection = page + PAGE_ROWS;
                                    self.navigation.focus = true;
                                    ui.request_repaint();
                                }
                            });
                    }
                    if let Some(status) = status {
                        ui.text(status).text_sm().muted().w_fill();
                    }
                    if let Some(preview) = choices.get(self.navigation.selection)
                        .and_then(|item| match &item.target {
                            Target::Document(_, DocumentCommand::Jump(destination)) => Some(destination.preview.as_str()),
                            _ => None,
                        })
                        .filter(|preview| !preview.is_empty())
                    {
                        ui.text(preview).text_sm().muted().w_fill().truncate();
                    }
                });
        });
        if let Some(mode) = switch {
            self.navigation.show(mode);
            if let Some(query) = query_after_switch {
                self.navigation.query = query;
            }
            ui.request_repaint();
        } else if let Some(item) = activated.and_then(|index| choices.into_iter().nth(index)) {
            self.navigation.close();
            ui.close_dialog(QUICK_ACCESS);
            match item.target {
                Target::OpenTab(id) => self.activate(id, ui),
                Target::File(path) => self.open_file(&path, ui),
                Target::Command(command) => self.command(command, ui),
                Target::DataFormat(id, action, scope) => {
                    self.request_source_data_format(id, action, scope, ui)
                }
                Target::Document(scope, command) => self.apply_document_navigation(scope, command, ui),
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
                "在右侧打开",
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

    pub(super) fn footer_path(&mut self, ui: &mut Ui<'_>, width: f32) -> bool {
        let font_size = super::statusbar::font_size(ui);
        let path = self
            .active_tab()
            .filter(|tab| {
                !self
                    .external_tab_notice(tab.id)
                    .is_some_and(|(_, lost)| lost)
            })
            .and_then(|tab| tab.path.clone());
        let Some(path) = path else {
            self.navigation.browser = None;
            ui.text(
                self.active_tab()
                    .map_or("NoteBoard", |tab| tab.title.as_str()),
            )
            .muted()
            .text_size(font_size)
            .truncate()
            .w(width);
            return false;
        };
        let root = self.tree.root.as_deref();
        let crumbs = crumbs(&path, root);
        let hidden = self.preferences.values().file.show_hidden_files;
        let mut action = None;
        let mut open = false;
        ui.container(
            Style::row()
                .items_center()
                .w(width)
                .gap(1)
                .overflow_hidden(),
        )
        .children(|ui| {
            let mut natural = Vec::new();
            ui.canvas(0, 0).decorative().paint(|p| {
                natural.extend(
                    crumbs
                        .iter()
                        .map(|crumb| p.measure(cpui::Font::ui(font_size), &crumb.label) + 10.0),
                );
            });
            let visible = visible_crumbs(&natural, width);
            let all_fit = natural.iter().sum::<f32>() + (natural.len() - 1) as f32 * 14.0 <= width;
            let compact_budget = width - natural[natural.len() - 1] - 49.0;
            let compact = visible.len() == 3 && visible[1].is_none();
            let muted = ui.theme().muted_foreground;
            for (index, crumb) in visible.into_iter().enumerate() {
                if index > 0 {
                    ui.icon(IconName::ChevronRight).size(12).text_color(muted);
                }
                let Some(crumb) = crumb.map(|index| &crumbs[index]) else {
                    ui.text("…").text_size(font_size).muted();
                    continue;
                };
                ui.key(&crumb.target, |ui| {
                    let label = if all_fit || index > 0 {
                        crumb.label.clone()
                    } else if compact {
                        shortened(&crumb.label, compact_budget)
                    } else {
                        shortened(&file_name(&crumb.target), (width - 10.0).max(0.0))
                    };
                    let anchor = super::statusbar::button_with_padding(ui, &label, 5.0)
                        .tooltip(display_path(&crumb.target))
                        .response();
                    open |= ui
                        .popover(&anchor)
                        .side(Side::Top)
                        .w(324.0)
                        .children(|ui| {
                            self.navigation.start_browser(
                                crumb.target.clone(),
                                crumb.folder.clone(),
                                hidden,
                                ui.waker(),
                            );
                            if let Some(browser) = &self.navigation.browser {
                                action = folder_contents(ui, browser, &path, root);
                            }
                        })
                        .is_some();
                });
            }
        });
        if !open {
            self.navigation.browser = None;
        }
        match action {
            Some(BrowseAction::Folder(path)) => {
                self.navigation.browse(path, hidden, ui.waker());
                ui.request_repaint();
            }
            Some(BrowseAction::File(path)) => self.open_file(&path, ui),
            Some(BrowseAction::Reveal(path)) => {
                self.tree.reveal(&path);
                self.files.selected = Some(path);
                self.sidebar_hidden = false;
                self.refresh_tree(ui);
            }
            Some(BrowseAction::Locate(path)) => {
                if let Err(error) = crate::platform::reveal_external(&path) {
                    self.report(error, true);
                }
            }
            None => {}
        }
        open
    }
}

fn folder_contents(
    ui: &mut Ui<'_>,
    browser: &crate::navigation::Browser,
    active: &Path,
    root: Option<&Path>,
) -> Option<BrowseAction> {
    let mut picked = None;
    ui.container(Style::row().w_fill().items_center().gap(5))
        .children(|ui| {
            if browser.can_go_back()
                && ui
                    .button("返回上一级")
                    .icon(IconName::ChevronLeft)
                    .icon_only()
                .tooltip("返回上一级")
                    .ghost()
                    .small()
                    .clicked()
            {
                picked = Some(BrowseAction::Folder(None));
            }
            ui.text(file_name(&browser.current))
                .w_fill()
                .truncate()
                .font_semibold()
                .tooltip(display_path(&browser.current));
        });
    match &browser.result {
        None => {
            ui.text("正在读取文件夹…").muted();
        }
        Some(Err(_)) => {
            ui.text("无法读取文件夹。").muted();
        }
        Some(Ok(folder)) if folder.entries.is_empty() => {
            ui.text("此文件夹为空。").muted();
        }
        Some(Ok(folder)) => {
            ui.key(&browser.current, |ui| {
                ui.list(folder.entries.len())
                    .w(Sizing::FILL)
                    .h(folder.entries.len().min(9) as f32 * FOLDER_ROW)
                    .row_height(FOLDER_ROW)
                    .show(|ui, index| {
                        let entry = &folder.entries[index];
                        let icon = if entry.is_dir {
                            IconName::Folder
                        } else {
                            FileFormat::for_path(&entry.path).kind.icon()
                        };
                        let row = ui
                            .button(shortened(&entry.name, 214.0))
                            .icon(icon)
                            .w_fill()
                            .small()
                            .ghost()
                            .aria_label(&entry.name)
                            .tooltip(display_path(&entry.path));
                        let row = if entry.is_dir {
                            row.icon_end(IconName::ChevronRight)
                        } else if &entry.path == active {
                            row.icon_end(IconName::Check)
                        } else {
                            row
                        };
                        if row.clicked() {
                            picked = Some(if entry.is_dir {
                                BrowseAction::Folder(Some(entry.path.clone()))
                            } else {
                                BrowseAction::File(entry.path.clone())
                            });
                        }
                    });
            });
            if folder.limited {
                ui.text("此菜单显示前 300 项。").text_sm().muted();
            }
        }
    }
    ui.menu_separator();
    if root.is_some_and(|root| browser.anchor.starts_with(root))
        && ui.menu_item("在文件树中定位").clicked()
    {
        picked = Some(BrowseAction::Reveal(browser.anchor.clone()));
    }
    if ui.menu_item("在文件管理器中定位").clicked() {
        picked = Some(BrowseAction::Locate(browser.anchor.clone()));
    }
    if ui.menu_item("复制完整路径").clicked() {
        ui.copy_text(display_path(&browser.anchor));
        ui.close_popover();
    }
    if matches!(
        picked,
        Some(BrowseAction::File(_) | BrowseAction::Reveal(_) | BrowseAction::Locate(_))
    ) {
        ui.close_popover();
    }
    picked
}

fn crumbs(path: &Path, root: Option<&Path>) -> Vec<Crumb> {
    let workspace = root.filter(|root| path.starts_with(root));
    let mut paths: Vec<PathBuf> = if let Some(root) = workspace {
        path.ancestors()
            .take_while(|part| part.starts_with(root))
            .map(Path::to_path_buf)
            .collect()
    } else {
        vec![path.to_path_buf()]
    };
    paths.reverse();
    paths
        .into_iter()
        .map(|target| {
            let folder = if target == path {
                target.parent().unwrap_or(&target).to_path_buf()
            } else {
                target.clone()
            };
            Crumb {
                label: if workspace.is_none() {
                    display_path(&target)
                } else {
                    file_name(&target)
                },
                target,
                folder,
            }
        })
        .collect()
}

fn visible_crumbs(widths: &[f32], width: f32) -> Vec<Option<usize>> {
    let Some(last) = widths.len().checked_sub(1) else {
        return Vec::new();
    };
    if widths.iter().sum::<f32>() + last as f32 * 14.0 <= width {
        return (0..widths.len()).map(Some).collect();
    }
    if last >= 2 && width >= widths[last] + 14.0 * 2.0 + 25.0 + 24.0 {
        return vec![Some(0), None, Some(last)];
    }
    vec![Some(last)]
}

fn result_row(ui: &mut Ui<'_>, item: &Choice, selected: bool, width: f32) -> bool {
    let icon = match &item.target {
        Target::File(path) => FileFormat::for_path(path).kind.icon(),
        Target::OpenTab(_) => IconName::File,
        Target::Command(_) | Target::DataFormat(..) => IconName::Code,
        Target::Document(_, command) => command.icon(),
    };
    let colors = ui.theme();
    let style = Style::row()
        .size(width, RESULT_HEIGHT)
        .items_center()
        .px(7)
        .gap(7)
        .rounded(4)
        .bg(if selected {
            colors.background.mix(colors.accent, 0.10)
        } else {
            colors.background
        });
    let (_, response) = ui.container(style).children_with_response(|ui| {
        ui.icon(icon).size(15);
        ui.container(Style::column().w_fill()).children(|ui| {
            ui.text(&item.label).aria_label(&item.label).w_fill().truncate();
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

fn shortened(label: &str, width: f32) -> String {
    let mut remaining = width;
    let mut end = 0;
    for (index, ch) in label.char_indices() {
        remaining -= if ch.is_ascii() { 6.7 } else { 12.5 };
        if remaining < 9.0 {
            return format!("{}…", &label[..end]);
        }
        end = index + ch.len_utf8();
    }
    label.to_owned()
}
