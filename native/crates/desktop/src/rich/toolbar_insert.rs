use super::super::commands::catalog;
use super::super::containers::callout_icon_name;
use super::{Command, InsertKind, Toolbar, Ui};
use crate::glyphs::Glyph;
use cpui::{Bitmap, Color};
use noteboard_document::{CalloutKind, ContainerKind};

impl Toolbar<'_> {
    fn insert_choice(
        &self,
        ui: &mut Ui<'_>,
        label: &str,
        icon: &Bitmap,
        binding: Option<&str>,
    ) -> bool {
        let item = ui
            .menu_item(label)
            .icon(icon)
            .disabled(self.target.is_none());
        match binding.and_then(|id| self.view.editor.bindings.first(id)) {
            Some(shortcut) => item.shortcut(shortcut).clicked(),
            None => item.clicked(),
        }
    }

    pub(super) fn image_items(&mut self, ui: &mut Ui<'_>) {
        let image = Glyph::Image.bitmap(self.palette.ink);
        for (label, kind) in [
            ("插入图片", InsertKind::LocalImage),
            ("从链接插入", InsertKind::Image),
        ] {
            if self.insert_choice(ui, label, &image, None) {
                self.set(Command::Insert(kind));
            }
        }
        ui.menu_separator();
        for item in catalog::items()
            .iter()
            .filter(|item| item.group == "图片与相册" && matches!(item.command, Command::Block(_)))
        {
            let weight = if item.icon == Glyph::GalleryHorizontalEnd {
                20
            } else {
                17
            };
            let icon = item.icon.stroked_bitmap(self.palette.ink, weight);
            if self.insert_choice(ui, &item.label, &icon, None) {
                self.set(item.command.clone());
            }
        }
    }

    pub(super) fn insert_items(&mut self, ui: &mut Ui<'_>, media_hidden: bool) {
        let ink = self.palette.ink;
        let blue = Color::hex(0x3b82f6);
        let disabled = self.target.is_none();
        if self.insert_choice(
            ui,
            "代码块",
            &Glyph::CodeXml.bitmap(ink),
            Some("markdown.codeBlock"),
        ) {
            self.set(Command::Code);
        }
        ui.submenu("提示块")
            .icon(&Glyph::Info.bitmap(blue))
            .disabled(disabled)
            .children(|ui| {
                if self.insert_choice(ui, "提示块", &Glyph::Info.bitmap(ink), None) {
                    self.set(Command::Container(ContainerKind::Callout));
                }
                for (label, kind, color) in [
                    ("说明", CalloutKind::Note, blue),
                    ("技巧", CalloutKind::Tip, Color::hex(0x10b981)),
                    ("重要", CalloutKind::Important, Color::hex(0x8b5cf6)),
                    ("警告", CalloutKind::Warning, Color::hex(0xf59e0b)),
                    ("谨慎", CalloutKind::Caution, Color::hex(0xef4444)),
                ] {
                    let glyph = if kind == CalloutKind::Important {
                        Glyph::CircleAlert
                    } else {
                        callout_icon_name(kind)
                    };
                    if self.insert_choice(ui, label, &glyph.bitmap(color), None) {
                        self.set(Command::callout(kind));
                    }
                }
            });
        for (label, icon, kind) in [
            ("引用块 (Quote)", Glyph::Quote, ContainerKind::Quote),
            ("折叠块", Glyph::PanelTopClose, ContainerKind::Disclosure),
        ] {
            if self.insert_choice(ui, label, &icon.bitmap(ink), None) {
                self.set(Command::Container(kind));
            }
        }
        ui.submenu("表格")
            .icon(&Glyph::Table.bitmap(ink))
            .disabled(disabled)
            .children(|ui| {
                for (label, size) in [
                    ("标准表格 (3x3)", 3),
                    ("紧凑表格 (2x2)", 2),
                    ("宽表格 (4x4)", 4),
                ] {
                    if ui.menu_item(label).clicked() {
                        self.set(Command::Table(size));
                    }
                }
            });
        ui.submenu("公式与图表")
            .icon(&Glyph::Sigma.bitmap(ink))
            .disabled(disabled)
            .children(|ui| {
                for (label, icon, color, kind) in [
                    (
                        "行内公式 ($...$)",
                        Glyph::InlineFormula,
                        ink,
                        InsertKind::InlineMath,
                    ),
                    (
                        "独立公式块 ($$...$$)",
                        Glyph::BlockFormula,
                        ink,
                        InsertKind::Math,
                    ),
                    (
                        "Mermaid 流程图表",
                        Glyph::Workflow,
                        ink,
                        InsertKind::Mermaid,
                    ),
                    (
                        "Infographic 现代信息图",
                        Glyph::BarChart3,
                        blue,
                        InsertKind::Infographic,
                    ),
                ] {
                    if self.insert_choice(ui, label, &icon.bitmap(color), None) {
                        self.set(Command::Insert(kind));
                    }
                }
            });
        if media_hidden {
            ui.submenu("图片")
                .icon(&Glyph::Image.bitmap(ink))
                .disabled(disabled)
                .children(|ui| {
                    self.image_items(ui);
                });
            if self.insert_choice(
                ui,
                "超链接",
                &Glyph::Link2.bitmap(ink),
                Some("markdown.link"),
            ) {
                self.set(Command::Insert(InsertKind::Link));
            }
        }
        ui.submenu("日期时间")
            .icon(&Glyph::Calendar.bitmap(ink))
            .disabled(disabled)
            .children(|ui| {
                for (label, icon, pattern) in [
                    ("插入当前日期", Glyph::Calendar, "%Y-%m-%d"),
                    ("插入当前时刻", Glyph::Clock, "%H:%M:%S"),
                    ("插入日期与时刻", Glyph::Calendar, "%Y-%m-%d %H:%M:%S"),
                ] {
                    if self.insert_choice(ui, label, &icon.bitmap(ink), None) {
                        self.set(Command::DateTime(pattern));
                    }
                }
            });
        if self.insert_choice(
            ui,
            "水平分割线",
            &Glyph::Minus.bitmap(ink),
            Some("markdown.rule"),
        ) {
            self.set(Command::Rule);
        }
        if self.view.annotation_body {
            ui.menu_separator();
            for (label, icon, command, binding) in [
                (
                    "无序列表",
                    Glyph::List,
                    Command::Bullet,
                    "markdown.bulletList",
                ),
                (
                    "有序列表",
                    Glyph::OrderedList,
                    Command::Ordered,
                    "markdown.orderedList",
                ),
                (
                    "待办列表",
                    Glyph::SquareCheck,
                    Command::Task,
                    "markdown.taskList",
                ),
            ] {
                if self.insert_choice(ui, label, &icon.bitmap(ink), Some(binding)) {
                    self.set(command);
                }
            }
        } else {
            ui.menu_separator();
            ui.submenu("文档导航")
                .icon(&Glyph::ListTree.bitmap(ink))
                .children(|ui| self.navigation_items(ui));
        }
    }
}
