use super::{Colors, Desktop, PATH_DIALOG, activated, button};
use crate::{
    app::path_picker::{Browser, Picker, Request},
    file_icons,
};
use cpui::{IconName, Key, Style, Ui};
use std::path::PathBuf;

const TITLE: &str = "打开文件或文件夹";
const ROW: f32 = 34.;

enum Action {
    Read(Request),
    Open(Vec<PathBuf>),
    System(PathBuf),
    Back,
    Close,
}

impl Desktop {
    pub(super) fn home_path_dialog(&mut self, ui: &mut Ui<'_>) {
        let Some(mut picker) = self.home.picker.take() else {
            return;
        };
        let colors = Colors::new(self.theme.palette(), ui);
        let mut action = picker.poll().map(|path| Action::Open(vec![path]));
        let busy = picker.busy();
        if let Some(browser) = &mut picker.browser {
            let (w, h) = ui.window_size();
            let width = (w - 64.).clamp(320., 710.);
            let height = (h - 64.).clamp(286., 522.);
            ui.dialog(PATH_DIALOG)
                .title(TITLE)
                .frame(width, height)
                .children(|ui| {
                    ui.column().w_fill().h_fill().p(18).gap(10).children(|ui| {
                        ui.row()
                            .w_fill()
                            .h(28)
                            .gap(12)
                            .items_center()
                            .children(|ui| {
                                ui.heading(TITLE).text_size(17);
                                if width >= 570. {
                                    ui.text("单击选择，双击进入文件夹").text_size(12).muted();
                                }
                                ui.column().w_fill();
                                if ui
                                    .button("")
                                    .icon(IconName::Close)
                                    .aria_label("关闭")
                                    .ghost()
                                    .small()
                                    .clicked()
                                {
                                    action = Some(Action::Close);
                                }
                            });
                        let width = width - 38.;
                        let height = height - 164.;
                        ui.row().w_fill().gap(8).items_center().children(|ui| {
                            let parent = browser.directory.parent();
                            let up = ui
                                .button("")
                                .icon(IconName::ArrowUp)
                                .aria_label("上一级文件夹")
                                .outline()
                                .disabled(parent.is_none())
                                .response();
                            ui.tooltip(&up, "上一级文件夹");
                            if up.clicked()
                                && let Some(path) = parent
                            {
                                action = Some(Action::Read(Request::Enter(path.to_owned())));
                            }
                            let address = ui
                                .text_input(&mut browser.address)
                                .aria_label("浏览位置")
                                .w_fill()
                                .response();
                            if ui.button("前往").outline().clicked() || address.submitted() {
                                action = Some(Action::Read(Request::Go(browser.address.clone())));
                            }
                        });
                        let side = if width >= 438. { 136. } else { 0. };
                        ui.row().size(width, height).gap(12).children(|ui| {
                            if side > 0. {
                                show_locations(
                                    ui,
                                    &picker.locations,
                                    &colors,
                                    side - 12.,
                                    height,
                                    &mut action,
                                );
                            }
                            let size = (width - side, height);
                            ui.column().size(size.0, height).gap(8).children(|ui| {
                                let focus = std::mem::take(&mut picker.focus);
                                show_entries(ui, browser, &colors, size, focus, busy, &mut action);
                            });
                        });
                        ui.row().w_fill().items_center().gap(8).children(|ui| {
                            if width >= 480.
                                && ui.button("系统文件选择器…").small().ghost().clicked()
                            {
                                action = Some(Action::System(browser.directory.clone()));
                            }
                            if let Some(error) = &picker.error {
                                let danger = ui.theme().danger;
                                ui.text(error)
                                    .text_color(danger)
                                    .text_size(12)
                                    .w_fill()
                                    .truncate();
                            } else {
                                let n = browser.selected.len();
                                let status = if busy {
                                    "正在读取…".into()
                                } else if n > 0 {
                                    format!("已选择 {n} 项")
                                } else {
                                    "未选择时打开当前文件夹".into()
                                };
                                ui.text(status).muted().text_size(12).w_fill().truncate();
                            }
                            if ui.button("返回").outline().clicked() {
                                action = Some(Action::Back);
                            }
                            if ui.button("打开").primary().disabled(busy).clicked() {
                                action = Some(
                                    if browser.selected.is_empty()
                                        && browser.address != browser.directory.to_string_lossy()
                                    {
                                        Action::Read(Request::Open(browser.address.clone()))
                                    } else {
                                        Action::Open(browser.paths())
                                    },
                                );
                            }
                        });
                    });
                });
        } else {
            let root = self.tree.root.as_ref();
            ui.dialog(PATH_DIALOG).title(TITLE).children(|ui| {
                ui.column().w_fill().gap(14).children(|ui| {
                    ui.text("粘贴路径即可打开，也可以浏览本地文件或文件夹。")
                        .text_size(13)
                        .muted()
                        .w_fill();
                    let before = picker.input.clone();
                    let input = ui
                        .text_input(&mut picker.input)
                        .aria_label("文件或文件夹路径")
                        .placeholder(if cfg!(windows) {
                            r"C:\笔记\文档.md 或 C:\笔记"
                        } else {
                            "/home/笔记/文档.md 或 /home/笔记"
                        })
                        .w_fill()
                        .disabled(busy)
                        .response();
                    if std::mem::take(&mut picker.focus) {
                        ui.focus(&input);
                    }
                    if before != picker.input {
                        picker.error = None;
                    }
                    if let Some(error) = &picker.error {
                        let danger = ui.theme().danger;
                        ui.text(error).text_size(13).text_color(danger).w_fill();
                    }
                    ui.row().w_fill().justify_end().gap(8).children(|ui| {
                        let browse = ui.button("浏览").outline().disabled(busy).clicked();
                        let label = if busy { "正在读取…" } else { "打开" };
                        let submit = ui.button(label).primary().disabled(busy).clicked()
                            || input.submitted();
                        if browse || (submit && picker.input.trim().is_empty()) {
                            action = Some(Action::Read(Request::Browse {
                                input: picker.input.clone(),
                                root: root.cloned(),
                            }));
                        } else if submit {
                            action = Some(Action::Read(Request::Open(picker.input.clone())));
                        }
                    });
                });
            });
        }
        if !ui.is_dialog_open(PATH_DIALOG) {
            return;
        }
        match action {
            Some(Action::Read(request)) => {
                picker.request(request, self.tree.show_hidden, ui.waker())
            }
            Some(Action::Back) => {
                let input = std::mem::take(&mut picker.input);
                picker = Picker::new();
                picker.input = input;
            }
            Some(Action::Open(paths)) => {
                ui.close_dialog(PATH_DIALOG);
                self.open_paths(paths, ui);
                return;
            }
            Some(Action::System(path)) => {
                ui.close_dialog(PATH_DIALOG);
                self.prompt_files(ui, &path);
                return;
            }
            Some(Action::Close) => {
                ui.close_dialog(PATH_DIALOG);
                return;
            }
            None => {}
        }
        self.home.picker = Some(picker);
    }
}

fn show_locations(
    ui: &mut Ui<'_>,
    locations: &[(String, PathBuf)],
    colors: &Colors,
    width: f32,
    height: f32,
    action: &mut Option<Action>,
) {
    ui.scroll().w(width).h(height).gap(2).children(|ui| {
        for (label, path) in locations {
            let hit = button(ui, label, (width - 10., ROW), colors, false, |ui| {
                ui.row()
                    .size(width - 10., ROW)
                    .px(7)
                    .items_center()
                    .gap(8)
                    .children(|ui| {
                        if label.ends_with(':') {
                            ui.icon(IconName::HardDrive)
                                .size(16)
                                .text_color(colors.secondary);
                        } else {
                            ui.image(file_icons::bitmap(label, true, true, colors.dark))
                                .size(16, 16);
                        }
                        ui.text(label).text_size(13).w_fill().truncate();
                    });
            });
            ui.tooltip(&hit, path.display());
            if activated(ui, &hit) {
                *action = Some(Action::Read(Request::Enter(path.clone())));
            }
        }
    });
}

fn show_entries(
    ui: &mut Ui<'_>,
    browser: &mut Browser,
    colors: &Colors,
    (width, height): (f32, f32),
    focus: bool,
    busy: bool,
    action: &mut Option<Action>,
) {
    let before = browser.query.clone();
    let input = ui
        .text_input(&mut browser.query)
        .icon(IconName::Search)
        .aria_label("筛选当前文件夹")
        .placeholder("筛选当前文件夹")
        .w_fill()
        .response();
    if focus {
        ui.focus(&input);
    }
    let changed = before != browser.query;
    if changed {
        browser.filter();
    }
    let n = browser.visible.len();
    let height = height - 44.;
    if n == 0 {
        let text = if browser.query.trim().is_empty() {
            "此文件夹为空"
        } else {
            "没有匹配的文件或文件夹"
        };
        ui.row().size(width, height).center().children(|ui| {
            ui.text(text).muted();
        });
        return;
    }
    let mut clicked = None;
    let mut list_focus = false;
    let list = ui.key((&browser.directory, &browser.query), |ui| {
        ui.list(n).row_height(ROW).w(width).h(height).show(|ui, i| {
            let entry = &browser.entries[browser.visible[i]];
            let selected = browser.selected.contains(&i);
            let size = (width - 10., ROW);
            let hit = button(ui, &entry.name, size, colors, busy, |ui| {
                let mut style = Style::row()
                    .size(size.0, ROW)
                    .items_center()
                    .gap(9)
                    .px(8)
                    .rounded(6);
                if selected {
                    style = style.bg(colors.active);
                }
                ui.container(style).children(|ui| {
                    ui.image(file_icons::bitmap(
                        &entry.name,
                        entry.is_dir,
                        false,
                        colors.dark,
                    ))
                    .size(18, 18);
                    ui.text(&entry.name).w_fill().text_size(13).truncate();
                    if width > 280. {
                        ui.text(if entry.is_dir { "文件夹" } else { "文件" })
                            .text_size(12)
                            .muted();
                    }
                });
            });
            ui.tooltip(&hit, &entry.name);
            list_focus |= hit.focused();
            if !busy && (hit.double_clicked() || ui.key_pressed_on(&hit, Key::Enter)) {
                *action = Some(if entry.is_dir && hit.double_clicked() {
                    Action::Read(Request::Enter(entry.path.clone()))
                } else {
                    Action::Open(vec![entry.path.clone()])
                });
            } else if !busy && activated(ui, &hit) {
                clicked = Some(i);
            }
        })
    });
    if busy {
        return;
    }
    if let Some(row) = clicked {
        browser.select(row, ui.input().command, ui.input().shift);
        ui.focus(&input);
    }
    if (input.focused() || list_focus) && ui.input().preedit.is_empty() {
        let next = if ui.input().keys.contains(&Key::Down) {
            Some(browser.cursor.map_or(0, |i| (i + 1).min(n - 1)))
        } else if ui.input().keys.contains(&Key::Up) {
            Some(browser.cursor.map_or(n - 1, |i| i.saturating_sub(1)))
        } else {
            None
        };
        if let Some(i) = next {
            browser.select(i, false, ui.input().shift);
            ui.scroll_to_row(&list, i);
            ui.focus(&input);
        }
        if ui.input().keys.contains(&Key::Right)
            && browser.query.is_empty()
            && let Some(row) = browser.cursor
            && let entry = &browser.entries[browser.visible[row]]
            && entry.is_dir
        {
            *action = Some(Action::Read(Request::Enter(entry.path.clone())));
        }
    }
    if input.submitted() {
        *action = Some(Action::Open(
            if browser.selected.is_empty() && !browser.query.trim().is_empty() {
                vec![browser.entries[browser.visible[0]].path.clone()]
            } else {
                browser.paths()
            },
        ));
    }
}
