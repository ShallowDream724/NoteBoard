mod cards;
mod horizon;
mod icons;
mod path_picker;

use cpui::{Align, IconName, Style, Ui};
use std::path::{Path, PathBuf};

use crate::{
    Palette,
    app::{
        Desktop, display_path,
        home::{MORE, NewDocument, PRIMARY, RecentItem},
    },
};

use cards::{Colors, activated, button, formats, tool, tool_fit};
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
        let colors = Colors::new(palette, ui);
        let mut action = None;
        let history = self.recent_history();
        let disabled = self.files.busy;
        let pure_markdown = self.preferences.values().editor.pure_markdown;
        let page_width = (width - if width < 620. { 32. } else { 72. }).clamp(144., 908.);
        let wide = page_width >= 660.;
        let gap = (page_width * 0.062).clamp(32., 56.);
        let rail = if wide {
            (page_width * 0.30).max(232.)
        } else {
            page_width
        };
        let main = if wide {
            page_width - rail - gap
        } else {
            page_width
        };
        // Keep the first action anchored when history expands.
        let inset = if wide {
            ((height - 580.) * 0.34).clamp(18., 108.)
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
                            separator(ui, &colors);
                            ui.column().h(if wide { 23 } else { 12 });
                            let columns = if wide {
                                Style::row().items_start().gap(gap)
                            } else {
                                Style::column().gap(18)
                            };
                            ui.container(columns.w(page_width)).children(|ui| {
                                ui.column().w(rail).children(|ui| {
                                    ui.row()
                                        .h(colors.size.len(34.))
                                        .pl(10)
                                        .w_fill()
                                        .items_center()
                                        .children(|ui| {
                                            title(ui, "新建", &colors);
                                            ui.column().w_fill();
                                            action =
                                                more_formats(ui, disabled, pure_markdown, &colors)
                                                    .or(action.take());
                                        });
                                    ui.column().h(5);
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
                                    ui.column().h(15);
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
                                    if !history.workspaces.is_empty() {
                                        history_group(
                                            ui,
                                            main,
                                            &history.workspaces,
                                            true,
                                            &colors,
                                            disabled,
                                            &mut action,
                                        );
                                        ui.column().h(20);
                                    }
                                    history_group(
                                        ui,
                                        main,
                                        &history.files,
                                        false,
                                        &colors,
                                        disabled,
                                        &mut action,
                                    );
                                    if history.files.is_empty() {
                                        empty_history(ui, main, wide, &colors);
                                    }
                                });
                            });
                        });
                    });
            });
        if let Some(action) = action {
            self.home_action(action, ui);
        }
    }

    pub(super) fn new_document_menu(&self, ui: &mut Ui<'_>) -> Option<Action> {
        let disabled = self.files.busy;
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
        self.home.picker = None;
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
        let colors = Colors::new(self.theme.palette(), ui);
        let width = (ui.window_size().0 - 96.0).clamp(144.0, 460.0);
        ui.dialog(FORMATS_DIALOG)
            .title("更多新建格式")
            .children(|ui| {
                action = formats(
                    ui,
                    MORE,
                    width,
                    false,
                    self.files.busy,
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
        if self.files.busy || ui.is_dialog_open(PATH_DIALOG) {
            return;
        }
        self.home.picker = Some(crate::app::path_picker::Picker::new());
        ui.open_dialog(PATH_DIALOG);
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
        let inline = width >= 416.;
        let panorama = width >= 660.;
        let header = if inline {
            Style::row()
                .items_center()
                .h(if panorama { 88 } else { 68 })
        } else {
            Style::column().gap(10).pb(16)
        };
        let z = colors.size;
        ui.container(header.w_fill()).children(|ui| {
            let edge = if panorama { 50. } else { 40. };
            ui.row().h(edge).items_center().gap(10).children(|ui| {
                ui.image(crate::file_icons::logo())
                    .size(edge, edge)
                    .alt("NoteBoard");
                ui.heading("NoteBoard")
                    .text_size(z.text(if panorama { 27. } else { 23. }))
                    .font_semibold()
                    .text_color(colors.heading);
            });
            if panorama {
                ui.column()
                    .w_fill()
                    .h(88)
                    .items_center()
                    .justify_end()
                    .children(|ui| {
                        horizon::show(ui, (width - 462.).min(420.), colors.theme);
                    });
            } else if inline {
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
                        .metrics(z.len(36.), 14., 8., z.font(13.), z.icon(16.))
                        .tooltip(tooltip);
                    let button = if matches!(next, Action::OpenFiles) {
                        button.primary()
                    } else {
                        button.outline().colors(
                            colors.paper,
                            colors.hover,
                            colors.active,
                            colors.ink,
                            colors.ink,
                        )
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

const TITLE_SIZE: f32 = 16.;

fn title(ui: &mut Ui<'_>, label: &str, colors: &Colors) {
    ui.text(label)
        .text_size(colors.size.text(TITLE_SIZE))
        .font_semibold()
        .truncate()
        .text_color(colors.heading);
}

fn more_formats(
    ui: &mut Ui<'_>,
    disabled: bool,
    pure_markdown: bool,
    colors: &Colors,
) -> Option<Action> {
    let z = colors.size;
    let trigger = ui
        .button("更多格式")
        .aria_label("更多格式新建")
        .ghost()
        .menu_chevron()
        .disabled(disabled)
        .metrics(z.len(28.), 9., 6., z.font(12.), z.icon(14.))
        .colors(
            colors.paper.alpha(0.),
            colors.hover,
            colors.active,
            colors.secondary,
            colors.ink,
        )
        .response();
    let width = (ui.window_size().0 - 32.).clamp(148., 260.);
    ui.popover(&trigger)
        .open_on_arrows()
        .compact()
        .w(width)
        .children(|ui| {
            let selected = formats(ui, MORE, width - 8., true, disabled, pure_markdown, colors);
            if selected.is_some() {
                ui.close_popover();
            }
            selected
        })
        .flatten()
}

fn history_group(
    ui: &mut Ui<'_>,
    width: f32,
    items: &[RecentItem<'_>],
    workspace: bool,
    colors: &Colors,
    disabled: bool,
    action: &mut Option<Action>,
) {
    let (label, limit) = if workspace {
        ("最近工作区", 2)
    } else {
        ("最近文件", 5)
    };
    ui.key(label, |ui| {
        let available = items.iter().filter(|row| !row.open).count();
        let open = ui
            .local("expanded", || None::<bool>)
            .unwrap_or(available > 0);
        let all = available == 0 || ui.local("all", || false);
        let expandable = available > 0 && items.len() > limit.min(available);
        let mut toggle = false;
        let mut change_extent = false;
        ui.row().w_fill().flex_wrap().items_center().children(|ui| {
            if items.is_empty() {
                ui.row()
                    .h(colors.size.len(34.))
                    .px(9)
                    .children(|ui| title(ui, label, colors));
            } else {
                toggle = history_summary(ui, label, open, colors);
            }
            if workspace && expandable && open {
                ui.column().w_fill();
                change_extent = history_extent(ui, label, all, colors);
            } else if !workspace {
                ui.column().w_fill();
                let fit = tool_fit(ui, "收藏夹", colors);
                if tool(
                    ui,
                    Symbol::Star,
                    "打开收藏夹",
                    "收藏夹",
                    fit,
                    disabled,
                    colors,
                ) {
                    *action = Some(Action::Favorites);
                }
                let fit = tool_fit(ui, "暂存区", colors);
                if tool(
                    ui,
                    Symbol::Archive,
                    "打开暂存区",
                    "暂存区",
                    fit,
                    disabled,
                    colors,
                ) {
                    *action = Some(Action::Staging);
                }
            }
        });
        if toggle {
            ui.local_mut("expanded", || None, |state| *state = Some(!open));
            ui.request_repaint();
        }
        if !open {
            return;
        }
        ui.column().h(6);
        let count = if all { items.len() } else { limit };
        let shown = items.iter().filter(|row| all || !row.open).take(count);
        let pair = workspace && width >= 436. && shown.clone().nth(1).is_some();
        let slot = if pair { (width - 10.) / 2. } else { width };
        if workspace {
            ui.grid_cols(if pair { 2 } else { 1 })
                .w(width)
                .gap(10)
                .children(|ui| {
                    for item in shown {
                        ui.column()
                            .w(slot)
                            .rounded(10)
                            .bg(colors.paper.mix(colors.hover, 0.64))
                            .children(|ui| {
                                recent_row(ui, slot, item.path, colors, disabled, action, true);
                            });
                    }
                });
        } else {
            for item in shown {
                recent_row(ui, slot, item.path, colors, disabled, action, false);
            }
        }
        if !workspace && expandable {
            ui.column().h(4);
            change_extent = history_extent(ui, label, all, colors);
        }
        if change_extent {
            ui.local_mut("all", || false, |show| *show = !all);
            ui.request_repaint();
        }
    });
}

fn history_extent(ui: &mut Ui<'_>, label: &str, all: bool, colors: &Colors) -> bool {
    let z = colors.size;
    let text = if all { "显示更少" } else { "查看全部" };
    ui.button(text)
        .aria_label(format!("{text}{label}"))
        .ghost()
        .metrics(z.len(28.), 9., 6., z.font(12.), z.icon(14.))
        .colors(
            colors.paper.alpha(0.),
            colors.hover,
            colors.active,
            colors.secondary,
            colors.ink,
        )
        .clicked()
}

fn history_summary(ui: &mut Ui<'_>, label: &str, open: bool, colors: &Colors) -> bool {
    let z = colors.size;
    let (pad, gap, icon, height) = (9., 7., z.icon(14.), z.len(34.));
    let text = z.width(ui, TITLE_SIZE, cpui::FontWeight::SEMIBOLD, label);
    let width = text + 2. * pad + gap + icon;
    let hit = button(ui, label, (width, height), colors, false, |ui| {
        ui.row()
            .size(width, height)
            .px(pad)
            .gap(gap)
            .items_center()
            .children(|ui| {
                title(ui, label, colors);
                super::disclosure::indicator(ui, open, icon, colors.secondary);
            });
    });
    activated(ui, &hit)
}

fn empty_history(ui: &mut Ui<'_>, width: f32, wide: bool, colors: &Colors) {
    let z = colors.size;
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
                .size(z.icon(32.))
                .text_color(colors.accent);
            ui.column().h(3);
            ui.text("拖入文件或文件夹")
                .text_size(z.text(14.))
                .font_medium()
                .text_color(colors.ink);
            ui.text("最近打开的文件会显示在这里")
                .text_size(z.text(12.))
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
    let z = colors.size;
    ui.key((workspace, path), |ui| {
        let h = z.rows(if workspace { 64. } else { 54. }, 2);
        ui.row()
            .size(width, h)
            .gap(4)
            .items_center()
            .children(|ui| {
                let close = z.len(26.);
                let slot = (width - close - 4.).max(1.);
                let hit = button(ui, &title, (slot, h), colors, disabled, |ui| {
                    ui.row()
                        .size(slot, h)
                        .items_center()
                        .px(if workspace { 13 } else { 10 })
                        .gap(12)
                        .children(|ui| {
                            ui.image(crate::file_icons::bitmap(
                                &title,
                                workspace,
                                false,
                                colors.dark,
                            ))
                            .size(
                                z.icon(if workspace { 28. } else { 23. }),
                                z.icon(if workspace { 28. } else { 23. }),
                            );
                            ui.column().w_fill().min_w(0).gap(2).children(|ui| {
                                ui.text(&title)
                                    .text_size(z.text(14.))
                                    .font_medium()
                                    .text_color(colors.ink)
                                    .w_fill()
                                    .truncate();
                                ui.text(&directory)
                                    .text_size(z.text(12.))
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
                    .metrics(close, 0., 6., z.font(12.), z.icon(13.))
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
