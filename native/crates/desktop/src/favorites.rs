mod store;

use cpui::{FileDialog, IconName, Ui};
use std::path::{Path, PathBuf};
use store::{Change, Data, Entry};

pub(crate) const DIALOG: &str = "noteboard-favorites";
const ADD_FILES: &str = "favorites-select-files";

#[derive(Default)]
pub(crate) struct Manager {
    path: Option<PathBuf>,
    data: Option<Data>,
    folder: Option<String>,
    filter: String,
    draft: Option<Draft>,
    error: Option<String>,
}

enum Draft {
    Folder(String),
    Rename {
        item: String,
        name: String,
    },
    Move {
        item: String,
        folder: Option<String>,
    },
    Delete {
        item: String,
        name: String,
    },
}

enum Action {
    ShowFolder(Option<String>),
    OpenFile(PathBuf),
    Draft(Draft),
    Change(Change),
    Reload,
}

impl Manager {
    pub(crate) fn open(&mut self, ui: &mut Ui<'_>) {
        if self.path.is_none() {
            self.path = Some(noteboard_settings::app_data_dir().join("favorites.json"));
        }
        self.draft = None;
        self.reload();
        ui.open_dialog(DIALOG);
    }

    pub(crate) fn show(&mut self, ui: &mut Ui<'_>, active: Option<&Path>) -> Option<PathBuf> {
        if let Some(paths) = ui.file_dialog_result(ADD_FILES).filter(|paths| !paths.is_empty()) {
            self.apply(Change::Add {
                folder: self.folder.clone(),
                paths: paths.to_vec(),
            });
        }
        let available = self.data.is_some();
        let action = ui
            .dialog(DIALOG)
            .title("收藏夹")
            .children(|ui| {
                ui.column().w_fill().gap(8).children(|ui| {
                    let mut action = self.toolbar(ui, active, available);
                    if let Some(error) = &self.error {
                        ui.text(error).text_sm().muted();
                    }
                    if let Some(data) = &self.data {
                        let rows =
                            ui.scroll().w_fill().h(260.0).children(|ui| {
                                rows(ui, data, self.folder.as_deref(), &self.filter)
                            });
                        action = rows.or(action);
                        if let Some(draft) = &mut self.draft {
                            action = edit(ui, draft, data, self.folder.as_deref())
                                .map(Action::Change)
                                .or(action);
                        }
                    }
                    ui.row().justify_end().children(|ui| {
                        if self.draft.is_some() && ui.button("取消操作").ghost().small().clicked()
                        {
                            self.draft = None;
                        }
                        if ui.button("关闭").outline().small().clicked() {
                            self.draft = None;
                            ui.close_dialog(DIALOG);
                        }
                    });
                    action
                })
            })
            .flatten();
        match action {
            Some(Action::ShowFolder(folder)) => {
                self.folder = folder;
                self.filter.clear();
                self.draft = None;
                ui.request_repaint();
            }
            Some(Action::OpenFile(path)) => {
                ui.close_dialog(DIALOG);
                return Some(path);
            }
            Some(Action::Draft(draft)) => {
                self.draft = Some(draft);
                ui.request_repaint();
            }
            Some(Action::Change(change)) => {
                self.apply(change);
                ui.request_repaint();
            }
            Some(Action::Reload) => {
                self.reload();
                ui.request_repaint();
            }
            None => {}
        }
        None
    }

    fn toolbar(
        &mut self,
        ui: &mut Ui<'_>,
        active: Option<&Path>,
        available: bool,
    ) -> Option<Action> {
        let folder = self
            .folder
            .as_deref()
            .and_then(|id| store::find(&self.data.as_ref()?.roots, id));
        let mut action = None;
        ui.row().w_fill().gap(3).items_center().children(|ui| {
            if ui
                .button("收藏夹根目录")
                .icon(IconName::Home)
                .ghost()
                .small()
                .clicked()
            {
                action = Some(Action::ShowFolder(None));
            }
            if let Some(folder) = folder {
                ui.text(folder.name()).text_sm().truncate().w_fill();
            } else {
                ui.spacer();
            }
            if ui
                .button("刷新")
                .icon(IconName::Refresh)
                .icon_only()
                .tooltip("刷新收藏夹")
                .ghost()
                .small()
                .clicked()
            {
                action = Some(Action::Reload);
            }
        });
        ui.text_input(&mut self.filter)
            .placeholder("搜索收藏夹")
            .w_fill();
        ui.row().gap(5).flex_wrap().children(|ui| {
            if ui
                .button("添加文件…")
                .small()
                .outline()
                .icon(IconName::Plus)
                .disabled(!available)
                .clicked()
            {
                ui.show_file_dialog(ADD_FILES, FileDialog::open_files());
            }
            if let Some(active) = active
                && ui
                    .button("收藏当前文件")
                    .small()
                    .ghost()
                    .icon(IconName::Star)
                    .disabled(!available)
                    .clicked()
            {
                action = Some(Action::Change(Change::Add {
                    folder: self.folder.clone(),
                    paths: vec![active.to_owned()],
                }));
            }
            if ui
                .button("新建收藏夹")
                .small()
                .ghost()
                .icon(IconName::Folder)
                .disabled(!available)
                .clicked()
            {
                action = Some(Action::Draft(Draft::Folder(String::new())));
            }
        });
        action
    }

    fn reload(&mut self) {
        let Some(path) = self.path.as_deref() else {
            return;
        };
        match store::load(path) {
            Ok(data) => {
                self.data = Some(data);
                self.error = None;
                self.reconcile_folder();
            }
            Err(error) => {
                self.data = None;
                self.error = Some(error);
            }
        }
    }

    fn apply(&mut self, change: Change) {
        let Some(path) = self.path.as_deref() else {
            return;
        };
        match store::update(path, change) {
            Ok(data) => {
                self.data = Some(data);
                self.draft = None;
                self.error = None;
                self.reconcile_folder();
            }
            Err(error) => self.error = Some(error),
        }
    }

    fn reconcile_folder(&mut self) {
        if let Some(id) = &self.folder
            && self
                .data
                .as_ref()
                .and_then(|data| store::find(&data.roots, id))
                .is_none()
        {
            self.folder = None;
        }
    }
}

fn rows(ui: &mut Ui<'_>, data: &Data, folder: Option<&str>, filter: &str) -> Option<Action> {
    let query = filter.trim().to_lowercase();
    let children = folder
        .and_then(|id| store::find(&data.roots, id))
        .map_or(&data.roots[..], Entry::entries);
    let mut matched = Vec::new();
    if query.is_empty() {
        matched.extend(children.iter());
    } else {
        search(&data.roots, &query, &mut matched);
    }
    let mut action = None;
    if matched.is_empty() {
        ui.text(if query.is_empty() {
            "此处还没有收藏。"
        } else {
            "没有匹配的收藏。"
        })
        .text_sm()
        .muted();
    }
    for item in matched {
        ui.key(item.id(), |ui| {
            ui.row().w_fill().gap(4).items_center().children(|ui| {
                let symbol = if matches!(item, Entry::Folder { .. }) {
                    IconName::Folder
                } else {
                    IconName::FileText
                };
                let button = ui.button(item.name()).small().ghost().icon(symbol);
                let button = if let Entry::File { path, .. } = item {
                    button.tooltip(path.to_string_lossy())
                } else {
                    button
                };
                if button.clicked() {
                    action = Some(match item {
                        Entry::File { path, .. } => Action::OpenFile(path.clone()),
                        Entry::Folder { .. } => Action::ShowFolder(Some(item.id().to_owned())),
                    });
                }
                ui.spacer();
                let more = ui
                    .button("收藏操作")
                    .icon(IconName::More)
                    .icon_only()
                    .small()
                    .ghost()
                    .tooltip("收藏操作")
                    .response();
                ui.dropdown_menu(&more).children(|ui| {
                    if ui.menu_item("重命名").clicked() {
                        action = Some(Action::Draft(Draft::Rename {
                            item: item.id().to_owned(),
                            name: item.name().into(),
                        }));
                    }
                    if ui.menu_item("移动到…").clicked() {
                        action = Some(Action::Draft(Draft::Move {
                            item: item.id().to_owned(),
                            folder: None,
                        }));
                    }
                    if ui.menu_item("移除收藏").danger().clicked() {
                        action = Some(Action::Draft(Draft::Delete {
                            item: item.id().to_owned(),
                            name: item.name().into(),
                        }));
                    }
                });
            });
        });
    }
    action
}

fn search<'a>(entries: &'a [Entry], query: &str, result: &mut Vec<&'a Entry>) {
    for item in entries {
        if item.name().to_lowercase().contains(query)
            || matches!(item, Entry::File { path, .. } if path.to_string_lossy().to_lowercase().contains(query))
        {
            result.push(item);
        }
        search(item.entries(), query, result);
    }
}

fn edit(ui: &mut Ui<'_>, draft: &mut Draft, data: &Data, current: Option<&str>) -> Option<Change> {
    ui.column().gap(4).children(|ui| match draft {
        Draft::Folder(name) | Draft::Rename { name, .. } => {
            let field = ui
                .text_input(name)
                .w_fill()
                .placeholder("名称")
                .autofocus()
                .response();
            let valid = !name.trim().is_empty();
            let ok = ui
                .button("确定")
                .small()
                .primary()
                .disabled(!valid)
                .clicked();
            if valid && (ok || field.submitted()) {
                Some(match draft {
                    Draft::Folder(name) => Change::CreateFolder {
                        folder: current.map(str::to_owned),
                        name: name.clone(),
                    },
                    Draft::Rename { item, name } => Change::Rename {
                        item: item.clone(),
                        name: name.clone(),
                    },
                    _ => unreachable!(),
                })
            } else {
                None
            }
        }
        Draft::Move { item, folder } => {
            let label = folder
                .as_deref()
                .and_then(|id| store::find(&data.roots, id))
                .map_or("收藏夹根目录", Entry::name);
            let anchor = ui
                .button(label)
                .icon_end(IconName::ChevronDown)
                .small()
                .outline()
                .response();
            ui.dropdown_menu(&anchor).children(|ui| {
                if ui.menu_item("收藏夹根目录").clicked() {
                    *folder = None;
                }
                destinations(ui, &data.roots, item, "", folder);
            });
            ui.button("移动收藏")
                .primary()
                .small()
                .clicked()
                .then(|| Change::Move {
                    item: item.clone(),
                    folder: folder.clone(),
                })
        }
        Draft::Delete { item, name } => {
            ui.text(format!("移除「{name}」的收藏？")).text_sm();
            ui.button("移除收藏")
                .danger()
                .small()
                .clicked()
                .then(|| Change::Delete(item.clone()))
        }
    })
}

fn destinations(
    ui: &mut Ui<'_>,
    list: &[Entry],
    omitted: &str,
    parent: &str,
    selection: &mut Option<String>,
) {
    for item in list {
        if matches!(item, Entry::Folder { .. }) && item.id() != omitted {
            let title = if parent.is_empty() {
                item.name().to_owned()
            } else {
                format!("{parent} / {}", item.name())
            };
            if ui.menu_item(&title).icon(IconName::Folder).clicked() {
                *selection = Some(item.id().to_owned());
            }
            destinations(ui, item.entries(), omitted, &title, selection);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::palette::ThemeName;
    use cpui::{App, Context, Offscreen};

    struct Browser {
        manager: Manager,
        opening: bool,
        selected: Option<PathBuf>,
    }

    impl App for Browser {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            if std::mem::take(&mut self.opening) {
                self.manager.open(ui);
            }
            if let Some(file) = self.manager.show(ui, None) {
                self.selected = Some(file);
            }
        }
    }

    #[test]
    fn favorites_opens_an_existing_entry_without_rewriting_the_legacy_file() {
        let area = tempfile::tempdir().unwrap();
        let path = area.path().join("favorites.json");
        let document = area.path().join("项目 笔记.md");
        let data = serde_json::json!({"schemaVersion":1,"roots":[{"type":"file","id":"f1","name":"先前收藏","path":document,"created_at":73}]});
        let bytes = serde_json::to_vec(&data).unwrap();
        std::fs::write(&path, &bytes).unwrap();
        let mut browser = Browser {
            manager: Manager {
                path: Some(path.clone()),
                ..Manager::default()
            },
            opening: true,
            selected: None,
        };
        let mut context = Context::new(ThemeName::ChenGuang.theme());
        let mut surface = Offscreen::new(900.0, 640.0, 1.0).unwrap();
        for _ in 0..4 {
            context.frame(&mut surface, &mut browser);
        }
        let bounds = context
            .accessibility()
            .nodes
            .iter()
            .find(|(_, node)| node.label() == Some("先前收藏"))
            .and_then(|(_, node)| node.bounds())
            .unwrap();
        context.input.pointer = Some((
            ((bounds.x0 + bounds.x1) * 0.5) as f32,
            ((bounds.y0 + bounds.y1) * 0.5) as f32,
        ));
        context.input.pressed = true;
        context.input.down = true;
        context.frame(&mut surface, &mut browser);
        context.input.down = false;
        context.input.released = true;
        context.frame(&mut surface, &mut browser);
        assert_eq!(browser.selected.as_deref(), Some(document.as_path()));
        assert_eq!(std::fs::read(path).unwrap(), bytes);
    }
}
