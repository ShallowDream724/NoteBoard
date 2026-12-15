use super::{Command, IconName, InsertKind, RichAction, Toolbar, Ui};
use noteboard_document::ContainerKind;
use serde_json::{Value, json};

impl Toolbar<'_> {
    pub(super) fn image_items(&mut self, ui: &mut Ui<'_>) {
        self.menu(
            ui,
            IconName::Image,
            "插入图片",
            Command::Insert(InsertKind::LocalImage),
        );
        self.menu(
            ui,
            IconName::Link,
            "从链接插入",
            Command::Insert(InsertKind::Image),
        );
        ui.menu_separator();
        for (label, columns, count, layout) in [
            ("两宫格 · 左右", 2, 2, "grid"),
            ("两宫格 · 上下", 1, 2, "grid"),
            ("四宫格", 2, 4, "grid"),
            ("六宫格", 3, 6, "grid"),
            ("九宫格", 3, 9, "grid"),
            ("图片轮播", 2, 3, "carousel"),
        ] {
            if ui.menu_item(label).icon(IconName::Image).clicked() {
                self.paste_block(
                    json!({"type":"imageCollection","attrs":{"layout":layout,"columns":columns},
                    "content":vec![json!({"type":"imageSlot"}); count]}),
                );
            }
        }
    }

    fn paste_block(&mut self, node: Value) {
        if let Some((from, to)) = self.target.clone() {
            self.action = Some(RichAction::PasteSelection {
                from,
                to,
                nodes: vec![node],
                fallback: String::new(),
            });
        }
    }

    pub(super) fn insert_items(&mut self, ui: &mut Ui<'_>, media_hidden: bool) {
        self.menu(ui, IconName::Code, "代码块", Command::Code);
        ui.submenu("提示块").icon(IconName::Info).children(|ui| {
            self.menu(ui, IconName::Info, "提示块", Command::Container(ContainerKind::Callout));
            for (label, kind, icon) in [
                ("说明", "note", IconName::Info), ("技巧", "tip", IconName::Lightbulb),
                ("重要", "important", IconName::MessageSquare), ("警告", "warning", IconName::Warning),
                ("谨慎", "caution", IconName::Flame),
            ] {
                if ui.menu_item(label).icon(icon).clicked() {
                    self.paste_block(json!({"type":"githubAlert", "attrs":{"kind":kind}, "content":[{"type":"paragraph"}]}));
                }
            }
        });
        self.menu(
            ui,
            IconName::Quote,
            "引用块 (Quote)",
            Command::Container(ContainerKind::Quote),
        );
        self.menu(
            ui,
            IconName::ChevronDown,
            "折叠块",
            Command::Container(ContainerKind::Disclosure),
        );
        ui.submenu("表格").icon(IconName::Table).children(|ui| {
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
            .icon(IconName::Sigma)
            .children(|ui| {
                for (label, icon, kind) in [
                    ("行内公式 ($...$)", IconName::Sigma, InsertKind::InlineMath),
                    ("独立公式块 ($$...$$)", IconName::Sigma, InsertKind::Math),
                    ("Mermaid 流程图表", IconName::ListTree, InsertKind::Mermaid),
                    (
                        "Infographic 现代信息图",
                        IconName::ListTree,
                        InsertKind::Infographic,
                    ),
                ] {
                    self.menu(ui, icon, label, Command::Insert(kind));
                }
            });
        if media_hidden {
            ui.submenu("图片").icon(IconName::Image).children(|ui| {
                self.image_items(ui);
            });
            self.menu(
                ui,
                IconName::Link,
                "超链接",
                Command::Insert(InsertKind::Link),
            );
        }
        ui.submenu("日期时间")
            .icon(IconName::Calendar)
            .children(|ui| {
                for (label, icon, pattern) in [
                    ("插入当前日期", IconName::Calendar, "%Y-%m-%d"),
                    ("插入当前时刻", IconName::Clock, "%H:%M:%S"),
                    ("插入日期与时刻", IconName::Calendar, "%Y-%m-%d %H:%M:%S"),
                ] {
                    if ui.menu_item(label).icon(icon).clicked()
                        && let Some((from, to)) = self.target.clone()
                    {
                        self.action = Some(RichAction::ReplaceSelection {
                            from,
                            to,
                            text: jiff::Zoned::now().strftime(pattern).to_string(),
                        });
                    }
                }
            });
        self.menu(ui, IconName::Minus, "水平分割线", Command::Rule);
        if self.view.annotation_body {
            ui.menu_separator();
            for (label, icon, command) in [
                ("无序列表", IconName::List, Command::Bullet),
                ("有序列表", IconName::ListOrdered, Command::Ordered),
                ("待办列表", IconName::SquareCheck, Command::Task),
            ] {
                self.menu(ui, icon, label, command);
            }
        } else {
            ui.menu_separator();
            ui.submenu("文档导航")
                .icon(IconName::ListTree)
                .children(|ui| self.navigation_items(ui));
        }
    }
}
