use std::sync::OnceLock;

use cpui::{Bitmap, Color, IconName, Key, Style, Ui, accesskit::Role};
use noteboard_settings::Settings;

use super::{SETTING_THEMES, ThemeName, choice, layout};
use crate::Palette;

struct Preview {
    id: &'static str,
    title: &'static str,
    description: &'static str,
    png: &'static [u8],
    bitmap: OnceLock<Bitmap>,
}

impl Preview {
    const fn new(
        id: &'static str,
        title: &'static str,
        description: &'static str,
        png: &'static [u8],
    ) -> Self {
        Self {
            id,
            title,
            description,
            png,
            bitmap: OnceLock::new(),
        }
    }
}

// The artwork is the decorative part of the original theme card. Labels, selection
// and keyboard interaction are native controls, including for large UI fonts.
static PREVIEWS: [Preview; 4] = [
    Preview::new(
        "chen-guang",
        "晨光",
        "明亮蓝调",
        include_bytes!("../../assets/themes/theme-chen-guang.png"),
    ),
    Preview::new(
        "hu-po",
        "琥珀",
        "暖纸与赤陶",
        include_bytes!("../../assets/themes/theme-hu-po.png"),
    ),
    Preview::new(
        "mo-ye",
        "墨夜",
        "深蓝夜色",
        include_bytes!("../../assets/themes/theme-mo-ye.png"),
    ),
    Preview::new(
        "system",
        "跟随系统",
        "",
        include_bytes!("../../assets/themes/theme-system.png"),
    ),
];

pub(super) fn show(ui: &mut Ui<'_>, settings: &mut Settings, theme: ThemeName, width: f32) {
    let p = theme.palette();
    let font = ui.theme().font_size;
    ui.column().gap(9).children(|ui| {
        ui.text("外观主题")
            .text_size(font * 1.38)
            .font_semibold()
            .text_color(p.heading);
        ui.text("选择适合你的阅读与书写配色。")
            .text_size(font * 0.92)
            .text_color(p.muted);
    });
    let resolved = match theme {
        ThemeName::ChenGuang => "当前为晨光",
        ThemeName::HuPo => "当前为琥珀",
        ThemeName::MoYe => "当前为墨夜",
    };
    let columns = if width >= 456. { 2 } else { 1 };
    let card_width = (width - 16. * (columns - 1) as f32) / columns as f32;
    ui.column().w_fill().gap(16).children(|ui| {
        for row in PREVIEWS.chunks(columns) {
            ui.row().w_fill().gap(16).children(|ui| {
                for item in row {
                    let selected = settings.appearance.theme_mode == item.id;
                    if card(ui, item, resolved, selected, card_width, p) {
                        settings.appearance.theme_mode = item.id.to_owned();
                    }
                }
            });
        }
    });
    if settings.appearance.theme_mode == "system" {
        choice(
            ui,
            "系统浅色时",
            &mut settings.appearance.system_light_theme,
            &SETTING_THEMES,
        );
        choice(
            ui,
            "系统深色时",
            &mut settings.appearance.system_dark_theme,
            &SETTING_THEMES,
        );
    }
}

fn card(
    ui: &mut Ui<'_>,
    item: &'static Preview,
    resolved: &str,
    selected: bool,
    width: f32,
    p: Palette,
) -> bool {
    let font = ui.theme().font_size;
    let height = 138. + 32. + font * 2.75;
    let border = if selected { p.accent } else { p.border };
    let stroke = if selected { 2. } else { 1. };
    let image = item
        .bitmap
        .get_or_init(|| Bitmap::from_png(item.png).expect("built-in theme preview PNG"));
    let hit = ui
        .container(
            Style::stack()
                .size(width, height)
                .overflow_hidden()
                .rounded(12)
                .bg(p.bar)
                .border(stroke, border),
        )
        .hover(|s| s.border(stroke, p.accent_strong))
        .children(|ui| {
            ui.column().w_fill().p(stroke).gap(0).children(|ui| {
                ui.image(image).size((width - 2. * stroke).max(1.), 137.);
                ui.container(Style::row().w_fill().h(1).bg(p.border))
                    .children(|_| {});
                ui.row()
                    .w_fill()
                    .px(15)
                    .py(13)
                    .items_center()
                    .children(|ui| {
                        ui.column().gap(4).children(|ui| {
                            ui.row().gap(6).items_center().children(|ui| {
                                ui.text(item.title).font_semibold().text_color(p.heading);
                                if item.id == "system" {
                                    ui.icon(IconName::Monitor).size(13).text_color(p.faint);
                                }
                            });
                            ui.text(if item.id == "system" {
                                resolved
                            } else {
                                item.description
                            })
                            .text_size(font * 11. / 13.)
                            .text_color(p.muted);
                        });
                        ui.spacer();
                        ui.container(
                            Style::row()
                                .size(19, 19)
                                .rounded(10)
                                .border(1, border)
                                .items_center()
                                .justify_center()
                                .bg(if selected { p.accent } else { p.bar }),
                        )
                        .children(|ui| {
                            if selected {
                                ui.icon(IconName::Check)
                                    .size(13)
                                    .text_color(Color::hex(0xffffff));
                            }
                        });
                    });
            });
            ui.canvas(width, height)
                .keys(&[Key::Enter, Key::Space])
                .aria_role(Role::Button)
                .aria_label(item.title)
                .aria_value(if selected { "已选中" } else { "未选中" })
                .paint(|_| {})
        });
    layout::clicked(ui, &hit)
}
