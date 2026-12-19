use cpui::{Button, Color, CursorIcon, Element, IconName, Key, Style, Ui, accesskit::Role};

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

#[derive(Default)]
pub(super) struct Navigation {
    active: Page,
    jump: Option<Page>,
    reveal: bool,
}

impl Navigation {
    pub(super) fn select(&mut self, page: Page) {
        self.active = page;
        self.jump = Some(page);
        self.reveal = true;
    }

    pub(super) fn reopen(&mut self) {
        self.select(self.active);
    }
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

pub(super) fn header(ui: &mut Ui<'_>, palette: Palette, nav: &mut Navigation) -> bool {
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
                let mut page = nav.active;
                if ui
                    .select(&mut page, &choices)
                    .aria_label("设置分区")
                    .changed()
                {
                    nav.select(page);
                }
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
    nav: &mut Navigation,
    height: f32,
    shortcut_chunks: usize,
    mut content: impl FnMut(&mut Ui<'_>, Page, usize, f32),
) {
    let p = theme.palette();
    let font = ui.theme().font_size;
    let layout = Layout::new(ui);
    ui.row().w_fill().h(height).gap(0).children(|ui| {
        if layout.nav > 0. {
            let reveal = std::mem::take(&mut nav.reveal);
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
                                let selected = target == nav.active;
                                let hit = nav_item(ui, label, icon, selected, layout.nav - 21., p);
                                if selected && reveal {
                                    ui.scroll_into_view(&hit);
                                }
                                if clicked(ui, &hit) {
                                    nav.select(target);
                                }
                            }
                        });
                    }
                });
            ui.container(Style::column().w(1).h(height).bg(p.border))
                .children(|_| {});
        }
        // The sidebar and the list share their order. A long shortcut section
        // spans several variable-height rows, all in the same scroll area.
        let rows: Vec<_> = GROUPS
            .iter()
            .flat_map(|(_, entries)| entries.iter())
            .flat_map(|&(page, title, _)| {
                let count = if page == Page::Shortcuts {
                    shortcut_chunks
                } else {
                    1
                };
                (0..count).map(move |chunk| (page, title, chunk))
            })
            .collect();
        ui.key("settings-content", |ui| {
            let inset = if layout.nav == 0. { 18. } else { 24. };
            let list = ui
                .list(rows.len())
                .style(Style::column().w(layout.body).h(height).bg(p.paper))
                .estimated_row_height(420)
                .row_key(|row| (rows[row].0 as u8, rows[row].2))
                .show(|ui, row| {
                    let (page, title, chunk) = rows[row];
                    let last = row + 1 == rows.len() || rows[row + 1].0 != page;
                    ui.column()
                        .w_fill()
                        .min_h(if page == Page::About { height } else { 0. })
                        .px(layout.inset)
                        .pt(if chunk == 0 { inset } else { 0. })
                        .pb(if last { inset } else { 0. })
                        .gap(20)
                        .children(|ui| {
                            if chunk == 0 {
                                ui.text(title)
                                    .text_size(font + 7.)
                                    .font_semibold()
                                    .text_color(p.heading);
                            }
                            content(ui, page, chunk, layout.content());
                        });
                });
            if let Some(target) = nav.jump.take() {
                let row = rows.iter().position(|r| r.0 == target).unwrap();
                ui.set_top_row(&list, row, 0);
                ui.request_repaint();
            } else {
                let (row, _) = ui.top_row(&list);
                if let Some(&(page, _, _)) = rows.get(row)
                    && page != nav.active
                {
                    nav.active = page;
                    nav.reveal = true;
                    ui.request_repaint();
                }
            }
        });
    });
}

/// The width of the control column on the right of a settings row.
pub(super) fn control_width(ui: &Ui<'_>) -> f32 {
    (ui.theme().font_size * 12. + 28.).min(content_width(ui) * 0.61)
}

/// A secondary action in the accent color and without a frame: plainly clickable, quieter than a
/// button. Leave it out, rather than greying it, when it has nothing to do.
pub(super) fn link<'u, 'a>(ui: &'u mut Ui<'a>, label: &str) -> Element<'u, 'a, Button> {
    let theme = ui.theme();
    let accent = theme.accent;
    ui.button(label).small().ghost().colors(
        accent.alpha(0.),
        accent.alpha(0.08),
        accent.alpha(0.14),
        accent,
        theme.accent_hover,
    )
}

/// A [`link`] for an action repeated on every row of a list: it stays grey until pointed at, so a
/// column of them does not turn the list blue.
pub(super) fn quiet_link<'u, 'a>(ui: &'u mut Ui<'a>, label: &str) -> Element<'u, 'a, Button> {
    let theme = ui.theme();
    let accent = theme.accent;
    ui.button(label).small().ghost().colors(
        accent.alpha(0.),
        accent.alpha(0.08),
        accent.alpha(0.14),
        theme.muted_foreground,
        accent,
    )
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
) -> cpui::Response {
    let fg = if selected { p.accent_strong } else { p.ink };
    let bg = if selected {
        p.selected
    } else {
        Color::hex(0).alpha(0.)
    };
    let height = ui.theme().font_size + 23.;
    ui.container(Style::stack().size(width, height).rounded(6).bg(bg))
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
                .aria_value(if selected { "当前分区" } else { "" })
                .keys(&[Key::Space, Key::Enter])
                .paint(|_| {})
        })
}

pub(super) fn clicked(ui: &mut Ui<'_>, hit: &cpui::Response) -> bool {
    if hit.hovered() {
        ui.set_cursor(CursorIcon::Pointer);
    }
    hit.clicked() || ui.key_pressed_on(hit, Key::Enter) || ui.key_pressed_on(hit, Key::Space)
}
