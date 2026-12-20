use super::glyphs::Glyph;
use super::{
    AnnotationTarget, RichAction, RichView,
    commands::{Command, InsertKind},
    navigation::NavigationAction,
};
use crate::Palette;
use cpui::{Color, CursorIcon, Font, IconName, Key, Rect, Response, Ui};
use noteboard_document::{Document, Format, RichFormat, SemanticAnchor, TextAlignment, TextMark};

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
    "清除文字样式",
    Command::Format(RichFormat::ClearText),
);
const NAVIGATION: [(IconName, &str, NavigationAction); 2] = [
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
    (DEFAULT_HIGHLIGHT, "浅黄"),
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
pub(crate) fn highlight_swatches(format: Format) -> &'static [(u32, &'static str)] {
    match format {
        Format::Markdown => &[(DEFAULT_HIGHLIGHT, "浅黄")],
        Format::NoteBoard => &FILLS,
    }
}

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
        Command::Format(RichFormat::Highlight(Some(DEFAULT_HIGHLIGHT)))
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
    top_bar: bool,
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
        if self.top_format_menu_open.replace(false) {
            return None;
        }
        let caption = self.caption_draft.as_deref();
        let (editor, document) = caption.map_or((&self.editor, document), |draft| {
            (&draft.editor, &draft.paragraph)
        });
        let target = editor.selection().cloned()?;
        let selection = editor.selection_rect(body)?;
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
            top_bar: false,
            view: self,
            document,
            palette,
            target: Some(target),
            action: None,
        };
        let max_width = (ui.window_size().0 - 30.).max(48.);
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
            .scroll_through()
            .px(6)
            .py(4)
            .bg(palette.bar)
            .border(1, palette.border)
            .rounded(8)
            .shadow_md()
            .children(|ui| {
                let tools = ui.container(
                    cpui::Style::row()
                        .items_center()
                        .gap(2)
                        .max_w(max_width)
                        .flex_wrap(),
                );
                let draw = |ui: &mut Ui<'_>| {
                    for index in 0..4 {
                        toolbar.selection_mark(ui, index);
                    }
                    divider(ui, palette);
                    toolbar.selection_mark(ui, 4);
                    toolbar.colors(ui, false);
                    if !self.annotation_body && caption.is_none() {
                        toolbar.selection_alignment(ui, false);
                        toolbar.annotation(ui, false);
                        toolbar.conceal(ui, false);
                    }
                    divider(ui, palette);
                    let href = toolbar
                        .target
                        .as_ref()
                        .and_then(|(a, b)| document.rich_link_at(a).zip(document.rich_link_at(b)))
                        .filter(|(left, right)| left == right)
                        .map(|((href, _, _), _)| href);
                    if selection_icon(
                        ui,
                        palette,
                        IconName::Link,
                        "设置/修改超链接",
                        href.is_some(),
                    )
                    .clicked()
                    {
                        toolbar.set(Command::Insert(InsertKind::Link));
                    }
                    if let Some(href) = href {
                        if selection_icon(ui, palette, IconName::ExternalLink, "打开链接", false)
                            .clicked()
                        {
                            toolbar.action = Some(RichAction::FollowLink(href));
                        }
                    }
                    toolbar.reset(ui);
                };
                if let Some(caption) = caption {
                    let (_, response) = tools.children_with_response(draw);
                    caption.track_tools(&response);
                } else {
                    tools.children(draw);
                }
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
        self.top_format_menu_open.set(false);
        if let Some(caption) = &self.caption_draft {
            let mut toolbar = Toolbar {
                top_bar: true,
                view: self,
                document: &caption.paragraph,
                palette,
                target: caption.editor.selection().cloned(),
                action: None,
            };
            let width = ui.available_width();
            let (_, row) = ui.row().items_center().gap(2).children_with_response(|ui| {
                toolbar.history(ui, history);
                divider(ui, palette);
                if width >= 366. {
                    for index in 0..MARKS.len() {
                        toolbar.mark(ui, index, false);
                    }
                    toolbar.colors(ui, false);
                    toolbar.button(ui, IconName::Link, "插入/编辑超链接", Command::Insert(InsertKind::Link));
                    toolbar.reset(ui);
                } else {
                    let more = toolbar_icon(ui, palette, IconName::More, "更多文字操作", false, false);
                    ui.dropdown_menu(&more).children(|ui| {
                        toolbar.menu_shown();
                        for index in 0..MARKS.len() {
                            toolbar.mark(ui, index, true);
                        }
                        toolbar.colors(ui, true);
                        toolbar.menu(ui, IconName::Link, "插入/编辑超链接", Command::Insert(InsertKind::Link));
                        toolbar.menu(ui, CLEAR_TEXT.0, CLEAR_TEXT.1, CLEAR_TEXT.2);
                    });
                }
            });
            caption.track_tools(&row);
            return match toolbar.action {
                Some(action @ RichAction::History { .. }) => Some(action),
                Some(action) => {
                    caption.pending.set(Some(action));
                    ui.request_repaint();
                    None
                }
                None => None,
            };
        }
        let mut toolbar = Toolbar {
            top_bar: true,
            view: self,
            document,
            palette,
            target: self.authoring_target(document, source_caret),
            action: None,
        };
        let width = ui.available_width();
        let selected =
            toolbar.target.as_ref().is_some_and(|(a, b)| a != b) && !self.annotation_body;
        let paragraph = toolbar
            .head()
            .and_then(|head| document.rich_paragraph_level(head))
            .unwrap_or_default()
            == 0;
        let selection_width = if selected { 68. } else { 0. };
        let labeled = width >= 754. + if paragraph { 36. } else { 0. } + selection_width;
        // Web collapses the labels of Heading, Insert and Image before moving
        // individual commands out of the row.
        let full = width >= 682. + selection_width;
        let basic = width >= 530.0;
        let compact = width < 240.0;
        let menu_only = width < 208.0;
        let history_visible = width >= 292.0;
        let lists_visible = width >= 610.0 && !self.annotation_body;
        let marks_visible = if full {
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
        if !menu_only {
            toolbar.heading(ui, labeled);
        }
        if !compact {
            divider(ui, palette);
        }
        for index in 0..marks_visible {
            toolbar.mark(ui, index, false);
        }
        if basic {
            toolbar.colors(ui, false);
            if !self.annotation_body {
                toolbar.selection_alignment(ui, false);
            }
        }
        if !self.annotation_body && !menu_only {
            if !compact {
                divider(ui, palette);
            }
            if lists_visible {
                toolbar.button(ui, IconName::List, "无序列表", Command::Bullet);
            }
            let numbering = ui
                .row()
                .px(1)
                .items_center()
                .children(|ui| self.numbering_toolbar(ui, document, source_caret, palette));
            if let Some(action) = numbering {
                toolbar.action = Some(action);
            }
            if lists_visible {
                toolbar.button(ui, IconName::SquareCheck, "待办列表", Command::Task);
            }
        }
        if !compact {
            divider(ui, palette);
        }
        if !menu_only {
            toolbar.insert(ui, labeled, !full);
        }
        if full {
            toolbar.button(
                ui,
                IconName::Link,
                "插入/编辑超链接",
                Command::Insert(InsertKind::Link),
            );
            toolbar.images(ui, labeled);
            if selected {
                toolbar.annotation(ui, false);
                toolbar.conceal(ui, false);
            }
            ui.row()
                .pl(3)
                .items_center()
                .children(|ui| divider(ui, palette));
            toolbar.reset(ui);
        } else {
            let overflow = toolbar_icon(ui, palette, IconName::More, "更多正文操作", false, false);
            ui.dropdown_menu(&overflow).children(|ui| {
                self.top_format_menu_open.set(true);
                if !history_visible {
                    ui.row().gap(2).children(|ui| toolbar.history(ui, history));
                }
                if menu_only {
                    ui.row().gap(4).children(|ui| {
                        toolbar.heading(ui, true);
                        toolbar.insert(ui, true, true);
                        if !self.annotation_body
                            && let Some(action) = self.numbering_toolbar(ui, document, source_caret, palette)
                        {
                            toolbar.action = Some(action);
                        }
                    });
                }
                for index in marks_visible..MARKS.len() {
                    toolbar.mark(ui, index, true);
                }
                if !basic {
                    toolbar.colors(ui, true);
                    if !self.annotation_body {
                        toolbar.selection_alignment(ui, true);
                    }
                }
                for (icon, label, command) in MEDIA.into_iter().chain([CLEAR_TEXT]) {
                    toolbar.menu(ui, icon, label, command);
                }
                if selected {
                    toolbar.annotation(ui, true);
                    toolbar.conceal(ui, true);
                }
                if !self.annotation_body {
                    ui.menu_separator();
                    if !lists_visible {
                        for (icon, label, command) in LISTS {
                            toolbar.menu(ui, icon, label, command);
                        }
                    }
                    toolbar.navigation_items(ui);
                    if menu_only && ui.menu_item("查找正文").icon(IconName::Search).clicked() {
                        toolbar.action = Some(RichAction::Navigate(NavigationAction::Find));
                    }
                }
            });
        }
        if !self.annotation_body && !menu_only {
            let find = toolbar_button(ui, palette, "查找", self.navigation.find_open)
                .icon(IconName::Search)
                .aria_label("查找正文")
                .tooltip("查找正文 (Ctrl+F)");
            let find = if width < 900. { find.icon_only() } else { find };
            if find.clicked() {
                toolbar.action = Some(RichAction::Navigate(NavigationAction::Find));
            }
        }
        toolbar.action
    }
}

impl Toolbar<'_> {
    fn editor(&self) -> &super::selection::Editor {
        self.view.caption_draft.as_ref().map_or(&self.view.editor, |draft| &draft.editor)
    }

    fn menu_shown(&self) {
        if let Some(caption) = &self.view.caption_draft {
            caption.tools_active.set(true);
        }
        if self.top_bar {
            self.view.top_format_menu_open.set(true);
        }
    }
    fn navigation_items(&mut self, ui: &mut Ui<'_>) {
        for (icon, label, command) in NAVIGATION {
            if ui.menu_item(label).icon(icon).clicked() {
                self.action = Some(RichAction::Navigate(command));
            }
        }
    }

    fn images(&mut self, ui: &mut Ui<'_>, labeled: bool) {
        let trigger = rich_dropdown(
            ui,
            self.palette,
            super::glyphs::Glyph::Image,
            if labeled { "图片" } else { "" },
            "图片",
            false,
            self.target.is_none(),
        );
        tool_menu(ui, &trigger, "图片", 160., 30., |ui| {
            self.menu_shown();
            self.image_items(ui);
        });
    }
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
        let icons = [
            Glyph::Heading,
            Glyph::Heading1,
            Glyph::Heading2,
            Glyph::Heading3,
            Glyph::Heading4,
            Glyph::Heading5,
            Glyph::Heading6,
        ];
        let anchor = rich_dropdown(
            ui,
            self.palette,
            icons[usize::from(level.min(6))],
            if show_label && level == 0 { &title } else { "" },
            "标题等级",
            level != 0,
            self.target.is_none(),
        );
        tool_menu(ui, &anchor, "标题等级", 260., 30., |ui| {
            self.menu_shown();
            for (heading, number) in (0..=6).zip(["", "一", "二", "三", "四", "五", "六"]) {
                let (label, icon, action) = if heading == 0 {
                    (
                        "还原为正文".to_owned(),
                        Glyph::Pilcrow,
                        RichFormat::Paragraph,
                    )
                } else {
                    (
                        format!("{number}级标题 (H{heading})"),
                        icons[usize::from(heading)],
                        RichFormat::Heading(heading),
                    )
                };
                let ink = if level == heading {
                    self.palette.accent
                } else {
                    self.palette.ink
                };
                let id = format!("markdown.heading{heading}");
                if ui
                    .menu_item(label)
                    .icon(&icon.bitmap(ink))
                    .choice(level == heading)
                    .shortcuts(self.view.editor.bindings.keys(&id))
                    .clicked()
                {
                    self.set(Command::Format(action));
                }
            }
        });
    }

    fn mark(&mut self, ui: &mut Ui<'_>, index: usize, in_menu: bool) {
        let (mark, icon_name, label) = MARKS[index];
        let active = self
            .head()
            .is_some_and(|head| self.editor().mark_active(self.document, head, mark));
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
            .is_some_and(|head| self.editor().mark_active(self.document, head, mark));
        if selection_icon(ui, self.palette, icon, label, active).clicked() {
            self.set(Command::Format(RichFormat::Mark(mark)));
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
            glyph_button(
                ui,
                self.palette,
                label,
                37.,
                28.,
                false,
                self.target.is_none(),
                Some(Rect::new(23., 9., 10., 10.)),
                |p, ink| {
                    let glyph = match icon {
                        IconName::AlignCenter => Glyph::AlignCenter,
                        IconName::AlignRight => Glyph::AlignRight,
                        IconName::AlignJustify => Glyph::AlignJustify,
                        _ => Glyph::AlignLeft,
                    };
                    p.bitmap(&glyph.bitmap(ink), Rect::new(4., 5.5, 17., 17.));
                },
            )
        };
        let menu = ui
            .dropdown_menu(&trigger)
            .metrics(166., 4., 7., 30.)
            .hover_open(true);
        let menu = if in_menu {
            menu.side(cpui::Side::Right)
        } else {
            menu
        };
        menu
            .children(|ui| {
                self.menu_shown();
                for (value, icon, label) in ALIGNMENTS {
                    if ui
                        .menu_item(label)
                        .icon(icon)
                        .choice(value.as_attr() == align)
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
        } else if let Some(id) = self.selection_annotation() {
            let trigger = rich_dropdown(
                ui,
                self.palette,
                Glyph::Ellipsis,
                "",
                "更多文字操作",
                false,
                false,
            );
            ui.dropdown_menu(&trigger)
                .hover_open(true)
                .children(|ui| {
                    self.menu_shown();
                    if ui.menu_item("移除说明").icon(IconName::Close).clicked() {
                        self.action = Some(RichAction::RemoveAnnotation(id));
                    }
                    ui.menu_separator();
                    ui.menu_item(label)
                        .icon(IconName::EyeOff)
                        .checked(active)
                        .clicked()
                })
                .unwrap_or(false)
        } else {
            toolbar_icon(ui, self.palette, IconName::EyeOff, label, active, false).clicked()
        };
        if clicked {
            self.set(Command::Format(RichFormat::Mark(TextMark::Conceal)));
        }
    }

    fn selection_annotation(&self) -> Option<String> {
        let (a, b) = self.target.as_ref()?;
        self.view
            .editor
            .annotation_at(self.document, a)
            .filter(|id| self.view.editor.annotation_at(self.document, b) == Some(id))
            .filter(|id| self.document.rich_annotation(id).is_some())
            .map(str::to_owned)
    }

    fn annotation(&mut self, ui: &mut Ui<'_>, in_menu: bool) {
        let Some((a, b)) = self.target.as_ref() else {
            return;
        };
        let existing = self.selection_annotation();
        let (icon, label) = if existing.is_some() {
            (IconName::MessageSquare, "编辑说明")
        } else {
            (IconName::Help, "添加说明")
        };
        let clicked = if in_menu {
            ui.menu_item(label).icon(icon).clicked()
        } else {
            toolbar_icon(ui, self.palette, icon, label, existing.is_some(), false).clicked()
        };
        if clicked {
            let target = existing.as_ref().map_or_else(
                || AnnotationTarget::Selection(a.clone(), b.clone()),
                |id| AnnotationTarget::Existing(id.to_owned()),
            );
            self.action = Some(RichAction::OpenAnnotation(target));
        }
        if in_menu
            && let Some(id) = existing
            && ui.menu_item("移除说明").icon(IconName::Close).clicked()
        {
            self.action = Some(RichAction::RemoveAnnotation(id));
        }
    }

    fn command_active(&self, command: &Command) -> bool {
        let expected = match command {
            Command::Bullet => "bulletList",
            Command::Task => "taskList",
            Command::Insert(InsertKind::Link) => return self.head()
                .is_some_and(|at| self.document.rich_link_at(at).is_some()),
            _ => return false,
        };
        self.head().is_some_and(|at| {
            let Some(mut node) = self.document.block_slice().get(at.block_index)
                .and_then(|block| block.node.as_ref()) else { return false };
            let mut active = false;
            for &index in &at.path {
                let kind = super::kind(node);
                if matches!(kind, "bulletList" | "orderedList" | "taskList") {
                    active = kind == expected;
                }
                let Some(next) = super::children(node).get(index) else { return false };
                node = next;
            }
            active
        })
    }

    fn button(&mut self, ui: &mut Ui<'_>, icon_name: IconName, label: &str, command: Command) {
        if toolbar_icon(
            ui,
            self.palette,
            icon_name,
            label,
            self.command_active(&command),
            self.target.is_none(),
        )
        .clicked()
        {
            self.set(command);
        }
    }

    fn menu(&mut self, ui: &mut Ui<'_>, icon: IconName, label: &str, command: Command) {
        let item = ui.menu_item(label);
        let item = if matches!(command, Command::Format(RichFormat::ClearText)) {
            item.shortcuts(self.view.editor.bindings.keys("markdown.clearStyles"))
        } else {
            item
        };
        if item
            .icon(icon)
            .checked(self.command_active(&command))
            .disabled(self.target.is_none())
            .clicked()
        {
            self.set(command);
        }
    }

    fn reset(&mut self, ui: &mut Ui<'_>) {
        let (_, label, command) = CLEAR_TEXT;
        ui.row().items_center().children(|ui| {
            let clear = glyph_button(
                ui,
                self.palette,
                "清除文字样式",
                26.,
                28.,
                false,
                self.target.is_none(),
                None,
                |p, ink| {
                    p.bitmap(
                        &Glyph::RemoveFormatting.bitmap(ink),
                        Rect::new(5.5, 6.5, 15., 15.),
                    );
                },
            );
            if let Some(shortcut) = self.view.editor.bindings.first("markdown.clearStyles") {
                ui.tooltip(&clear, format!("{label}  {shortcut}"));
            }
            if clear.clicked() {
                self.set(command.clone());
            }
            if self.view.caption_draft.is_some() {
                return;
            }
            let anchor = split_arrow(ui, self.palette, "清除与还原选项", 20., false, self.target.is_none());
            tool_menu(ui, &anchor, "清除与还原选项", 292., 51., |ui| {
                self.menu_shown();
                let disabled = self.target.is_none();
                if ui
                    .menu_item(label)
                    .icon(&Glyph::RemoveFormatting.bitmap(self.palette.ink))
                    .description("保留链接、列表和内容")
                    .shortcuts(
                        self.view
                            .editor
                            .bindings
                            .first("markdown.clearStyles")
                            .as_slice(),
                    )
                    .disabled(disabled)
                    .clicked()
                {
                    self.set(command);
                }
                ui.menu_separator();
                if ui
                    .menu_item("还原为正文")
                    .icon(&Glyph::Pilcrow.bitmap(self.palette.ink))
                    .description("取消标题、列表或引用，保留文字样式")
                    .shortcuts(
                        self.view
                            .editor
                            .bindings
                            .first("markdown.heading0")
                            .as_slice(),
                    )
                    .disabled(disabled)
                    .clicked()
                {
                    self.set(Command::Format(RichFormat::Paragraph));
                }
            });
        });
    }

    fn insert(&mut self, ui: &mut Ui<'_>, show_label: bool, media_hidden: bool) {
        let insert = rich_dropdown(
            ui,
            self.palette,
            Glyph::SquarePlus,
            if show_label { "插入" } else { "" },
            "插入",
            false,
            self.target.is_none(),
        );
        tool_menu(ui, &insert, "插入", 176., 30., |ui| {
            self.menu_shown();
            self.insert_items(ui, media_hidden);
        });
    }

    fn colors(&mut self, ui: &mut Ui<'_>, in_menu: bool) {
        let format = self.document.format();
        let previous = text_style_preference(format);
        let mut colors = previous;
        let marks = self
            .head()
            .map(|head| self.editor().marks(self.document, head))
            .unwrap_or_default();
        let mark_color = |kind| {
            marks
                .iter()
                .find(|mark| super::kind(mark) == kind)
                .and_then(|mark| mark["attrs"]["color"].as_str())
                .and_then(|value| u32::from_str_radix(value.trim_start_matches('#'), 16).ok())
        };
        let current = (mark_color("textColor"), mark_color("highlight"));
        const CHOOSE: &str = "选择文字颜色与高亮";
        let disabled = self.target.is_none();
        let palette = self.palette;
        ui.row().items_center().children(|ui| {
            if toolbar_color_preview(ui, palette, colors, current != (None, None), disabled) {
                let (color, highlight) = colors;
                self.set(Command::Format(RichFormat::TextStyle { color, highlight }));
            }
            let arrow = if in_menu {
                toolbar_button(ui, palette, CHOOSE, false)
                    .w(22)
                    .metrics(28.0, 0.0, 5.0, 12.0, 12.0)
                    .icon(IconName::ChevronRight)
                    .icon_only()
                    .tooltip(CHOOSE)
                    .disabled(disabled)
                    .response()
            } else {
                split_arrow(ui, palette, CHOOSE, 22., false, disabled)
            };
            let menu = ui
                .dropdown_menu(&arrow)
                .metrics(234., 10., 8., 28.)
                .hover_open(!disabled);
            let menu = if in_menu {
                menu.side(cpui::Side::Right)
            } else {
                menu
            };
            menu
                .children(|ui| {
                    self.menu_shown();
                    ui.column().w_fill().gap(9).children(|ui| {
                        if let Some(value) = style_swatches(
                            ui,
                            palette,
                            "文字颜色",
                            "默认文字颜色",
                            &INKS,
                            true,
                            current.0,
                        ) {
                            colors.0 = value;
                            self.set(Command::Format(RichFormat::TextColor(value)));
                        }
                        if let Some(value) = style_swatches(
                            ui,
                            palette,
                            "高亮",
                            "透明",
                            highlight_swatches(format),
                            false,
                            current.1,
                        ) {
                            colors.1 = value;
                            self.set(Command::Format(RichFormat::Highlight(value)));
                        }
                        if ui
                            .button("重置")
                            .aria_label("重置文字颜色与高亮")
                            .outline()
                            .metrics(30., 8., 5., 12., 14.)
                            .w_fill()
                            .clicked()
                        {
                            colors = (None, None);
                            self.set(Command::Format(RichFormat::TextStyle {
                                color: None,
                                highlight: None,
                            }));
                        }
                    });
                });
        });
        remember_text_style(ui, format, previous, colors);
    }
}

fn toolbar_color_preview(
    ui: &mut Ui<'_>,
    palette: Palette,
    (color, highlight): (Option<u32>, Option<u32>),
    active: bool,
    disabled: bool,
) -> bool {
    const APPLY: &str = "应用文字颜色与高亮";
    let fill = highlight.map(|value| screen_fill(Color::hex(value), palette));
    let ink = screen_ink(
        color.map(Color::hex).unwrap_or(palette.ink),
        fill.unwrap_or(palette.paper),
    );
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
        if active {
            p.rounded(bounds, 5., palette.accent);
            p.rounded(
                bounds.inset(1., 1.),
                4.,
                palette
                    .bar
                    .mix(palette.selected.alpha(1.), palette.selected.a),
            );
        } else if p.response().pressed() {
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
    if let Some(glyph) = toolbar_glyph(icon) {
        return glyph_button(ui, palette, label, 32., 32., active, false, None, |p, ink| {
            p.bitmap(&glyph.bitmap(ink), Rect::new(8., 8., 16., 16.));
        });
    }
    selection_button(ui, palette, label, active)
        .icon(icon)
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
    split_arrow(ui, palette, label, 16., active, disabled)
}

pub(super) fn split_arrow(
    ui: &mut Ui<'_>, palette: Palette, label: &str, width: f32, active: bool, disabled: bool,
) -> Response {
    ui.key(("format-arrow", label), |ui| {
        toolbar_button(ui, palette, label, active)
            .w(width)
            .metrics(28.0, 0.0, 5.0, 12.0, 12.0)
            .menu_chevron()
            .icon_only()
            .tooltip(label)
            .disabled(disabled)
            .response()
    })
}

pub(crate) fn toolbar_icon(
    ui: &mut Ui<'_>,
    palette: Palette,
    icon: IconName,
    label: &str,
    active: bool,
    disabled: bool,
) -> Response {
    if let Some(glyph) = toolbar_glyph(icon) {
        return glyph_button(ui, palette, label, 29., 28., active, disabled, None, |p, ink| {
            let weight = match icon {
                IconName::Bold
                | IconName::Italic
                | IconName::Underline
                | IconName::Strikethrough
                | IconName::Code => 24,
                IconName::Undo | IconName::Redo | IconName::List | IconName::SquareCheck => 22,
                _ => 20,
            };
            p.bitmap(
                &glyph.stroked_bitmap(ink, weight),
                Rect::new(7., 6.5, 15., 15.),
            );
        });
    }
    toolbar_button(ui, palette, label, active)
        .icon(icon)
        .icon_only()
        .tooltip(label)
        .disabled(disabled)
        .response()
}

pub(crate) fn divider(ui: &mut Ui<'_>, palette: Palette) {
    ui.canvas(7.0, 16.0).decorative().paint(|p| {
        p.rect(Rect::new(3.0, 0.0, 1.0, 16.0), palette.border);
    });
}

fn toolbar_glyph(icon: IconName) -> Option<Glyph> {
    Some(match icon {
        IconName::Bold => Glyph::Bold,
        IconName::Italic => Glyph::Italic,
        IconName::Underline => Glyph::Underline,
        IconName::Strikethrough => Glyph::Strikethrough,
        IconName::Code => Glyph::Code,
        IconName::Link => Glyph::Link2,
        IconName::Image => Glyph::Image,
        IconName::Undo => Glyph::Undo2,
        IconName::Redo => Glyph::Redo2,
        IconName::List => Glyph::List,
        IconName::SquareCheck => Glyph::SquareCheck,
        IconName::ExternalLink => Glyph::ExternalLink,
        IconName::EyeOff => Glyph::EyeOff,
        IconName::More => Glyph::Ellipsis,
        IconName::Help | IconName::MessageSquare => Glyph::CircleHelp,
        _ => return None,
    })
}

// Neighbouring menus can coexist during fade-out. Give each a stable overlay
// identity, and use its actual open state for keyboard, click and hover.
fn tool_menu(
    ui: &mut Ui<'_>,
    trigger: &Response,
    label: &str,
    width: f32,
    height: f32,
    show: impl FnOnce(&mut Ui<'_>),
) {
    let theme = ui.theme().with_font_size(12.);
    ui.key(("format-menu", label), |ui| {
        ui.with_theme(theme, |ui| {
            ui.dropdown_menu(trigger)
                .metrics(width, 4., 7., height)
                .hover_open(true)
                .children(show)
        })
    });
}

pub(super) fn rich_dropdown(
    ui: &mut Ui<'_>,
    palette: Palette,
    glyph: Glyph,
    title: &str,
    label: &str,
    active: bool,
    disabled: bool,
) -> Response {
    let width = if title.is_empty() { 43. } else { 79. };
    let labeled = !title.is_empty();
    glyph_button(
        ui,
        palette,
        label,
        width,
        28.,
        active,
        disabled,
        Some(Rect::new(width - if labeled { 21. } else { 19. }, 8., 12., 12.)),
        |p, ink| {
            p.bitmap(
                &glyph.bitmap(ink),
                Rect::new(if labeled { 9. } else { 7. }, 6.5, 15., 15.),
            );
            if !title.is_empty() {
                p.text(Font::ui(12.), (28., 6.), title, ink);
            }
        },
    )
}

pub(super) fn glyph_button(
    ui: &mut Ui<'_>,
    palette: Palette,
    label: &str,
    width: f32,
    height: f32,
    active: bool,
    disabled: bool,
    arrow: Option<Rect>,
    paint: impl FnOnce(&mut cpui::Painter<'_>, Color),
) -> Response {
    ui.key(("rich-tool", label), |ui| {
        ui.stack().w(width).h(height).children(|ui| {
            let response = toolbar_button(ui, palette, "", false)
                .w(width)
                .metrics(height, 0., 5., 12., 15.)
                .disabled(disabled)
                .aria_label(label)
                .tooltip(label)
                .response();
            let active = active || (arrow.is_some() && height == 32. && ui.popup_open(&response));
            let ink = if active {
                palette.accent
            } else if height == 32. || response.hovered() {
                palette.ink
            } else {
                palette.muted
            };
            let arrow = arrow.map(|rect| (rect, ui.menu_turn(&response)));
            ui.canvas(width, height).decorative().paint(|p| {
                if active {
                    let rect = Rect::new(0., 0., width, height);
                    if height == 32. {
                        p.rounded(rect, 6., palette.selected);
                    } else {
                        p.rounded(rect, 5., palette.accent);
                        let fill = palette
                            .bar
                            .mix(palette.selected.alpha(1.), palette.selected.a);
                        p.rounded(rect.inset(1., 1.), 4., fill);
                    }
                }
                let ink = ink.alpha(if disabled { 0.38 } else { 1. });
                paint(p, ink);
                if let Some((rect, turn)) = arrow {
                    p.menu_arrow(rect, ink, turn);
                }
            });
            response
        })
    })
}

#[path = "toolbar_colors.rs"]
mod color_display;
pub(crate) use color_display::{DEFAULT_HIGHLIGHT, remember_text_style, text_style_preference};
#[path = "toolbar_insert.rs"]
mod insert_menu;
pub(crate) use color_display::style_swatches;
pub(super) use color_display::{screen_fill, screen_ink};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::palette::ThemeName;
    use cpui::{App, Context, Offscreen};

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
        let mut document = Document::empty(Format::NoteBoard);
        document.sync_source("正文 选中").unwrap();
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
            if label == "浅蓝" {
                app.document = Document::empty(Format::NoteBoard);
                app.document.sync_source("别处 文字").unwrap();
                app.view = RichView::new();
                app.view.restore_selection(0, (start.clone(), end.clone()));
                ctx = Context::new(ThemeName::MoYe.theme());
                for _ in 0..3 {
                    ctx.frame(&mut target, &mut app);
                }
            }
        }

        app.document = Document::open(Format::Markdown, "别处 文字");
        app.view = RichView::new();
        app.view.restore_selection(0, (start, end));
        ctx = Context::new(ThemeName::ChenGuang.theme());
        for _ in 0..3 {
            ctx.frame(&mut target, &mut app);
        }
        click(&mut ctx, &mut target, &mut app, "应用文字颜色与高亮");
        assert!(matches!(
            app.action.take(),
            Some(RichAction::FormatSelection {
                format: RichFormat::TextStyle {
                    color: Some(0xa16207),
                    highlight: Some(DEFAULT_HIGHLIGHT),
                },
                ..
            })
        ));
        click(&mut ctx, &mut target, &mut app, "选择文字颜色与高亮");
        assert!(
            ctx.accessibility()
                .nodes
                .iter()
                .all(|(_, node)| node.label() != Some("浅蓝"))
        );
        click(&mut ctx, &mut target, &mut app, "透明");
        assert!(matches!(
            app.action.take(),
            Some(RichAction::FormatSelection {
                format: RichFormat::Highlight(None),
                ..
            })
        ));
        assert_eq!(
            text_style_preference(Format::NoteBoard),
            (Some(0xa16207), Some(0xbfdbfe))
        );
    }

    #[test]
    fn nested_insert_menus_preserve_the_target_and_template_dimensions() {
        let document = Document::open(Format::Markdown, "正文");
        let at = document.semantic_anchor_at(0).unwrap();
        let mut app = Panel {
            view: RichView::new(),
            document,
            action: None,
        };
        app.view.restore_selection(0, (at.clone(), at.clone()));
        let mut theme = ThemeName::MoYe.theme();
        theme.motion = 0.;
        let mut ctx = Context::new(theme);
        let mut surface = Offscreen::new(1000., 680., 1.).unwrap();
        for _ in 0..3 {
            ctx.frame(&mut surface, &mut app);
        }
        for label in ["插入", "表格", "标准表格 (3x3)"] {
            click(&mut ctx, &mut surface, &mut app, label);
        }
        let Some(RichAction::InsertCommandBlock { from, to, node }) = app.action.take() else {
            panic!("expected a selected table template");
        };
        assert_eq!((from, to), (at.clone(), at.clone()));
        assert_eq!(node["content"].as_array().unwrap().len(), 3);
        assert_eq!(node["content"][1]["content"].as_array().unwrap().len(), 3);

        for label in ["图片", "六宫格"] {
            click(&mut ctx, &mut surface, &mut app, label);
        }
        let Some(RichAction::PasteSelection {
            from, to, nodes, ..
        }) = app.action.take()
        else {
            panic!("expected an image grid");
        };
        assert_eq!((from, to), (at.clone(), at));
        assert_eq!(nodes[0]["attrs"]["columns"], 3);
        assert_eq!(nodes[0]["content"].as_array().unwrap().len(), 6);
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
