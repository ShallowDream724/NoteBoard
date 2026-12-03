use std::{collections::HashSet, path::Path};

use cpui::{
    Color, CursorIcon, FileDialog, IconName, Key, Response, Style, Theme, Ui, accesskit::Role,
};

use super::{
    ADD_FILES, Action, DIALOG, Draft, Manager, edit, search,
    store::{self, Change, Data, Entry},
};
use crate::file_icons;

pub(super) const WIDTH: f32 = 860.;
pub(super) const HEIGHT: f32 = 600.;
const HEADER_HEIGHT: f32 = 48.;
const SIDEBAR_WIDTH: f32 = 250.;
const STAR: Color = Color::hex(0xf97316);

pub(super) fn size(ui: &Ui<'_>) -> (f32, f32) {
    let (width, height) = ui.window_size();
    (
        (width - 34.).clamp(0., WIDTH - 2.),
        (height - 34.).clamp(0., HEIGHT - 2.),
    )
}

pub(super) fn show(
    manager: &mut Manager,
    ui: &mut Ui<'_>,
    active: Option<&Path>,
    width: f32,
    height: f32,
) -> Option<Action> {
    let theme = ui.theme();
    ui.row()
        .w_fill()
        .h(HEADER_HEIGHT)
        .px(18)
        .gap(8)
        .items_center()
        .children(|ui| {
            ui.icon(IconName::Star).size(17).text_color(STAR);
            ui.text("收藏夹").text_size(15).font_semibold();
            ui.spacer();
            if icon_button(ui, "关闭", IconName::Close, theme.muted_foreground).clicked() {
                ui.close_dialog(DIALOG);
            }
        });
    divider(ui, theme.border);

    let remaining = (height - HEADER_HEIGHT - 1.).max(0.);
    let stacked = width < 520.;
    let sidebar_width = if stacked {
        width
    } else {
        SIDEBAR_WIDTH.min(width * 0.36)
    };
    let sidebar_height = if stacked {
        (remaining * 0.34).clamp(104., 138.).min(remaining * 0.5)
    } else {
        remaining
    };
    let style = if stacked {
        Style::column()
    } else {
        Style::row()
    };
    ui.container(style.size(width, remaining).gap(0))
        .children(|ui| {
            let navigation = sidebar(manager, ui, sidebar_width, sidebar_height, theme);
            let (content_width, content_height) = if stacked {
                divider(ui, theme.border);
                (width, remaining - sidebar_height - 1.)
            } else {
                ui.column()
                    .w(1)
                    .h(remaining)
                    .bg(theme.border)
                    .children(|_| {});
                (width - sidebar_width - 1., remaining)
            };
            content(manager, ui, active, content_width, content_height, theme)
                .or(navigation)
                .or_else(|| ui.key_pressed(Key::F5).then_some(Action::Reload))
        })
}

fn divider(ui: &mut Ui<'_>, color: Color) {
    ui.row().w_fill().h(1).bg(color).children(|_| {});
}

fn sidebar(
    manager: &mut Manager,
    ui: &mut Ui<'_>,
    width: f32,
    height: f32,
    theme: Theme,
) -> Option<Action> {
    ui.column()
        .size(width, height)
        .px(10)
        .py(12)
        .gap(10)
        .children(|ui| {
            ui.text_input(&mut manager.filter)
                .placeholder("搜索")
                .icon(IconName::Search)
                .clearable()
                .w_fill();
            ui.key("favorite-folders", |ui| {
                ui.scroll()
                    .w_fill()
                    .h_fill()
                    .gap(2)
                    .focus_offscreen()
                    .children(|ui| {
                        let row_width = (width - 20.).max(0.);
                        let mut action = None;
                        if directory(
                            ui,
                            "收藏夹",
                            None,
                            manager.folder.is_none(),
                            0.,
                            row_width,
                            theme,
                        )
                        .0
                        {
                            action = Some(Action::ShowFolder(None));
                        }
                        if let Some(data) = &manager.data {
                            action = folders(
                                ui,
                                &data.roots,
                                manager.folder.as_deref(),
                                &mut manager.expanded,
                                16.,
                                row_width,
                                theme,
                            )
                            .or(action);
                        }
                        action
                    })
            })
        })
}

fn folders(
    ui: &mut Ui<'_>,
    entries: &[Entry],
    selected: Option<&str>,
    expanded: &mut HashSet<String>,
    indent: f32,
    width: f32,
    theme: Theme,
) -> Option<Action> {
    let mut action = None;
    for entry in entries {
        let Entry::Folder {
            children, id, name, ..
        } = entry
        else {
            continue;
        };
        ui.key(id, |ui| {
            let has_children = children
                .iter()
                .any(|child| matches!(child, Entry::Folder { .. }));
            let is_open = expanded.contains(id);
            let disclosure = has_children.then_some(is_open);
            let (open_folder, toggle) = directory(
                ui,
                name,
                Some(disclosure),
                selected == Some(id),
                indent,
                width,
                theme,
            );
            if open_folder {
                action = Some(Action::ShowFolder(Some(id.clone())));
            }
            if toggle {
                if is_open {
                    expanded.remove(id);
                } else {
                    expanded.insert(id.clone());
                }
                ui.request_repaint();
            }
            if is_open {
                action = folders(ui, children, selected, expanded, indent + 14., width, theme)
                    .or(action.take());
            }
        });
    }
    action
}

pub(super) fn reveal_folder(entries: &[Entry], id: &str, expanded: &mut HashSet<String>) -> bool {
    entries.iter().any(|entry| {
        if entry.id() == id {
            true
        } else if reveal_folder(entry.entries(), id, expanded) {
            expanded.insert(entry.id().to_owned());
            true
        } else {
            false
        }
    })
}

fn directory(
    ui: &mut Ui<'_>,
    label: &str,
    folder: Option<Option<bool>>,
    selected: bool,
    indent: f32,
    width: f32,
    theme: Theme,
) -> (bool, bool) {
    let inset = indent.min(width * 0.35);
    let fg = if selected {
        theme.accent
    } else {
        theme.foreground
    };
    let bg = if selected {
        theme.selection
    } else {
        Color::hex(0).alpha(0.)
    };
    ui.container(
        Style::row()
            .size(width, 34)
            .px(8)
            .gap(0)
            .rounded(6)
            .bg(bg)
            .items_center(),
    )
    .hover(|s| s.bg(if selected { bg } else { theme.muted }))
    .children(|ui| {
        ui.row().w(inset).children(|_| {});
        let toggled = match folder {
            Some(Some(open)) => {
                let (icon, verb) = if open {
                    (IconName::ChevronDown, "收起")
                } else {
                    (IconName::ChevronRight, "展开")
                };
                let text = format!("{verb}{label}");
                ui.button(&text)
                    .icon_only()
                    .icon(icon)
                    .ghost()
                    .w(16)
                    .metrics(26., 1., 4., 12., 12.)
                    .tooltip(&text)
                    .clicked()
            }
            Some(None) => {
                ui.row().w(16).children(|_| {});
                false
            }
            None => false,
        };
        let width = (width - 16. - inset - if folder.is_some() { 16. } else { 0. }).max(0.);
        let hit = ui.container(Style::stack().size(width, 34)).children(|ui| {
            ui.row()
                .size(width, 34)
                .gap(6)
                .items_center()
                .children(|ui| {
                    if folder.is_some() {
                        ui.image(file_icons::bitmap(label, true, selected, theme.is_dark()))
                            .size(14, 14);
                    } else {
                        ui.icon(IconName::Star).size(14).text_color(STAR);
                    }
                    let text = ui
                        .text(label)
                        .text_size(13)
                        .text_color(fg)
                        .truncate()
                        .w_fill();
                    if selected {
                        text.font_semibold();
                    }
                });
            target(ui, label, width, 34., None)
        });
        (clicked(ui, &hit), toggled)
    })
}

fn content(
    manager: &mut Manager,
    ui: &mut Ui<'_>,
    active: Option<&Path>,
    width: f32,
    height: f32,
    theme: Theme,
) -> Option<Action> {
    let query = manager.filter.trim().to_lowercase();
    let searching = !query.is_empty();
    let folder = manager.data.as_ref().and_then(|data| {
        manager
            .folder
            .as_deref()
            .and_then(|id| store::find(&data.roots, id))
    });
    let compact = width < 350. && !searching;
    let toolbar_height = if compact { 78. } else { 55. };
    let toolbar = if compact {
        Style::column().justify_center()
    } else {
        Style::row().items_center()
    };
    ui.column()
        .size(width, height.max(0.))
        .gap(0)
        .when(theme.background != theme.surface, |pane| {
            pane.bg(theme.background)
        })
        .children(|ui| {
            let action = ui
                .container(toolbar.size(width, toolbar_height).px(18).gap(8))
                .children(|ui| {
                    heading(ui, folder, searching, theme);
                    if searching {
                        None
                    } else {
                        controls(
                            ui,
                            manager.folder.as_deref(),
                            active,
                            width,
                            manager.data.is_some(),
                            theme,
                        )
                    }
                });
            divider(ui, theme.border);
            let action = edit_panel(
                ui,
                theme,
                manager.data.as_ref().zip(manager.draft.as_mut()),
                manager.folder.as_deref(),
                manager.error.as_deref(),
            )
            .or(action);
            let item_width = (width - 24.).max(0.);
            ui.key(manager.folder.as_deref(), |ui| {
                ui.scroll()
                    .w_fill()
                    .h_fill()
                    .px(12)
                    .py(8)
                    .gap(4)
                    .focus_offscreen()
                    .children(|ui| {
                        let mut action = action;
                        if let Some(data) = &manager.data {
                            let items = if searching {
                                let mut matched = Vec::new();
                                search(&data.roots, &query, &mut matched);
                                matched
                            } else {
                                folder
                                    .map_or(&data.roots[..], Entry::entries)
                                    .iter()
                                    .collect()
                            };
                            if items.is_empty() {
                                ui.column()
                                    .w_fill()
                                    .h(190)
                                    .items_center()
                                    .justify_center()
                                    .children(|ui| {
                                        ui.text(if searching {
                                            "未找到匹配的收藏项"
                                        } else if folder.is_some() {
                                            "此文件夹为空"
                                        } else {
                                            "暂无收藏内容"
                                        })
                                        .text_sm()
                                        .muted();
                                    });
                            }
                            for entry in items {
                                let result =
                                    ui.key(entry.id(), |ui| item(ui, entry, item_width, theme));
                                action = result.or(action);
                            }
                        }
                        action
                    })
            })
        })
}

fn edit_panel(
    ui: &mut Ui<'_>,
    theme: Theme,
    draft: Option<(&Data, &mut Draft)>,
    folder: Option<&str>,
    error: Option<&str>,
) -> Option<Action> {
    let retry = error.is_some_and(|error| {
        ui.row()
            .w_fill()
            .px(12)
            .py(6)
            .gap(8)
            .items_center()
            .children(|ui| {
                ui.text(error).text_sm().text_color(theme.danger).w_fill();
                ui.button("重试").ghost().small().clicked()
            })
    });
    let edit = draft.and_then(|(data, draft)| {
        let action = ui
            .column()
            .w_fill()
            .gap(4)
            .p(8)
            .bg(theme.surface)
            .children(|ui| {
                let change = edit(ui, draft, data, folder);
                if ui.button("取消操作").ghost().small().clicked() {
                    Some(Action::CancelDraft)
                } else {
                    change.map(Action::Change)
                }
            });
        divider(ui, theme.border);
        action
    });
    edit.or_else(|| retry.then_some(Action::Reload))
}

fn heading(ui: &mut Ui<'_>, folder: Option<&Entry>, searching: bool, theme: Theme) {
    ui.row()
        .w_fill()
        .h(32)
        .items_center()
        .gap(6)
        .children(|ui| {
            let label = if searching {
                "搜索结果"
            } else if let Some(folder) = folder {
                ui.image(file_icons::bitmap(
                    folder.name(),
                    true,
                    false,
                    theme.is_dark(),
                ))
                .size(16, 16);
                folder.name()
            } else {
                ui.icon(IconName::Star).size(16).text_color(STAR);
                "收藏夹"
            };
            ui.text(label)
                .font_semibold()
                .text_size(14)
                .truncate()
                .w_fill();
        });
}

fn controls(
    ui: &mut Ui<'_>,
    folder: Option<&str>,
    active: Option<&Path>,
    width: f32,
    available: bool,
    theme: Theme,
) -> Option<Action> {
    ui.row().items_center().gap(8).children(|ui| {
        let icon_only = width < 300.;
        let add = ui
            .button("添加收藏")
            .icon(IconName::FilePlus)
            .outline()
            .metrics(30., 9., 6., 12., 13.)
            .disabled(!available);
        let add = if icon_only {
            add.icon_only().tooltip("添加收藏")
        } else {
            add
        };
        if add.clicked() {
            ui.show_file_dialog(ADD_FILES, FileDialog::open_files());
        }
        let create = ui
            .button("添加文件夹")
            .icon(IconName::FolderPlus)
            .outline()
            .metrics(30., 9., 6., 12., 13.)
            .disabled(!available);
        let create = if icon_only {
            create.icon_only().tooltip("添加文件夹")
        } else {
            create
        };
        if create.clicked() {
            return Some(Action::Draft(Draft::Folder(String::new())));
        }
        if let Some(active) = active
            && available
            && icon_button(ui, "收藏当前文件", IconName::Star, theme.muted_foreground).clicked()
        {
            return Some(Action::Change(Change::Add {
                folder: folder.map(str::to_owned),
                paths: vec![active.to_owned()],
            }));
        }
        None
    })
}

fn item(ui: &mut Ui<'_>, entry: &Entry, width: f32, theme: Theme) -> Option<Action> {
    let path = match entry {
        Entry::File { path, .. } => Some(path.to_string_lossy()),
        Entry::Folder { .. } => None,
    };
    let height = if path.is_some() { 56. } else { 42. };
    ui.container(
        Style::row()
            .size(width, height)
            .px(10)
            .gap(0)
            .items_center()
            .border(1, theme.border)
            .rounded(6),
    )
    .hover(|s| s.bg(theme.muted))
    .children(|ui| {
        let text_width = (width - 106.).max(0.);
        let hit = ui
            .container(Style::stack().size(text_width, height - 2.))
            .children(|ui| {
                ui.row()
                    .size(text_width, height - 2.)
                    .items_center()
                    .gap(8)
                    .children(|ui| {
                        let icon_path = path.as_deref().unwrap_or_else(|| entry.name());
                        ui.image(file_icons::bitmap(
                            icon_path,
                            path.is_none(),
                            false,
                            theme.is_dark(),
                        ))
                        .size(18, 18);
                        ui.column().w_fill().gap(0).children(|ui| {
                            ui.text(entry.name()).text_size(13).truncate().w_fill();
                            if let Some(path) = &path {
                                ui.text(path).text_size(11).muted().truncate().w_fill();
                            }
                        });
                    });
                target(ui, entry.name(), text_width, height - 2., path.as_deref())
            });
        if icon_button(ui, "移动到…", IconName::FolderOpen, theme.muted_foreground).clicked() {
            Some(Action::Draft(Draft::Move {
                item: entry.id().into(),
                folder: None,
            }))
        } else if icon_button(ui, "重命名", IconName::Edit, theme.muted_foreground).clicked() {
            Some(Action::Draft(Draft::Rename {
                item: entry.id().into(),
                name: entry.name().into(),
            }))
        } else if icon_button(ui, "移除收藏", IconName::Close, theme.danger).clicked() {
            Some(Action::Draft(Draft::Delete {
                item: entry.id().into(),
                name: entry.name().into(),
            }))
        } else if clicked(ui, &hit) {
            Some(match entry {
                Entry::File { path, .. } => Action::OpenFile(path.clone()),
                Entry::Folder { .. } => Action::ShowFolder(Some(entry.id().into())),
            })
        } else {
            None
        }
    })
}

fn target(
    ui: &mut Ui<'_>,
    label: &str,
    width: f32,
    height: f32,
    tooltip: Option<&str>,
) -> Response {
    let hit = ui
        .canvas(width, height)
        .aria_role(Role::Button)
        .aria_label(label)
        .keys(&[Key::Enter, Key::Space])
        .paint(|_| {});
    if let Some(tooltip) = tooltip {
        ui.tooltip(&hit, tooltip);
    }
    hit
}

fn clicked(ui: &mut Ui<'_>, hit: &Response) -> bool {
    if hit.hovered() {
        ui.set_cursor(CursorIcon::Pointer);
    }
    hit.clicked() || ui.key_pressed_on(hit, Key::Enter) || ui.key_pressed_on(hit, Key::Space)
}

fn icon_button(ui: &mut Ui<'_>, label: &str, icon: IconName, color: Color) -> Response {
    let theme = ui.theme();
    ui.button(label)
        .icon(icon)
        .icon_only()
        .ghost()
        .metrics(28., 5., 5., 12., 14.)
        .colors(
            Color::hex(0).alpha(0.),
            theme.secondary,
            theme.selection,
            color,
            color,
        )
        .tooltip(label)
        .response()
}
