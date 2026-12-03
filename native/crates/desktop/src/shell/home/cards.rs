use cpui::{Color, CursorIcon, Key, Style, Ui, accesskit::Role};

use crate::{Palette, app::home::NewDocument, file_icons};

use super::{Action, icons::Symbol};

const CARD_HEIGHT: f32 = 58.5;
const SHORT_CARD_HEIGHT: f32 = 53.2;
pub(super) const GRID_GAP: f32 = 12.0;

pub(super) fn grid_height(items: usize, columns: usize, compact: bool) -> f32 {
    let rows = items.div_ceil(columns);
    let (height, gap) = if compact {
        (SHORT_CARD_HEIGHT, 10.0)
    } else {
        (CARD_HEIGHT, GRID_GAP)
    };
    rows as f32 * height + rows.saturating_sub(1) as f32 * gap
}

pub(super) struct Colors {
    pub paper: Color,
    pub surface: Color,
    pub ink: Color,
    pub heading: Color,
    pub muted: Color,
    pub secondary: Color,
    pub accent: Color,
    pub border: Color,
    focus: Color,
    hover: Color,
    active: Color,
    shadow: Color,
    dark: bool,
    pub theme: usize,
}

impl From<Palette> for Colors {
    fn from(palette: Palette) -> Self {
        Self {
            paper: palette.paper,
            surface: palette.bar,
            ink: palette.ink,
            heading: palette.heading,
            muted: palette.faint,
            secondary: palette.muted,
            accent: palette.accent,
            border: palette.border,
            focus: palette.accent_strong,
            hover: palette.hover,
            active: palette.active,
            shadow: Color::hex(0).alpha(if palette.dark { 0.20 } else { 0.05 }),
            dark: palette.dark,
            theme: usize::from(palette.amber) + 2 * usize::from(palette.dark),
        }
    }
}

pub(super) struct ButtonLook {
    pub background: Color,
    pub border: Color,
    pub hover: Color,
    pub hover_border: Color,
    pub active: Color,
    pub shadow: Color,
    pub radius: f32,
}

impl Colors {
    pub fn button(&self, background: Color, radius: f32) -> ButtonLook {
        ButtonLook {
            background,
            border: self.border,
            hover: self.hover,
            hover_border: self.focus,
            active: self.active,
            shadow: self.shadow,
            radius,
        }
    }

    pub fn disclosure(&self, open: bool) -> ButtonLook {
        let mut look = self.button(self.surface, 8.0);
        if open {
            look.background = self.hover;
            look.border = self.focus;
        }
        look
    }

    pub fn history(&self) -> ButtonLook {
        let clear = self.paper.alpha(0.0);
        ButtonLook {
            background: clear,
            border: clear,
            hover: self.hover,
            hover_border: clear,
            active: self.active,
            shadow: clear,
            radius: 4.0,
        }
    }

    pub fn panel(&self) -> Style {
        Style::column()
            .w_fill()
            .p(12)
            .rounded(8)
            .bg(self.surface)
            .border(1, self.border)
            .shadow(2, 1, self.shadow)
    }
}

pub(super) fn button(
    ui: &mut Ui<'_>,
    label: &str,
    size: (f32, f32),
    look: ButtonLook,
    disabled: bool,
    contents: impl FnOnce(&mut Ui<'_>),
) -> bool {
    let (width, height) = size;
    // The canvas supplies a single focusable control over the card's ordinary CPUI content.
    let hit = ui
        .container(
            Style::stack()
                .size(width, height)
                .rounded(look.radius)
                .bg(look.background)
                .border(1, look.border)
                .shadow(2, 1, look.shadow)
                .opacity(if disabled { 0.55 } else { 1.0 }),
        )
        .disabled(disabled)
        .hover(|s| s.bg(look.hover).border(1, look.hover_border))
        .active(|s| s.bg(look.active))
        .children(|ui| {
            contents(ui);
            ui.canvas(width, height)
                .keys(&[Key::Enter, Key::Space])
                .rounded(look.radius)
                .aria_role(Role::Button)
                .aria_label(label)
                .paint(|_| {})
        });
    if hit.hovered() {
        ui.set_cursor(CursorIcon::Pointer);
    }
    !disabled
        && (hit.clicked()
            || ui.key_pressed_on(&hit, Key::Enter)
            || ui.key_pressed_on(&hit, Key::Space))
}

pub(super) fn new_grid(
    ui: &mut Ui<'_>,
    entries: &[NewDocument],
    width: f32,
    compact: bool,
    disabled: bool,
    pure_markdown: bool,
    colors: &Colors,
) -> Option<Action> {
    let gap = if compact { 10.0 } else { GRID_GAP };
    let card_width = (width - 2.0 * gap) / 3.0;
    let mut selected = None;
    ui.grid_cols(3).w(width).gap(gap).children(|ui| {
        for &entry in entries.iter().filter(|entry| entry.visible(pure_markdown)) {
            ui.key(entry.extension, |ui| {
                let label = entry.label();
                let icon_file = format!("file.{}", entry.extension);
                let is_clicked = card(
                    ui,
                    &label,
                    entry.description,
                    None,
                    card_width,
                    compact,
                    colors,
                    None,
                    disabled,
                    |ui, size| {
                        ui.image(file_icons::bitmap(&icon_file, false, false, colors.dark))
                            .size(size, size);
                    },
                );
                if is_clicked {
                    selected = Some(Action::New(entry));
                }
            });
        }
        if !compact
            && card(
                ui,
                "文本对比",
                "左右对照实时比对差异",
                None,
                card_width,
                false,
                colors,
                None,
                disabled,
                |ui, size| {
                    Symbol::Compare.show(ui, size, Color::hex(0x10b981), colors.theme);
                },
            )
        {
            selected = Some(Action::CompareText);
        }
    });
    selected
}

struct OpenCard {
    label: &'static str,
    description: &'static str,
    shortcut: Option<&'static str>,
    icon: Symbol,
    tint: u32,
    action: Action,
}

const OPEN_CARDS: [OpenCard; 4] = [
    OpenCard {
        label: "打开文件或文件夹",
        description: "粘贴路径或浏览本地内容",
        shortcut: Some("file.open"),
        icon: Symbol::FileSearch,
        tint: 0x3b82f6,
        action: Action::OpenFiles,
    },
    OpenCard {
        label: "打开文件夹",
        description: "载入本地文件夹",
        shortcut: Some("file.openFolder"),
        icon: Symbol::FolderOpen,
        tint: 0xeab308,
        action: Action::OpenFolder,
    },
    OpenCard {
        label: "打开收藏夹",
        description: "查看与整理收藏文件",
        shortcut: None,
        icon: Symbol::Star,
        tint: 0xf97316,
        action: Action::Favorites,
    },
    OpenCard {
        label: "打开暂存区",
        description: "恢复未保存或异常副本",
        shortcut: None,
        icon: Symbol::Archive,
        tint: 0x8b5cf6,
        action: Action::Staging,
    },
];

pub(super) fn open_grid(
    ui: &mut Ui<'_>,
    width: f32,
    disabled: bool,
    colors: &Colors,
    shortcut: impl Fn(&str) -> Option<String>,
) -> Option<Action> {
    let card_width = (width - GRID_GAP) * 0.5;
    let mut selected = None;
    ui.grid_cols(2).w(width).gap(GRID_GAP).children(|ui| {
        for entry in OPEN_CARDS {
            let key = entry.shortcut.and_then(&shortcut);
            if card(
                ui,
                entry.label,
                entry.description,
                key.as_deref(),
                card_width,
                false,
                colors,
                Some(Color::hex(entry.tint)),
                disabled,
                |ui, size| {
                    let color = if entry.tint == 0x3b82f6 {
                        colors.accent
                    } else {
                        Color::hex(entry.tint)
                    };
                    entry.icon.show(ui, size, color, colors.theme);
                },
            ) {
                selected = Some(entry.action);
            }
        }
    });
    selected
}

fn card(
    ui: &mut Ui<'_>,
    title: &str,
    description: &str,
    shortcut: Option<&str>,
    width: f32,
    compact: bool,
    colors: &Colors,
    tint: Option<Color>,
    disabled: bool,
    icon: impl FnOnce(&mut Ui<'_>, f32),
) -> bool {
    let (height, padding, gap) = if compact {
        (SHORT_CARD_HEIGHT, 13.0, 10.0)
    } else {
        (CARD_HEIGHT, 15.0, 12.0)
    };
    let (background, radius) = if compact {
        (colors.paper, 6.0)
    } else {
        (colors.surface, 8.0)
    };
    let mut look = colors.button(background, radius);
    if let Some(tint) = tint {
        let folder = tint == Color::hex(0xeab308);
        // These buttons always sit on the home background. Match CSS's alpha
        // compositing before drawing so the fill and its rounded border share
        // a single opaque corner mask.
        look.background = colors.paper.mix(tint, if folder { 0.04 } else { 0.05 });
        look.border = look.background.mix(tint, if folder { 0.16 } else { 0.18 });
        look.hover = colors.paper.mix(tint, if folder { 0.09 } else { 0.10 });
        look.hover_border = look.hover.mix(tint, if folder { 0.35 } else { 0.38 });
        look.active = colors.paper.mix(tint, 0.15);
    }
    if compact {
        look.shadow = colors.paper.alpha(0.0);
    }
    let icon_bg = tint.map_or(colors.paper, |c| {
        c.alpha(if c == Color::hex(0xeab308) {
            0.09
        } else {
            0.10
        })
    });
    let shortcut = shortcut.filter(|_| width >= 230.0);
    let button_background = look.background;

    button(ui, title, (width, height), look, disabled, |ui| {
        ui.row()
            .size(width, height)
            .px(padding)
            .gap(gap)
            .children(|ui| {
                if compact {
                    icon(ui, 16.0);
                } else {
                    ui.stack()
                        .size(32, 32)
                        .center()
                        .rounded(6)
                        .bg(icon_bg)
                        .children(|ui| icon(ui, 18.0));
                }
                ui.column()
                    .w_fill()
                    .min_w(0)
                    .gap(if compact { 0 } else { 2 })
                    .children(|ui| {
                        ui.text(title)
                            .text_size(if compact { 12 } else { 13 })
                            .font_medium()
                            .text_color(colors.ink)
                            .truncate()
                            .w_fill();
                        ui.text(description)
                            .text_size(if compact { 10 } else { 11 })
                            .text_color(colors.muted)
                            .truncate()
                            .w_fill();
                    });
                if let (Some(key), Some(tint)) = (shortcut, tint) {
                    let folder = tint == Color::hex(0xeab308);
                    let badge = button_background.mix(tint, if folder { 0.07 } else { 0.08 });
                    ui.row()
                        .h(22)
                        .px(6)
                        .rounded(4)
                        .bg(badge)
                        .border(1, badge.mix(tint, if folder { 0.20 } else { 0.22 }))
                        .children(|ui| {
                            ui.text(key).text_size(10).text_color(colors.secondary);
                        });
                }
            });
    })
}
