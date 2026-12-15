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
    let resolved = match theme {
        ThemeName::ChenGuang => "当前为晨光",
        ThemeName::HuPo => "当前为琥珀",
        ThemeName::MoYe => "当前为墨夜",
    };
    let columns = if width >= 382. { 2 } else { 1 };
    let card_width = (width - 14. * (columns - 1) as f32) / columns as f32;
    ui.column().w_fill().gap(14).children(|ui| {
        for row in PREVIEWS.chunks(columns) {
            ui.row().w_fill().gap(14).children(|ui| {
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
        layout::section(ui, "跟随系统切换", |ui| {
            let pair = if width >= 27. * ui.theme().font_size {
                Style::row().gap(28)
            } else {
                Style::column().gap(0)
            };
            ui.container(pair.w_fill()).children(|ui| {
                for (label, setting) in [
                    ("浅色模式", &mut settings.appearance.system_light_theme),
                    ("深色模式", &mut settings.appearance.system_dark_theme),
                ] {
                    ui.column().w_fill().children(|ui| {
                        let width = ui.theme().font_size * 7.5;
                        choice(ui, label, setting, &SETTING_THEMES, width);
                    });
                }
            });
        });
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
    let image_width = (width - 4.).max(1.);
    let image_height = (image_width * 276. / 636.).round();
    let caption_height = font + 32.;
    let height = image_height + caption_height + 5.;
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
                .rounded(9)
                .bg(if selected {
                    p.paper.mix(p.accent, 0.06)
                } else {
                    p.paper
                })
                .border(stroke, border),
        )
        .hover(|s| s.border(stroke, p.accent_strong))
        .children(|ui| {
            ui.column().w_fill().p(2).gap(0).children(|ui| {
                ui.image(image).size(image_width, image_height);
                ui.container(Style::row().w_fill().h(1).bg(p.border))
                    .children(|_| {});
                ui.row()
                    .w_fill()
                    .px(13)
                    .h(caption_height)
                    .gap(9)
                    .items_center()
                    .children(|ui| {
                        ui.text(item.title).font_semibold().text_color(p.heading);
                        if width >= font * 10. + 66. {
                            ui.text(if item.id == "system" {
                                resolved
                            } else {
                                item.description
                            })
                            .text_size(font - 1.)
                            .text_color(p.muted);
                        }
                        ui.spacer();
                        ui.container(
                            Style::row()
                                .size(17, 17)
                                .rounded(10)
                                .border(1, border)
                                .items_center()
                                .justify_center()
                                .bg(if selected { p.accent } else { p.paper }),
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
