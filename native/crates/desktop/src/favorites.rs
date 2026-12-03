mod layout;
mod store;

use cpui::{IconName, Ui};
use std::{
    collections::HashSet,
    path::{Path, PathBuf},
};
use store::{Change, Data, Entry};

pub(crate) const DIALOG: &str = "noteboard-favorites";
const ADD_FILES: &str = "favorites-select-files";

#[derive(Default)]
pub(crate) struct Manager {
    path: Option<PathBuf>,
    data: Option<Data>,
    folder: Option<String>,
    expanded: HashSet<String>,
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
    CancelDraft,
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
        if let Some(paths) = ui
            .file_dialog_result(ADD_FILES)
            .filter(|paths| !paths.is_empty())
        {
            self.apply(Change::Add {
                folder: self.folder.clone(),
                paths: paths.to_vec(),
            });
        }
        let (width, height) = layout::size(ui);
        let action = ui
            .dialog(DIALOG)
            .title("收藏夹")
            .frame(layout::WIDTH, layout::HEIGHT)
            .children(|ui| layout::show(self, ui, active, width, height))
            .flatten();
        match action {
            Some(Action::ShowFolder(folder)) => {
                if let Some((data, id)) = self.data.as_ref().zip(folder.as_deref()) {
                    layout::reveal_folder(&data.roots, id, &mut self.expanded);
                }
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
            Some(Action::CancelDraft) => {
                self.draft = None;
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
        if let Some(data) = &self.data {
            self.expanded
                .retain(|id| store::find(&data.roots, id).is_some());
        }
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
