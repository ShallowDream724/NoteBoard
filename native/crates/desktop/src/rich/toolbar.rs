use super::{
    AnnotationTarget, RichAction, RichView,
    commands::{COMMANDS, Command, InsertKind},
    navigation::NavigationAction,
};
use crate::Palette;
use cpui::{Color, CursorIcon, Font, IconName, Key, Rect, Response, Shortcut, Ui};
use noteboard_document::{Document, RichFormat, SemanticAnchor, TextAlignment, TextMark};

const MARKS: [(TextMark, IconName, &str); 5] = [
    (TextMark::Bold, IconName::Bold, "加粗"),
    (TextMark::Italic, IconName::Italic, "斜体"),
    (TextMark::Underline, IconName::Underline, "下划线"),
    (TextMark::Strike, IconName::Strikethrough, "删除线"),
    (TextMark::Code, IconName::Code, "行内代码"),
];
const ALIGNMENTS: [(TextAlignment, IconName, &str); 4] = [
    (TextAlignment::Left, IconName::AlignLeft, "左对齐"),
    (TextAlignment::Center, IconName::AlignCenter, "居中"),
    (TextAlignment::Right, IconName::AlignRight, "右对齐"),
    (TextAlignment::Justify, IconName::AlignJustify, "两端对齐"),
];
const LISTS: [(IconName, &str, Command); 2] = [
    (IconName::List, "无序列表", Command::Bullet),
    (IconName::SquareCheck, "待办列表", Command::Task),
];
const MEDIA: [(IconName, &str, Command); 2] = [
    (IconName::Link, "链接", Command::Insert(InsertKind::Link)),
    (
        IconName::Image,
        "插入图片",
        Command::Insert(InsertKind::Image),
    ),
];
const CLEAR_TEXT: (IconName, &str, Command) = (
    IconName::Eraser,
    "清除文字格式",
    Command::Format(RichFormat::ClearText),
);
const DEFAULT_TEXT_COLORS: (Option<u32>, Option<u32>) = (None, Some(0xfef08a));
const NAVIGATION: [(IconName, &str, NavigationAction); 3] = [
    (IconName::Search, "查找正文", NavigationAction::Find),
    (IconName::Bookmark, "添加书签", NavigationAction::Bookmark),
    (IconName::ListTree, "大纲", NavigationAction::Outline),
];

pub(crate) const INKS: [(u32, &str); 7] = [
    (0x64748b, "灰色"),
    (0xdc2626, "红色"),
    (0xc2410c, "橙色"),
    (0xa16207, "金色"),
    (0x15803d, "绿色"),
    (0x2563eb, "蓝色"),
    (0x7c3aed, "紫色"),
];
pub(crate) const FILLS: [(u32, &str); 15] = [
    (0xf1f5f9, "浅灰"),
    (0xfecaca, "浅红"),
    (0xfed7aa, "浅橙"),
    (0xfef08a, "浅黄"),
    (0xbbf7d0, "浅绿"),
    (0xbfdbfe, "浅蓝"),
    (0xe9d5ff, "浅紫"),
    (0xcbd5e1, "灰色"),
    (0x94a3b8, "深灰"),
    (0xf87171, "红色"),
    (0xfb923c, "橙色"),
    (0xfacc15, "黄色"),
    (0x4ade80, "绿色"),
    (0x93c5fd, "蓝色"),
    (0xc4b5fd, "紫色"),
];

pub(super) fn shortcut(
    pressed: impl Fn(&str) -> bool,
    from: SemanticAnchor,
    to: SemanticAnchor,
) -> Option<RichAction> {
    let heading = [
        "markdown.heading0",
        "markdown.heading1",
        "markdown.heading2",
        "markdown.heading3",
        "markdown.heading4",
        "markdown.heading5",
        "markdown.heading6",
    ];
    let command = if pressed("markdown.bold") {
        Command::Format(RichFormat::Mark(TextMark::Bold))
    } else if pressed("markdown.italic") {
        Command::Format(RichFormat::Mark(TextMark::Italic))
    } else if pressed("markdown.underline") {
        Command::Format(RichFormat::Mark(TextMark::Underline))
    } else if pressed("markdown.strike") {
        Command::Format(RichFormat::Mark(TextMark::Strike))
    } else if pressed("markdown.highlight") {
        Command::Format(RichFormat::Highlight(Some(0xfef08a)))
    } else if pressed("markdown.clearStyles") {
        Command::Format(RichFormat::ClearText)
    } else if pressed("markdown.link") {
        Command::Insert(InsertKind::Link)
    } else if pressed("markdown.codeBlock") {
        Command::Code
    } else if pressed("markdown.rule") {
        Command::Rule
    } else if pressed("markdown.orderedList") {
        Command::Ordered
    } else if pressed("markdown.bulletList") {
        Command::Bullet
    } else if pressed("markdown.taskList") {
        Command::Task
    } else if let Some(level) = heading.iter().position(|id| pressed(id)) {
        let format = if level == 0 {
            RichFormat::Paragraph
        } else {
            RichFormat::Heading(level as u8)
        };
        Command::Format(format)
    } else {
        return None;
    };
    Some(command.action((from, to)))
}

struct Toolbar<'a> {
    view: &'a RichView,
    document: &'a Document,
    palette: Palette,
    target: Option<(SemanticAnchor, SemanticAnchor)>,
    action: Option<RichAction>,
}

impl RichView {
    pub(super) fn selected_text_toolbar(
        &self,
        ui: &mut Ui<'_>,
        document: &Document,
        body: Rect,
        palette: Palette,
    ) -> Option<RichAction> {
        let target = self.editor.selection().cloned()?;
        let selection = self.editor.selection_rect(body)?;
        let above = selection.y - body.y;
        let below = body.y + body.h - selection.y - selection.h;
        let fits = 41.0;
        let prefer_above = self.presentation.selection_above;
        let side = if (prefer_above && (above >= fits || below < fits))
            || (!prefer_above && below < fits && above >= fits)
        {
            cpui::Side::Top
        } else {
            cpui::Side::Bottom
        };
        let mut toolbar = Toolbar {
            view: self,
            document,
            palette,
            target: Some(target),
            action: None,
        };
        let compact = ui.window_size().0 < 500.0;
        let mut anchor = selection;
        if side == cpui::Side::Top {
            anchor.y -= 4.0;
        } else {
            anchor.h += 4.0;
        }
        ui.key("selected-text-toolbar", |ui| {
            ui.overlay(cpui::Place::Anchored {
                anchor,
                side,
                align: cpui::Align::End,
            })
            .px(6)
            .py(4)
            .bg(palette.paper)
            .border(1, palette.border)
            .rounded(8)
            .shadow_md()
            .children(|ui| {
                ui.row().items_center().gap(2).children(|ui| {
                    for index in 0..if compact { 2 } else { 4 } {
                        toolbar.selection_mark(ui, index);
                    }
                    divider(ui, palette);
                    if !compact {
                        toolbar.selection_mark(ui, 4);
                    }
                    toolbar.selection_colors(ui);
                    if !compact {
                        toolbar.selection_alignment(ui, false);
                        toolbar.annotation(ui, false);
                        toolbar.conceal(ui, false);
                    }
                    divider(ui, palette);
                    if selection_icon(ui, palette, IconName::Link, "设置/修改超链接", false)
                        .clicked()
                    {
                        toolbar.set(Command::Insert(InsertKind::Link));
                    }
                    if let Some(href) = toolbar
                        .target
                        .as_ref()
                        .and_then(|(a, b)| document.rich_link_at(a).zip(document.rich_link_at(b)))
                        .filter(|(left, right)| left == right)
                        .map(|((href, _, _), _)| href)
                    {
                        if selection_icon(ui, palette, IconName::ExternalLink, "打开链接", false)
                            .clicked()
                        {
                            toolbar.action = Some(RichAction::FollowLink(href));
                        }
                    }
                    toolbar.selection_reset(ui);
                    if compact {
                        let more =
                            selection_icon(ui, palette, IconName::More, "更多文字操作", false);
                        ui.dropdown_menu(&more).children(|ui| {
                            for index in 2..MARKS.len() {
                                toolbar.mark(ui, index, true);
                            }
                            toolbar.selection_alignment(ui, true);
                            toolbar.annotation(ui, true);
                            toolbar.conceal(ui, true);
                        });
                    }
                });
            });
        });
        toolbar.action
    }

    pub(crate) fn formatting_toolbar(
        &self,
        ui: &mut Ui<'_>,
        document: &Document,
        source_caret: usize,
        palette: Palette,
        history: [bool; 2],
    ) -> Option<RichAction> {
        let mut toolbar = Toolbar {
            view: self,
            document,
            palette,
            target: self.authoring_target(document, source_caret),
            action: None,
        };
        let width = ui.available_width();
        let mut text_colors = ui.local("toolbar-text-colors", || DEFAULT_TEXT_COLORS);
        let full = width >= 800.0;
        let basic = width >= 530.0;
        let compact = width < 240.0;
        let history_visible = width >= 292.0;
        let lists_visible = width >= 610.0 && !self.annotation_body;
        let navigation_visible = width >= 664.0 && !self.annotation_body;
        let marks_visible = if width >= 730.0 {
            MARKS.len()
        } else if basic {
            3
        } else if compact {
            0
        } else {
            1
        };
        if history_visible {
            toolbar.history(ui, history);
            divider(ui, palette);
        }
        toolbar.heading(ui, basic);
        if !compact {
            divider(ui, palette);
        }
        for index in 0..marks_visible {
            toolbar.mark(ui, index, false);
        }
        if basic {
            toolbar.colors(ui, false, &mut text_colors);
            if !self.annotation_body {
                toolbar.alignment(ui, false);
            }
        }
        if !self.annotation_body {
            if !compact {
                divider(ui, palette);
            }
            if lists_visible {
                toolbar.button(ui, IconName::List, "无序列表", Command::Bullet);
            }
            if let Some(action) = self.numbering_toolbar(ui, document, source_caret, palette) {
                toolbar.action = Some(action);
            }
            if lists_visible {
                toolbar.button(ui, IconName::SquareCheck, "待办列表", Command::Task);
            }
        }
        if !compact {
            divider(ui, palette);
        }
        toolbar.insert(ui, basic);
        if full {
            for (icon, label, command) in MEDIA {
                toolbar.button(ui, icon, label, command);
            }
            divider(ui, palette);
            toolbar.reset(ui);
        } else {
            let overflow = toolbar_icon(ui, palette, IconName::More, "更多正文操作", false, false);
            ui.dropdown_menu(&overflow).children(|ui| {
                if !history_visible {
                    ui.row().gap(2).children(|ui| toolbar.history(ui, history));
                }
                for index in marks_visible..MARKS.len() {
                    toolbar.mark(ui, index, true);
                }
                if !basic {
                    toolbar.colors(ui, true, &mut text_colors);
                    if !self.annotation_body {
                        toolbar.alignment(ui, true);
                    }
                }
                for (icon, label, command) in MEDIA.into_iter().chain([CLEAR_TEXT]) {
                    toolbar.menu(ui, icon, label, command);
                }
                if !self.annotation_body && (!lists_visible || !navigation_visible) {
                    ui.menu_separator();
                    if !lists_visible {
                        for (icon, label, command) in LISTS {
                            toolbar.menu(ui, icon, label, command);
                        }
                    }
                    if !navigation_visible {
                        for (icon, label, command) in NAVIGATION {
                            if ui.menu_item(label).icon(icon).clicked() {
                                toolbar.action = Some(RichAction::Navigate(command));
                            }
                        }
                    }
                }
            });
        }
        if navigation_visible {
            ui.spacer();
            for (icon_name, label, command) in NAVIGATION {
                if toolbar_icon(ui, palette, icon_name, label, false, false).clicked() {
                    toolbar.action = Some(RichAction::Navigate(command));
                }
            }
        }
        ui.local_mut(
            "toolbar-text-colors",
            || DEFAULT_TEXT_COLORS,
            |colors| {
                *colors = text_colors;
            },
        );
        toolbar.action
    }
}

impl Toolbar<'_> {
    fn set(&mut self, command: Command) {
        if let Some(target) = &self.target {
            self.action = Some(command.action(target.clone()));
        }
    }

    fn head(&self) -> Option<&SemanticAnchor> {
        self.target.as_ref().map(|(_, head)| head)
    }

    fn history(&mut self, ui: &mut Ui<'_>, [undo, redo]: [bool; 2]) {
        for (icon_name, label, enabled, redo) in [
            (IconName::Undo, "撤销 (Ctrl+Z)", undo, false),
            (IconName::Redo, "重做 (Ctrl+Y)", redo, true),
        ] {
            if toolbar_icon(ui, self.palette, icon_name, label, false, !enabled).clicked() {
                self.action = Some(RichAction::History { redo });
            }
        }
    }

    fn heading(&mut self, ui: &mut Ui<'_>, show_label: bool) {
        let level = self
            .head()
            .and_then(|head| self.document.rich_paragraph_level(head))
            .unwrap_or(0);
        let title = if level == 0 {
            "正文".into()
        } else {
            format!("H{level}")
        };
        let icon = match level {
            0 | 4..=u8::MAX => IconName::Type,
            1 => IconName::Heading1,
            2 => IconName::Heading2,
            3 => IconName::Heading3,
        };
        let show_title = (show_label && level == 0) || level >= 4;
        let button = toolbar_button(
            ui,
            self.palette,
            if show_title { &title } else { "" },
            level != 0,
        );
        let button = if show_label {
            button
        } else {
            button.metrics(28.0, 4.0, 5.0, 12.0, 15.0)
        };
        let button = if level < 4 { button.icon(icon) } else { button };
        let anchor = button
            .icon_end(IconName::ChevronDown)
            .aria_label("标题等级")
            .tooltip("标题等级")
            .disabled(self.target.is_none())
            .response();
        ui.dropdown_menu(&anchor).children(|ui| {
            if ui
                .menu_item("还原为正文")
                .icon(IconName::Type)
                .checked(level == 0)
                .shortcut(Shortcut::command('0'))
                .clicked()
            {
                self.set(Command::Format(RichFormat::Paragraph));
            }
            for (heading, number) in (1..=6).zip(["一", "二", "三", "四", "五", "六"]) {
                let label = format!("{number}级标题 (H{heading})");
                let key = char::from(b'0' + heading);
                if ui
                    .menu_item(label)
                    .checked(level == heading)
                    .shortcut(Shortcut::command(key))
                    .clicked()
                {
                    self.set(Command::Format(RichFormat::Heading(heading)));
                }
            }
        });
    }

    fn mark(&mut self, ui: &mut Ui<'_>, index: usize, in_menu: bool) {
        let (mark, icon_name, label) = MARKS[index];
        let active = self
            .head()
            .is_some_and(|head| self.view.editor.mark_active(self.document, head, mark));
        let disabled = self.target.is_none();
        let clicked = if in_menu {
            ui.menu_item(label)
                .icon(icon_name)
                .checked(active)
                .disabled(disabled)
                .clicked()
        } else {
            let tooltip = match mark {
                TextMark::Bold => "加粗 (Ctrl+B)",
                TextMark::Italic => "斜体 (Ctrl+I)",
                TextMark::Underline => "下划线 (Ctrl+U)",
                _ => label,
            };
            toolbar_icon(ui, self.palette, icon_name, tooltip, active, disabled).clicked()
        };
        if clicked {
            self.set(Command::Format(RichFormat::Mark(mark)));
        }
    }

    fn selection_mark(&mut self, ui: &mut Ui<'_>, index: usize) {
        let (mark, icon, label) = MARKS[index];
        let active = self
            .head()
            .is_some_and(|head| self.view.editor.mark_active(self.document, head, mark));
        if selection_icon(ui, self.palette, icon, label, active).clicked() {
            self.set(Command::Format(RichFormat::Mark(mark)));
        }
    }

    fn selection_colors(&mut self, ui: &mut Ui<'_>) {
        const APPLY: &str = "应用文字颜色与高亮";
        let palette = self.palette;
        let (mut color, mut highlight) =
            ui.local("selection-color-pair", || (None, Some(0xfef08a)));
        let fill = highlight.map(Color::hex);
        let ink = color
            .map(Color::hex)
            .or_else(|| fill.map(|fill| super::containers::readable_ink(fill, palette.paper)))
            .unwrap_or(palette.ink);
        let mut operation = None;
        ui.row().items_center().children(|ui| {
            let response = ui
                .canvas(32.0, 32.0)
                .keys(&[Key::Enter, Key::Space])
                .aria_role(cpui::accesskit::Role::Button)
                .aria_label(APPLY)
                .paint(|p| {
                    if p.response().hovered() || p.response().focused() {
                        p.rounded(Rect::new(0.0, 0.0, 32.0, 32.0), 6.0, palette.hover);
                    }
                    if let Some(fill) = fill {
                        p.rounded(Rect::new(6.0, 6.0, 20.0, 20.0), 3.0, fill);
                    }
                    p.text(Font::ui(16.0), (10.7, 5.0), "A", ink);
                });
            if response.hovered() {
                ui.set_cursor(CursorIcon::Pointer);
                ui.tooltip(&response, APPLY);
            }
            if response.clicked()
                || ui.key_pressed_on(&response, Key::Enter)
                || ui.key_pressed_on(&response, Key::Space)
            {
                operation = Some(RichFormat::TextStyle { color, highlight });
            }
            let arrow = selection_chevron(ui, palette, "选择文字颜色与高亮");
            ui.dropdown_menu(&arrow).hover_open(true).children(|ui| {
                if let Some(value) = swatches(ui, "文字颜色", "默认", &INKS) {
                    color = value;
                    operation = Some(RichFormat::TextColor(value));
                }
                if let Some(value) = swatches(ui, "高亮", "透明", &FILLS) {
                    highlight = value;
                    operation = Some(RichFormat::Highlight(value));
                }
                ui.menu_separator();
                if ui.menu_item("重置文字颜色与高亮").clicked() {
                    color = None;
                    highlight = None;
                    operation = Some(RichFormat::TextStyle { color, highlight });
                }
            });
        });
        if let Some(format) = operation {
            ui.local_mut(
                "selection-color-pair",
                || (None, Some(0xfef08a)),
                |pair| *pair = (color, highlight),
            );
            self.set(Command::Format(format));
        }
    }

    fn selection_alignment(&mut self, ui: &mut Ui<'_>, in_menu: bool) {
        let align = self
            .head()
            .and_then(|head| self.document.rich_alignment_at(head))
            .unwrap_or("left");
        let icon = ALIGNMENTS
            .iter()
            .find(|(value, _, _)| value.as_attr() == align)
            .map_or(IconName::AlignLeft, |(_, icon, _)| *icon);
        let label = "对齐与缩进";
        let trigger = if in_menu {
            ui.button(label)
                .ghost()
                .small()
                .icon(icon)
                .icon_end(IconName::ChevronRight)
                .response()
        } else {
            selection_button(ui, self.palette, "", false)
                .w(40)
                .icon(icon)
                .icon_end(IconName::ChevronDown)
                .aria_label(label)
                .tooltip(label)
                .response()
        };
        let menu = ui.dropdown_menu(&trigger).hover_open(true);
        let menu = if in_menu {
            menu.side(cpui::Side::Right)
        } else {
            menu
        };
        menu.children(|ui| {
            for (value, icon, label) in ALIGNMENTS {
                if ui
                    .menu_item(label)
                    .icon(icon)
                    .checked(value.as_attr() == align)
                    .clicked()
                {
                    self.set(Command::Format(RichFormat::Alignment(value)));
                }
            }
            ui.menu_separator();
            for (label, delta) in [("减少缩进", -1), ("增加缩进", 1)] {
                if ui.menu_item(label).icon(IconName::Indent).clicked() {
                    self.set(Command::Format(RichFormat::Indent(delta)));
                }
            }
        });
    }

    fn selection_reset(&mut self, ui: &mut Ui<'_>) {
        let palette = self.palette;
        ui.row().items_center().children(|ui| {
            let label = "清除文字样式";
            if selection_button(ui, palette, "Tₓ", false)
                .aria_label(label)
                .tooltip(label)
                .clicked()
            {
                self.set(Command::Format(RichFormat::ClearText));
            }
            let arrow = selection_chevron(ui, palette, "清除与还原选项");
            ui.dropdown_menu(&arrow).hover_open(true).children(|ui| {
                for (id, label, icon, format) in [
                    (
                        "markdown.clearStyles",
                        "清除文字样式",
                        IconName::Eraser,
                        RichFormat::ClearText,
                    ),
                    (
                        "markdown.heading0",
                        "还原为正文",
                        IconName::Type,
                        RichFormat::Paragraph,
                    ),
                ] {
                    let item = ui.menu_item(label).icon(icon);
                    let item = match self.view.editor.bindings.first(id) {
                        Some(shortcut) => item.shortcut(shortcut),
                        None => item,
                    };
                    if item.clicked() {
                        self.set(Command::Format(format));
                    }
                }
            });
        });
    }

    fn conceal(&mut self, ui: &mut Ui<'_>, in_menu: bool) {
        let active = self.head().is_some_and(|head| {
            self.view
                .editor
                .mark_active(self.document, head, TextMark::Conceal)
        });
        let label = if active {
            "取消模糊"
        } else {
            "模糊内容"
        };
        let clicked = if in_menu {
            ui.menu_item(label)
                .icon(IconName::EyeOff)
                .checked(active)
                .clicked()
        } else {
            selection_icon(ui, self.palette, IconName::EyeOff, label, active).clicked()
        };
        if clicked {
            self.set(Command::Format(RichFormat::Mark(TextMark::Conceal)));
        }
    }

    fn annotation(&mut self, ui: &mut Ui<'_>, in_menu: bool) {
        let Some((a, b)) = self.target.as_ref() else {
            return;
        };
        let existing = self
            .view
            .editor
            .annotation_at(self.document, a)
            .filter(|id| self.view.editor.annotation_at(self.document, b) == Some(id))
            .filter(|id| self.document.rich_annotation(id).is_some());
        let (icon, label) = if existing.is_some() {
            (IconName::MessageSquare, "编辑说明")
        } else {
            (IconName::Help, "添加说明")
        };
        let clicked = if in_menu {
            ui.menu_item(label).icon(icon).clicked()
        } else {
            selection_icon(ui, self.palette, icon, label, existing.is_some()).clicked()
        };
        if clicked {
            let target = existing.map_or_else(
                || AnnotationTarget::Selection(a.clone(), b.clone()),
                |id| AnnotationTarget::Existing(id.to_owned()),
            );
            self.action = Some(RichAction::OpenAnnotation(target));
        }
        if let Some(id) = existing {
            let remove = if in_menu {
                ui.menu_item("移除说明").icon(IconName::Close).clicked()
            } else {
                selection_icon(ui, self.palette, IconName::Close, "移除说明", false).clicked()
            };
            if remove {
                self.action = Some(RichAction::RemoveAnnotation(id.to_owned()));
            }
        }
    }

    fn button(&mut self, ui: &mut Ui<'_>, icon_name: IconName, label: &str, command: Command) {
        if toolbar_icon(
            ui,
            self.palette,
            icon_name,
            label,
            false,
            self.target.is_none(),
        )
        .clicked()
        {
            self.set(command);
        }
    }

    fn menu(&mut self, ui: &mut Ui<'_>, icon: IconName, label: &str, command: Command) {
        if ui
            .menu_item(label)
            .icon(icon)
            .disabled(self.target.is_none())
            .clicked()
        {
            self.set(command);
        }
    }

    fn reset(&mut self, ui: &mut Ui<'_>) {
        let (icon, label, command) = CLEAR_TEXT;
        ui.row().items_center().children(|ui| {
            self.button(ui, icon, label, command.clone());
            let anchor = toolbar_chevron(
                ui,
                self.palette,
                "清除与还原选项",
                false,
                self.target.is_none(),
            );
            ui.dropdown_menu(&anchor).children(|ui| {
                self.menu(ui, icon, label, command);
                self.menu(
                    ui,
                    IconName::Type,
                    "还原为正文",
                    Command::Format(RichFormat::Paragraph),
                );
            });
        });
    }

    fn insert(&mut self, ui: &mut Ui<'_>, show_label: bool) {
        let insert = if show_label {
            toolbar_button(ui, self.palette, "插入", false)
                .icon(IconName::PlusCircle)
                .icon_end(IconName::ChevronDown)
                .disabled(self.target.is_none())
                .response()
        } else {
            toolbar_button(ui, self.palette, "", false)
                .metrics(28.0, 4.0, 5.0, 12.0, 15.0)
                .icon(IconName::PlusCircle)
                .icon_end(IconName::ChevronDown)
                .aria_label("插入")
                .tooltip("插入")
                .disabled(self.target.is_none())
                .response()
        };
        ui.dropdown_menu(&insert).children(|ui| {
            self.menu(
                ui,
                IconName::Link,
                "链接",
                Command::Insert(InsertKind::Link),
            );
            let first = if self.view.annotation_body { 7 } else { 10 };
            for (label, _, command) in &COMMANDS[first..] {
                if self.view.annotation_body && matches!(command, Command::Annotation) {
                    continue;
                }
                let icon = match command {
                    Command::Ordered => IconName::ListOrdered,
                    Command::Bullet => IconName::List,
                    Command::Task => IconName::SquareCheck,
                    Command::Container(noteboard_document::ContainerKind::Quote) => IconName::Quote,
                    Command::Container(noteboard_document::ContainerKind::Callout) => {
                        IconName::Info
                    }
                    Command::Container(noteboard_document::ContainerKind::Disclosure) => {
                        IconName::ChevronDown
                    }
                    Command::Code => IconName::Code,
                    Command::Table => IconName::Table,
                    Command::Rule => IconName::Minus,
                    Command::Annotation => IconName::MessageSquare,
                    Command::Insert(InsertKind::Math | InsertKind::InlineMath) => IconName::Sigma,
                    Command::Insert(InsertKind::Image | InsertKind::Collection) => IconName::Image,
                    Command::Insert(InsertKind::Mermaid | InsertKind::Infographic) => {
                        IconName::ListTree
                    }
                    _ => IconName::PlusCircle,
                };
                self.menu(ui, icon, label, command.clone());
            }
        });
    }

    fn alignment(&mut self, ui: &mut Ui<'_>, in_menu: bool) {
        let align = self
            .head()
            .and_then(|head| self.document.rich_alignment_at(head))
            .unwrap_or("left");
        let (_, icon_name, _) = ALIGNMENTS
            .iter()
            .find(|(value, _, _)| value.as_attr() == align)
            .unwrap_or(&ALIGNMENTS[0]);
        let anchor = if in_menu {
            ui.button("段落对齐")
                .icon(*icon_name)
                .icon_end(IconName::ChevronRight)
                .ghost()
                .small()
                .w_fill()
                .disabled(self.target.is_none())
                .response()
        } else {
            toolbar_icon(
                ui,
                self.palette,
                *icon_name,
                "段落对齐",
                false,
                self.target.is_none(),
            )
        };
        let selected = ui
            .dropdown_menu(&anchor)
            .side(if in_menu {
                cpui::Side::Right
            } else {
                cpui::Side::Bottom
            })
            .children(|ui| {
                ALIGNMENTS.into_iter().find_map(|(value, icon, label)| {
                    ui.menu_item(label)
                        .icon(icon)
                        .checked(align == value.as_attr())
                        .clicked()
                        .then_some(value)
                })
            })
            .flatten();
        if let Some(value) = selected {
            self.set(Command::Format(RichFormat::Alignment(value)));
        }
    }

    fn colors(&mut self, ui: &mut Ui<'_>, in_menu: bool, colors: &mut (Option<u32>, Option<u32>)) {
        const CHOOSE: &str = "选择文字颜色与高亮";
        let disabled = self.target.is_none();
        let palette = self.palette;
        ui.row().items_center().children(|ui| {
            if toolbar_color_preview(ui, palette, *colors, disabled) {
                let (color, highlight) = *colors;
                self.set(Command::Format(RichFormat::TextStyle { color, highlight }));
            }
            let open = ui.local("text-colors-open", || false);
            let icon = if in_menu {
                IconName::ChevronRight
            } else if open {
                IconName::ChevronUp
            } else {
                IconName::ChevronDown
            };
            let arrow = toolbar_button(ui, palette, CHOOSE, false)
                .w(22)
                .metrics(28.0, 0.0, 5.0, 12.0, 12.0)
                .icon(icon)
                .icon_only()
                .tooltip(CHOOSE)
                .disabled(disabled)
                .response();
            let menu = ui.dropdown_menu(&arrow).hover_open(!disabled);
            let menu = if in_menu {
                menu.side(cpui::Side::Right)
            } else {
                menu
            };
            let open = menu
                .children(|ui| {
                    ui.column().w(278.0).gap(6).children(|ui| {
                        if let Some(value) = swatches(ui, "文字颜色", "默认", &INKS) {
                            colors.0 = value;
                            self.set(Command::Format(RichFormat::TextColor(value)));
                        }
                        if let Some(value) = swatches(ui, "高亮", "透明", &FILLS) {
                            colors.1 = value;
                            self.set(Command::Format(RichFormat::Highlight(value)));
                        }
                        if ui.button("重置文字颜色与高亮").ghost().small().clicked() {
                            *colors = (None, None);
                            self.set(Command::Format(RichFormat::TextStyle {
                                color: None,
                                highlight: None,
                            }));
                        }
                    });
                })
                .is_some();
            ui.local_mut("text-colors-open", || false, |state| *state = open);
        });
    }
}

fn toolbar_color_preview(
    ui: &mut Ui<'_>,
    palette: Palette,
    (color, highlight): (Option<u32>, Option<u32>),
    disabled: bool,
) -> bool {
    const APPLY: &str = "应用文字颜色与高亮";
    let fill = highlight.map(Color::hex);
    let ink = color
        .map(Color::hex)
        .or_else(|| fill.map(|fill| super::containers::readable_ink(fill, palette.paper)))
        .unwrap_or(palette.ink);
    let canvas = ui.canvas(25.0, 28.0);
    let canvas = if disabled {
        canvas.decorative()
    } else {
        canvas
            .keys(&[Key::Enter, Key::Space])
            .aria_role(cpui::accesskit::Role::Button)
            .aria_label(APPLY)
    };
    let response = canvas.paint(|p| {
        let bounds = Rect::new(0.0, 0.0, 25.0, 28.0);
        if p.response().pressed() {
            p.rounded(bounds, 5.0, palette.active);
        } else if p.response().hovered() || p.response().focused() {
            p.rounded(bounds, 5.0, palette.hover);
        }
        let opacity = if disabled { 0.4 } else { 1.0 };
        if let Some(fill) = fill {
            p.rounded(Rect::new(3.5, 4.5, 18.0, 19.0), 2.0, fill.alpha(opacity));
        }
        let font = Font::ui(17.0);
        p.text(
            font,
            ((25.0 - p.measure(font, "A")) * 0.5, 3.5),
            "A",
            ink.alpha(opacity),
        );
    });
    if response.hovered() && !disabled {
        ui.set_cursor(CursorIcon::Pointer);
        ui.tooltip(&response, APPLY);
    }
    !disabled
        && (response.clicked()
            || ui.key_pressed_on(&response, Key::Enter)
            || ui.key_pressed_on(&response, Key::Space))
}

fn selection_button<'u, 'a>(
    ui: &'u mut Ui<'a>,
    palette: Palette,
    text: &str,
    active: bool,
) -> cpui::Element<'u, 'a, cpui::Button> {
    ui.button(text)
        .ghost()
        .w(32)
        .metrics(32.0, 0.0, 6.0, 15.0, 16.0)
        .colors(
            if active {
                palette.selected
            } else {
                palette.hover.alpha(0.0)
            },
            palette.hover,
            palette.active,
            if active { palette.accent } else { palette.ink },
            palette.ink,
        )
}

fn selection_icon(
    ui: &mut Ui<'_>,
    palette: Palette,
    icon: IconName,
    label: &str,
    active: bool,
) -> Response {
    selection_button(ui, palette, label, active)
        .icon(icon)
        .icon_only()
        .tooltip(label)
        .response()
}

fn selection_chevron(ui: &mut Ui<'_>, palette: Palette, label: &str) -> Response {
    selection_button(ui, palette, label, false)
        .w(16)
        .metrics(32.0, 0.0, 6.0, 12.0, 11.0)
        .icon(IconName::ChevronDown)
        .icon_only()
        .tooltip(label)
        .response()
}

pub(crate) fn toolbar_button<'u, 'a>(
    ui: &'u mut Ui<'a>,
    palette: Palette,
    label: &str,
    active: bool,
) -> cpui::Element<'u, 'a, cpui::Button> {
    let button = ui.button(label).metrics(28.0, 8.0, 5.0, 12.0, 15.0);
    if active {
        button.outline().colors(
            palette.selected,
            palette.selected,
            palette.active,
            palette.accent,
            palette.accent,
        )
    } else {
        button.ghost().colors(
            palette.hover.alpha(0.0),
            palette.hover,
            palette.active,
            palette.muted,
            palette.ink,
        )
    }
}

pub(crate) fn toolbar_chevron(
    ui: &mut Ui<'_>,
    palette: Palette,
    label: &str,
    active: bool,
    disabled: bool,
) -> Response {
    toolbar_button(ui, palette, label, active)
        .w(16)
        .metrics(28.0, 0.0, 5.0, 12.0, 12.0)
        .icon(IconName::ChevronDown)
        .icon_only()
        .tooltip(label)
        .disabled(disabled)
        .response()
}

pub(crate) fn toolbar_icon(
    ui: &mut Ui<'_>,
    palette: Palette,
    icon: IconName,
    label: &str,
    active: bool,
    disabled: bool,
) -> Response {
    toolbar_button(ui, palette, label, active)
        .icon(icon)
        .icon_only()
        .tooltip(label)
        .disabled(disabled)
        .response()
}

pub(crate) fn divider(ui: &mut Ui<'_>, palette: Palette) {
    ui.canvas(5.0, 16.0).paint(|p| {
        p.rect(Rect::new(2.0, 0.0, 1.0, 16.0), palette.border);
    });
}

pub(crate) fn swatches(
    ui: &mut Ui<'_>,
    label: &str,
    reset: &str,
    colors: &[(u32, &str)],
) -> Option<Option<u32>> {
    let mut selected = None;
    ui.row().items_center().children(|ui| {
        ui.text(label).text_sm();
        ui.spacer();
        if ui.button(reset).small().ghost().clicked() {
            selected = Some(None);
        }
    });
    for row in colors.chunks(8) {
        ui.row().gap(6).children(|ui| {
            for &(rgb, name) in row {
                let response = ui
                    .canvas(28.0, 26.0)
                    .keys(&[Key::Enter, Key::Space])
                    .aria_role(cpui::accesskit::Role::Button)
                    .aria_label(name)
                    .paint(|p| {
                        let bounds = Rect::new(1.0, 1.0, 26.0, 24.0);
                        let active = p.response().hovered() || p.response().focused();
                        p.rounded(
                            bounds,
                            5.0,
                            if active {
                                p.theme().accent
                            } else {
                                p.theme().border
                            },
                        );
                        let inset = if active { 2.0 } else { 1.0 };
                        p.rounded(bounds.inset(inset, inset), 4.0, Color::hex(rgb));
                    });
                ui.tooltip(&response, name);
                if response.clicked()
                    || ui.key_pressed_on(&response, Key::Enter)
                    || ui.key_pressed_on(&response, Key::Space)
                {
                    selected = Some(Some(rgb));
                }
            }
        });
    }
    selected
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::palette::ThemeName;
    use cpui::{App, Context, Offscreen};
    use noteboard_document::Format;

    struct Panel {
        view: RichView,
        document: Document,
        action: Option<RichAction>,
    }

    impl App for Panel {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            let action = ui
                .row()
                .w_fill()
                .h(40.0)
                .gap(2)
                .items_center()
                .children(|ui| {
                    self.view.formatting_toolbar(
                        ui,
                        &self.document,
                        0,
                        ThemeName::ChenGuang.palette(),
                        [true, false],
                    )
                });
            if action.is_some() {
                self.action = action;
            }
        }
    }

    fn button(ctx: &Context, label: &str) -> cpui::accesskit::Rect {
        ctx.accessibility()
            .nodes
            .iter()
            .find(|(_, node)| node.label() == Some(label))
            .and_then(|(_, node)| node.bounds())
            .unwrap_or_else(|| panic!("missing {label}"))
    }

    fn click(ctx: &mut Context, target: &mut Offscreen, app: &mut Panel, label: &str) {
        let bounds = button(ctx, label);
        ctx.input.pointer = Some((
            ((bounds.x0 + bounds.x1) * 0.5) as f32,
            ((bounds.y0 + bounds.y1) * 0.5) as f32,
        ));
        ctx.input.down = true;
        ctx.input.pressed = true;
        ctx.frame(target, app);
        ctx.input.down = false;
        ctx.input.released = true;
        ctx.frame(target, app);
        ctx.frame(target, app);
    }

    #[test]
    fn split_color_tool_remembers_and_reapplies_both_colors() {
        let document = Document::open(Format::Markdown, "正文 选中");
        let mut start = document.semantic_anchor_at(0).unwrap();
        start.byte_in_value = "正文 ".len();
        let end = SemanticAnchor {
            byte_in_value: "正文 选中".len(),
            ..start.clone()
        };
        let mut app = Panel {
            document,
            view: RichView::new(),
            action: None,
        };
        app.view.restore_selection(0, (start.clone(), end.clone()));
        let mut ctx = Context::new(ThemeName::ChenGuang.theme());
        let mut target = Offscreen::new(900.0, 490.0, 1.0).unwrap();
        for _ in 0..3 {
            ctx.frame(&mut target, &mut app);
        }

        for (label, expected) in [
            (
                "应用文字颜色与高亮",
                Some(RichFormat::TextStyle {
                    color: None,
                    highlight: Some(0xfef08a),
                }),
            ),
            ("选择文字颜色与高亮", None),
            ("金色", Some(RichFormat::TextColor(Some(0xa16207)))),
            ("浅蓝", Some(RichFormat::Highlight(Some(0xbfdbfe)))),
            (
                "应用文字颜色与高亮",
                Some(RichFormat::TextStyle {
                    color: Some(0xa16207),
                    highlight: Some(0xbfdbfe),
                }),
            ),
        ] {
            click(&mut ctx, &mut target, &mut app, label);
            match (app.action.take(), expected) {
                (Some(RichAction::FormatSelection { from, to, format }), Some(expected)) => {
                    assert_eq!((from, to, format), (start.clone(), end.clone(), expected));
                }
                (None, None) => {}
                _ => panic!("unexpected formatting action from {label}"),
            }
        }
    }

    #[test]
    fn narrow_toolbar_keeps_numbering_and_the_original_link_range() {
        let document = Document::open(Format::Markdown, "正文 选中");
        let mut start = document.semantic_anchor_at(0).unwrap();
        start.byte_in_value = "正文 ".len();
        let end = SemanticAnchor {
            byte_in_value: "正文 选中".len(),
            ..start.clone()
        };
        let mut app = Panel {
            document,
            view: RichView::new(),
            action: None,
        };
        app.view.restore_selection(0, (start.clone(), end.clone()));
        let mut context = Context::new(ThemeName::ChenGuang.theme());
        let mut target = Offscreen::new(350.0, 490.0, 2.0).unwrap();
        for _ in 0..3 {
            context.frame(&mut target, &mut app);
        }
        let bounds = button(&context, "有序列表选项");
        assert!(bounds.x1 < 350.0, "numbering stays in the toolbar");
        click(&mut context, &mut target, &mut app, "更多正文操作");
        click(&mut context, &mut target, &mut app, "链接");
        let Some(RichAction::BeginInsert {
            from,
            to,
            kind: InsertKind::Link,
        }) = app.action.take()
        else {
            panic!("overflow must route the link action");
        };
        assert_eq!((from, to), (start, end));
    }
}
