use cpui::{Color, CursorIcon, IconName, Key, Style, Ui, accesskit::Role};

use super::{Page, ThemeName};
use crate::{Palette, file_icons};

pub(super) const WIDTH: f32 = 880.;
pub(super) const HEADER: f32 = 50.;

const GROUPS: &[(&str, &[(Page, &str, IconName)])] = &[
    (
        "显示",
        &[
            (Page::Appearance, "外观主题", IconName::Palette),
            (Page::Typography, "排版与字体", IconName::Type),
        ],
    ),
    (
        "工作方式",
        &[
            (Page::Editor, "编辑器", IconName::FileCode),
            (Page::Shortcuts, "快捷键", IconName::Keyboard),
            (Page::Files, "文件与保存", IconName::Folder),
            (Page::Export, "导出", IconName::FileOpen),
        ],
    ),
    (
        "应用",
        &[
            (Page::Authoring, "AI 编写指南", IconName::FileText),
            (Page::About, "关于", IconName::Info),
        ],
    ),
];

struct Layout {
    nav: f32,
    body: f32,
    inset: f32,
}

impl Layout {
    fn new(ui: &Ui<'_>) -> Self {
        // CPUI reserves a 16 px margin and a 1 px frame on each side.
        let width = ((ui.window_size().0 - 32.).min(WIDTH) - 2.).max(1.);
        let sidebar = (ui.theme().font_size * 10. + 46.).round();
        let nav = if width >= sidebar + 520. { sidebar } else { 0. };
        let body = width - nav;
        let inset = (body * 0.047).round().clamp(14., 32.);
        Self { nav, body, inset }
    }

    fn content(&self) -> f32 {
        (self.body - 2. * self.inset).max(1.)
    }
}

pub(super) fn content_width(ui: &Ui<'_>) -> f32 {
    Layout::new(ui).content()
}

pub(super) fn header(ui: &mut Ui<'_>, palette: Palette, page: &mut Page) -> bool {
    let compact = Layout::new(ui).nav == 0.;
    ui.container(Style::row().h(HEADER).w_fill().px(18).gap(9).items_center())
        .children(|ui| {
            ui.image(file_icons::bitmap(
                "document.nb",
                false,
                false,
                palette.dark,
            ))
            .size(18, 18);
            let title = if ui.window_size().0 < 440. {
                "设置"
            } else {
                "NoteBoard 设置"
            };
            ui.text(title).font_semibold().text_color(palette.heading);
            ui.spacer();
            if compact {
                let choices: Vec<_> = GROUPS
                    .iter()
                    .flat_map(|(_, group)| group.iter().map(|&(page, label, _)| (page, label)))
                    .collect();
                ui.select(page, &choices).aria_label("设置页面");
            }
            ui.button("关闭")
                .icon(IconName::Close)
                .icon_only()
                .ghost()
                .metrics(28., 5., 5., 13., 15.)
                .tooltip("关闭")
                .clicked()
        })
}

pub(super) fn body(
    ui: &mut Ui<'_>,
    theme: ThemeName,
    page: &mut Page,
    height: f32,
    content: impl FnOnce(&mut Ui<'_>, Page, f32),
) {
    let p = theme.palette();
    let font = ui.theme().font_size;
    let layout = Layout::new(ui);
    ui.row().w_fill().h(height).gap(0).children(|ui| {
        if layout.nav > 0. {
            ui.scroll()
                .w(layout.nav - 1.)
                .h(height)
                .bg(p.paper.mix(p.hover, 0.43))
                .px(10)
                .py(20)
                .gap(22)
                .children(|ui| {
                    for &(group, entries) in GROUPS {
                        ui.column().w_fill().gap(3).children(|ui| {
                            ui.row().h(font + 10.).px(11).children(|ui| {
                                ui.text(group).text_size(font - 1.).text_color(p.muted);
                            });
                            for &(target, label, icon) in entries {
                                if nav_item(ui, label, icon, target == *page, layout.nav - 21., p) {
                                    *page = target;
                                }
                            }
                        });
                    }
                });
            ui.container(Style::column().w(1).h(height).bg(p.border))
                .children(|_| {});
        }
        let title = GROUPS
            .iter()
            .flat_map(|(_, entries)| entries.iter())
            .find(|(id, _, _)| id == page)
            .expect("registered settings page")
            .1;
        ui.key(*page as u8, |ui| {
            ui.scroll()
                .w(layout.body)
                .h(height)
                .bg(p.paper)
                .children(|ui| {
                    ui.column()
                        .w(layout.body)
                        .px(layout.inset)
                        .py(if layout.nav == 0. { 18. } else { 24. })
                        .gap(20)
                        .children(|ui| {
                            if layout.nav > 0. {
                                ui.text(title)
                                    .text_size(font + 7.)
                                    .font_semibold()
                                    .text_color(p.heading);
                            }
                            content(ui, *page, layout.content());
                        });
                });
        });
    });
}

pub(super) fn hint(ui: &mut Ui<'_>, text: &str) {
    let size = ui.theme().font_size - 1.;
    ui.text(text)
        .w_fill()
        .text_size(size)
        .line_height(size * 1.5)
        .muted();
}

pub(super) fn divider(ui: &mut Ui<'_>) {
    let color = ui.theme().border;
    ui.container(Style::row().h(1).w_fill().bg(color))
        .children(|_| {});
}

pub(super) fn section<R>(ui: &mut Ui<'_>, title: &str, body: impl FnOnce(&mut Ui<'_>) -> R) -> R {
    ui.column().w_fill().gap(8).children(|ui| {
        let size = ui.theme().font_size + 1.;
        ui.row().w_fill().items_center().gap(13).children(|ui| {
            ui.text(title).text_size(size).font_semibold();
            divider(ui);
        });
        ui.column().w_fill().gap(0).children(body)
    })
}

pub(super) fn row<R>(
    ui: &mut Ui<'_>,
    label: &str,
    help: &str,
    control: impl FnOnce(&mut Ui<'_>) -> R,
) -> R {
    ui.row()
        .w_fill()
        .items_center()
        .gap(16)
        .py(7)
        .children(|ui| {
            ui.column().w_fill().gap(3).children(|ui| {
                ui.text(label).w_fill();
                if !help.is_empty() {
                    hint(ui, help);
                }
            });
            control(ui)
        })
}

fn nav_item(
    ui: &mut Ui<'_>,
    label: &str,
    icon: IconName,
    selected: bool,
    width: f32,
    p: Palette,
) -> bool {
    let fg = if selected { p.accent_strong } else { p.ink };
    let bg = if selected {
        p.selected
    } else {
        Color::hex(0).alpha(0.)
    };
    let height = ui.theme().font_size + 23.;
    let hit = ui
        .container(Style::stack().size(width, height).rounded(6).bg(bg))
        .hover(|s| s.bg(if selected { bg } else { p.hover }))
        .children(|ui| {
            ui.row()
                .w_fill()
                .h(height)
                .px(11)
                .items_center()
                .gap(10)
                .children(|ui| {
                    ui.icon(icon)
                        .size(15)
                        .text_color(if selected { fg } else { p.muted });
                    let text = ui.text(label).text_color(fg);
                    if selected {
                        text.font_semibold();
                    }
                });
            ui.canvas(width, height)
                .aria_role(Role::Button)
                .aria_label(label)
                .aria_value(if selected { "当前页面" } else { "" })
                .keys(&[Key::Space, Key::Enter])
                .paint(|_| {})
        });
    clicked(ui, &hit)
}

pub(super) fn clicked(ui: &mut Ui<'_>, hit: &cpui::Response) -> bool {
    if hit.hovered() {
        ui.set_cursor(CursorIcon::Pointer);
    }
    hit.clicked() || ui.key_pressed_on(hit, Key::Enter) || ui.key_pressed_on(hit, Key::Space)
}
