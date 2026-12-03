use cpui::{Color, CursorIcon, IconName, Key, Style, Ui, accesskit::Role};

use super::{Page, ThemeName};
use crate::{Palette, file_icons};

const GROUPS: &[(&str, &[(Page, &str, IconName)])] = &[
    (
        "外观",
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

pub(super) fn header(ui: &mut Ui<'_>, palette: Palette) -> bool {
    ui.container(Style::row().h(52).w_fill().px(20).gap(8).items_center())
        .children(|ui| {
            ui.image(file_icons::bitmap(
                "document.nb",
                false,
                false,
                palette.dark,
            ))
            .size(18, 18);
            ui.text("NoteBoard 设置")
                .font_semibold()
                .text_color(palette.heading);
            ui.spacer();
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
    let palette = theme.palette();
    let viewport = ui.window_size().0;
    let width = (viewport - 32.).min(880.) - 2.;
    let compact = viewport <= 760.;
    let inset = if compact {
        16.
    } else {
        (viewport * 0.03).clamp(16., 30.)
    };
    let font = ui.theme().font_size;
    let nav_width = (12.7 * font).min(width * 0.32);
    let direction = if compact {
        Style::column()
    } else {
        Style::row()
    };
    ui.container(direction.w_fill().h(height).gap(0))
        .children(|ui| {
            if compact {
                ui.scroll()
                    .focus_offscreen()
                    .flex_row()
                    .w_fill()
                    .h(52)
                    .p(8)
                    .gap(4)
                    .children(|ui| {
                        for &(_, entries) in GROUPS {
                            for &(target, label, icon) in entries {
                                let item_width = label_width(label, font) + 40.;
                                if nav_item(ui, label, icon, target == *page, item_width, palette) {
                                    *page = target;
                                }
                            }
                        }
                    });
                ui.container(Style::row().h(1).w_fill().bg(palette.border))
                    .children(|_| {});
            } else {
                ui.scroll()
                    .focus_offscreen()
                    .w(nav_width - 1.)
                    .h(height)
                    .px(8)
                    .py(14)
                    .gap(24)
                    .children(|ui| {
                        for &(group, entries) in GROUPS {
                            ui.column().w_fill().gap(5).children(|ui| {
                                ui.row().h(19).px(12).children(|ui| {
                                    ui.text(group)
                                        .text_size(font * 11. / 13.)
                                        .text_color(palette.faint);
                                });
                                for &(target, label, icon) in entries {
                                    if nav_item(
                                        ui,
                                        label,
                                        icon,
                                        target == *page,
                                        nav_width - 17.,
                                        palette,
                                    ) {
                                        *page = target;
                                    }
                                }
                            });
                        }
                    });
                ui.container(Style::column().w(1).h(height).bg(palette.border))
                    .children(|_| {});
            }
            let body_width = width - if compact { 0. } else { nav_width };
            let body_height = height - if compact { 53. } else { 0. };
            ui.key(*page as u8, |ui| {
                ui.scroll()
                    .focus_offscreen()
                    .w(body_width)
                    .h(body_height)
                    .bg(if palette.paper == palette.bar {
                        palette.paper.alpha(0.)
                    } else {
                        palette.paper
                    })
                    .children(|ui| {
                        ui.column()
                            .w(body_width)
                            .px(inset)
                            .py(if compact { 18. } else { 24. })
                            .gap(if *page == Page::Appearance { 21. } else { 12. })
                            .children(|ui| {
                                content(ui, *page, (body_width - 2. * inset).max(1.));
                            });
                    });
            });
        });
}

fn label_width(label: &str, size: f32) -> f32 {
    label
        .chars()
        .map(|c| if c.is_ascii() { size * 0.6 } else { size })
        .sum()
}

fn nav_item(
    ui: &mut Ui<'_>,
    label: &str,
    icon: IconName,
    selected: bool,
    width: f32,
    palette: Palette,
) -> bool {
    let fg = if selected {
        palette.accent_strong
    } else {
        palette.ink
    };
    let bg = if selected {
        palette.selected
    } else {
        Color::hex(0).alpha(0.)
    };
    let hit = ui
        .container(Style::stack().size(width, 36).rounded(5).bg(bg))
        .hover(|s| s.bg(if selected { bg } else { palette.hover }))
        .children(|ui| {
            ui.row()
                .w_fill()
                .h(36)
                .px(12)
                .items_center()
                .gap(8)
                .children(|ui| {
                    ui.icon(icon).size(14).text_color(fg);
                    let text = ui.text(label).text_color(fg);
                    if selected {
                        text.font_semibold();
                    }
                });
            ui.canvas(width, 36)
                .aria_role(Role::Button)
                .aria_label(label)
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
