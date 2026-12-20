use super::{SourceEditor, markdown_style::Command};
use crate::{
    Palette,
    rich::toolbar::{
        INKS, divider, highlight_swatches, remember_text_style, style_swatches,
        text_style_preference, toolbar_button, toolbar_chevron, toolbar_icon,
    },
};
use cpui::{FileDialog, IconName, Ui};
use noteboard_document::Format;
use std::{
    ops::Range,
    path::{Path, PathBuf},
};

const IMAGE_PICKER: &str = "markdown-source-image";
const IMAGE_DESTINATION: &percent_encoding::AsciiSet =
    &percent_encoding::CONTROLS.add(b'<').add(b'>').add(b'%');

#[derive(Clone)]
struct ImageInsertion {
    revision: u64,
    selection: Range<usize>,
}

pub(crate) enum Action {
    History(bool),
    Edit(Command),
    PickImage,
}

pub(crate) fn pick_image(ui: &mut Ui<'_>, source: &SourceEditor) {
    ui.local_mut(
        "image-insertion",
        || None,
        |pending| {
            *pending = Some(ImageInsertion {
                revision: source.revision(),
                selection: source.selection(),
            });
        },
    );
    ui.show_file_dialog(
        IMAGE_PICKER,
        FileDialog::open_file().filter("图片", &["png", "jpg", "jpeg", "gif", "svg", "webp"]),
    );
}

pub(crate) fn insert_picked_image(
    ui: &mut Ui<'_>,
    path: PathBuf,
    source: &mut SourceEditor,
    document: Option<&Path>,
) -> bool {
    let pending = ui.local("image-insertion", || None::<ImageInsertion>);
    ui.local_mut(
        "image-insertion",
        || None::<ImageInsertion>,
        |value| *value = None,
    );
    let Some(pending) = pending else { return false };
    if source.revision() != pending.revision {
        return false;
    }
    let path = document
        .and_then(Path::parent)
        .and_then(|folder| path.strip_prefix(folder).ok())
        .unwrap_or(&path);
    let path = path.to_string_lossy().replace('\\', "/");
    let destination = percent_encoding::utf8_percent_encode(&path, IMAGE_DESTINATION);
    source.replace(
        pending.selection.start..pending.selection.start,
        &format!("![图片](<{destination}>)"),
    )
}

pub(crate) fn picked_image(ui: &Ui<'_>) -> Option<PathBuf> {
    ui.file_dialog_result(IMAGE_PICKER)
        .and_then(|paths| paths.first())
        .cloned()
}

const MARKS: [(IconName, &str, Command); 5] = [
    (IconName::Bold, "加粗 (Ctrl+B)", Command::Wrap("**")),
    (IconName::Italic, "斜体 (Ctrl+I)", Command::Wrap("*")),
    (IconName::Underline, "下划线 (Ctrl+U)", Command::Underline),
    (IconName::Strikethrough, "删除线", Command::Wrap("~~")),
    (IconName::Code, "行内代码", Command::Wrap("`")),
];
const LISTS: [(IconName, &str, Command); 3] = [
    (IconName::List, "无序列表", Command::List("- ")),
    (IconName::ListOrdered, "有序列表", Command::List("1. ")),
    (IconName::SquareCheck, "待办列表", Command::List("- [ ] ")),
];
const LINK: (IconName, &str, Command) = (IconName::Link, "链接 (Ctrl+K)", Command::Link);
const INSERT: [(IconName, &str, Command); 18] = [
    (IconName::Code, "代码块", Command::CodeBlock),
    (IconName::Info, "提示块 · 说明", Command::Alert("NOTE")),
    (IconName::Info, "提示块 · 技巧", Command::Alert("TIP")),
    (IconName::Info, "提示块 · 重要", Command::Alert("IMPORTANT")),
    (IconName::Info, "提示块 · 警告", Command::Alert("WARNING")),
    (IconName::Info, "提示块 · 谨慎", Command::Alert("CAUTION")),
    (IconName::Quote, "引用块", Command::Quote),
    (IconName::Table, "标准表格 (3×3)", Command::Table(3)),
    (IconName::Table, "紧凑表格 (2×2)", Command::Table(2)),
    (IconName::Table, "宽表格 (4×4)", Command::Table(4)),
    (IconName::Sigma, "行内公式", Command::Math(false)),
    (IconName::Sigma, "独立公式块", Command::Math(true)),
    (
        IconName::ListTree,
        "Mermaid 流程图表",
        Command::Diagram(false),
    ),
    (
        IconName::ListTree,
        "Infographic 信息图",
        Command::Diagram(true),
    ),
    (IconName::Link, "超链接", Command::Link),
    (IconName::Calendar, "插入当前日期", Command::Date),
    (IconName::Minus, "水平分割线", Command::Rule),
    (IconName::Type, "还原为正文", Command::Heading(0)),
];

pub(crate) fn show(ui: &mut Ui<'_>, palette: Palette, history: [bool; 2]) -> Option<Action> {
    let width = ui.available_width();
    let full = width >= 655.0;
    let basic = width >= 420.0;
    let history_visible = width >= 280.0;
    let menu_only = width < 122.0;
    let mut action = None;
    let undo = (IconName::Undo, "撤销 (Ctrl+Z)");
    let redo = (IconName::Redo, "重做 (Ctrl+Y)");
    if history_visible {
        for (index, (icon, label)) in [undo, redo].into_iter().enumerate() {
            if toolbar_icon(ui, palette, icon, label, false, !history[index]).clicked() {
                action = Some(Action::History(index == 1));
            }
        }
        divider(ui, palette);
    }
    if !menu_only {
        heading_menu(ui, palette, basic, &mut action);
    }
    if basic {
        divider(ui, palette);
        tools(ui, palette, &MARKS, &mut action);
        colors(ui, palette, false, &mut action);
        divider(ui, palette);
    }
    if full {
        tools(ui, palette, &LISTS, &mut action);
        divider(ui, palette);
    }
    if !menu_only {
        insert_menu(ui, palette, basic, &mut action);
    }
    if full {
        tools(ui, palette, &[LINK], &mut action);
        let image = toolbar_icon(ui, palette, IconName::Image, "插入图片", false, false);
        ui.dropdown_menu(&image)
            .children(|ui| pictures(ui, &mut action));
        divider(ui, palette);
        tools(
            ui,
            palette,
            &[(IconName::Eraser, "清除文字格式", Command::Clear)],
            &mut action,
        );
        let reset = toolbar_chevron(ui, palette, "清除与还原选项", false, false);
        ui.dropdown_menu(&reset).children(|ui| {
            items(
                ui,
                &[
                    (IconName::Eraser, "清除文字格式", Command::Clear),
                    (IconName::Type, "还原为正文", Command::Heading(0)),
                ],
                &mut action,
            );
        });
    } else {
        let more = toolbar_icon(ui, palette, IconName::More, "更多源码格式", false, false);
        ui.dropdown_menu(&more).children(|ui| {
            if menu_only {
                ui.row().gap(4).children(|ui| {
                    heading_menu(ui, palette, true, &mut action);
                    insert_menu(ui, palette, true, &mut action);
                });
            }
            if !history_visible {
                for (index, (icon, label)) in [undo, redo].into_iter().enumerate() {
                    if ui
                        .menu_item(label)
                        .icon(icon)
                        .disabled(!history[index])
                        .clicked()
                    {
                        action = Some(Action::History(index == 1));
                    }
                }
            }
            if !basic {
                items(ui, &MARKS, &mut action);
                colors(ui, palette, true, &mut action);
            }
            items(ui, &LISTS, &mut action);
            items(ui, &[LINK], &mut action);
            pictures(ui, &mut action);
            items(
                ui,
                &[(IconName::Eraser, "清除文字格式", Command::Clear)],
                &mut action,
            );
        });
    }
    action
}

fn heading_menu(ui: &mut Ui<'_>, palette: Palette, labeled: bool, action: &mut Option<Action>) {
    let heading = trigger(ui, palette, IconName::Type, "正文", "标题等级", labeled);
    ui.dropdown_menu(&heading).children(|ui| {
        if ui.menu_item("还原为正文").icon(IconName::Type).clicked() {
            *action = Some(Action::Edit(Command::Heading(0)));
        }
        for (index, number) in ["一", "二", "三", "四", "五", "六"].into_iter().enumerate() {
            let level = index + 1;
            if ui.menu_item(format!("{number}级标题 (H{level})")).clicked() {
                *action = Some(Action::Edit(Command::Heading(level as u8)));
            }
        }
    });
}

fn insert_menu(ui: &mut Ui<'_>, palette: Palette, labeled: bool, action: &mut Option<Action>) {
    let insert = trigger(ui, palette, IconName::PlusCircle, "插入", "插入", labeled);
    ui.dropdown_menu(&insert).children(|ui| {
        items(ui, &INSERT, action);
        pictures(ui, action);
    });
}

fn pictures(ui: &mut Ui<'_>, action: &mut Option<Action>) {
    if ui
        .menu_item("选择本地图片…")
        .icon(IconName::Image)
        .clicked()
    {
        *action = Some(Action::PickImage);
    }
    if ui.menu_item("插入网络图片").icon(IconName::Link).clicked() {
        *action = Some(Action::Edit(Command::Image));
    }
}

fn trigger(
    ui: &mut Ui<'_>,
    palette: Palette,
    icon: IconName,
    text: &str,
    label: &str,
    expanded: bool,
) -> cpui::Response {
    let button = toolbar_button(ui, palette, if expanded { text } else { "" }, false)
        .icon(icon)
        .menu_chevron()
        .aria_label(label)
        .tooltip(label);
    if expanded {
        button.response()
    } else {
        button.metrics(28.0, 4.0, 5.0, 12.0, 15.0).response()
    }
}

fn tools(
    ui: &mut Ui<'_>,
    palette: Palette,
    list: &[(IconName, &str, Command)],
    action: &mut Option<Action>,
) {
    for &(icon, label, command) in list {
        if toolbar_icon(ui, palette, icon, label, false, false).clicked() {
            *action = Some(Action::Edit(command));
        }
    }
}

fn items(ui: &mut Ui<'_>, list: &[(IconName, &str, Command)], action: &mut Option<Action>) {
    for &(icon, label, command) in list {
        if ui.menu_item(label).icon(icon).clicked() {
            *action = Some(Action::Edit(command));
        }
    }
}

fn colors(ui: &mut Ui<'_>, palette: Palette, in_menu: bool, action: &mut Option<Action>) {
    let format = Format::Markdown;
    let label = "文字颜色与高亮";
    let anchor = if in_menu {
        ui.button(label)
            .icon(IconName::Palette)
            .icon_end(IconName::ChevronRight)
            .ghost()
            .small()
            .w_fill()
            .response()
    } else {
        toolbar_icon(ui, palette, IconName::Palette, label, false, false)
    };
    let previous = text_style_preference(format);
    let chosen = ui
        .dropdown_menu(&anchor)
        .metrics(234., 10., 8., 28.)
        .hover_open(true)
        .side(if in_menu {
            cpui::Side::Right
        } else {
            cpui::Side::Bottom
        })
        .children(|ui| {
            ui.column().w_fill().gap(9).children(|ui| {
                let ink = style_swatches(
                    ui,
                    palette,
                    "文字颜色",
                    "默认文字颜色",
                    &INKS,
                    true,
                    previous.0,
                )
                .map(Command::Ink);
                let fill = style_swatches(
                    ui,
                    palette,
                    "高亮",
                    "透明",
                    highlight_swatches(format),
                    false,
                    previous.1,
                )
                .map(Command::Paint);
                ink.or(fill)
            })
        })
        .flatten();
    if let Some(command) = chosen {
        let selected = match &command {
            Command::Ink(color) => (*color, previous.1),
            Command::Paint(color) => (previous.0, *color),
            _ => previous,
        };
        remember_text_style(ui, format, previous, selected);
        ui.close_popover();
        *action = Some(Action::Edit(command));
    }
}
