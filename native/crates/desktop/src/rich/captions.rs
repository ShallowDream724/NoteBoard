//! Attribute captions own one inline paragraph while focused. Only the owning
//! block is published, so history, saving and recovery stay with the note.
use super::{
    Draw, RichAction, RichView, attr, children,
    commands::{InsertDraft, InsertKind},
    editing,
    inline::Style,
    kind, selection,
};
use cpui::{Color, Key, Rect, Shortcut, Ui};
use noteboard_document::{Document, EditError, RichFormat, SemanticAnchor, authored_block};
use serde_json::{Value, json};
use std::{borrow::Cow, cell::Cell};

pub(super) struct Draft {
    at: SemanticAnchor,
    source: String,
    owner: String,
    pub(super) paragraph: Document,
    pub(super) editor: selection::Editor,
    pub(super) link: Option<InsertDraft>,
    pub(super) pending: Cell<Option<RichAction>>,
    pub(super) tools_active: Cell<bool>,
    blur: bool,
    focused: bool,
    pub(super) mounted: bool,
}

fn text_runs(text: &str) -> Vec<Value> {
    let mut runs = Vec::new();
    for (index, line) in text
        .replace("\r\n", "\n")
        .replace('\r', "\n")
        .split('\n')
        .enumerate()
    {
        if index != 0 {
            runs.push(json!({"type":"hardBreak"}));
        }
        if !line.is_empty() {
            runs.push(json!({"type":"text","text":line}));
        }
    }
    runs
}

fn caption_runs(node: &Value) -> Option<Cow<'_, [Value]>> {
    match node["attrs"]["captionContent"]
        .as_array()
        .filter(|runs| !runs.is_empty())
    {
        Some(runs) => runs
            .iter()
            .all(|run| matches!(kind(run), "text" | "hardBreak"))
            .then(|| Cow::Borrowed(runs.as_slice())),
        None => Some(Cow::Owned(text_runs(attr(node, "caption")))),
    }
}

fn caption_text(runs: &[Value]) -> String {
    runs.iter()
        .map(|leaf| {
            if kind(leaf) == "hardBreak" {
                "\n"
            } else {
                leaf["text"].as_str().unwrap_or_default()
            }
        })
        .collect()
}

fn paragraph(runs: &[Value]) -> Document {
    Document::from_markdown_source(authored_block(&json!({"type":"paragraph","content":runs})))
}

impl Draft {
    pub(super) fn new(document: &Document, at: SemanticAnchor) -> Option<Self> {
        let node = document.rich_subtree_node(&at)?;
        let label = match kind(node) {
            "table" => "表注",
            "image" => "图片图注",
            "imageCollection" => "图集图注",
            _ => return None,
        };
        let mut draft = Self {
            at,
            owner: kind(node).into(),
            source: attr(node, "src").into(),
            paragraph: paragraph(&caption_runs(node)?),
            editor: selection::Editor::default(),
            link: None,
            pending: Cell::new(None),
            tools_active: Cell::new(false),
            blur: false,
            focused: false,
            mounted: false,
        };
        draft.editor.caption_label = Some(label);
        draft
            .editor
            .set_caret(selection::paragraph_edge(0, draft.runs(), true));
        Some(draft)
    }

    pub(super) fn track_tools(&self, response: &cpui::Response) {
        if response.hovered() || response.pressed() {
            self.tools_active.set(true);
        }
    }

    pub(super) fn block(&self) -> usize {
        self.at.block_index
    }

    fn runs(&self) -> &[Value] {
        self.paragraph
            .block_slice()
            .first()
            .and_then(|block| block.node.as_ref())
            .map_or(&[], children)
    }

    pub(super) fn sync(&mut self, document: &Document) -> bool {
        let Some(node) = document
            .rich_subtree_node(&self.at)
            .filter(|node| kind(node) == self.owner && attr(node, "src") == self.source)
        else {
            return false;
        };
        let Some(runs) = caption_runs(node) else {
            return false;
        };
        if runs.as_ref() != self.runs() {
            // Undo and redo replace the parent's attributes without running
            // the caption editor. Rebuild only the one editable paragraph.
            self.paragraph = paragraph(&runs);
            self.editor.clear_selection();
            self.editor
                .set_caret(selection::paragraph_edge(0, self.runs(), true));
        }
        true
    }

    fn edit(&mut self, action: RichAction) -> Result<bool, EditError> {
        let revision = self.paragraph.revision();
        let selection = match action {
            RichAction::FormatSelection { from, to, format }
                if format.is_typing_style() || matches!(format, RichFormat::Link(_)) =>
            {
                if from == to && format.is_typing_style() {
                    self.editor.apply_style(&self.paragraph, &to, &format);
                    return Ok(false);
                }
                self.paragraph.format_rich_selection(&from, &to, format)?
            }
            action => {
                let (from, to, runs) = match action {
                    RichAction::ReplaceSelection { from, to, text } => (from, to, text_runs(&text)),
                    RichAction::PasteSelection {
                        from, to, nodes, ..
                    } if nodes.iter().all(|line| kind(line) == "paragraph") => {
                        let mut runs = Vec::new();
                        for (index, line) in nodes.iter().enumerate() {
                            if index > 0 {
                                runs.push(json!({"type":"hardBreak"}));
                            }
                            runs.extend(
                                children(line)
                                    .iter()
                                    .filter(|leaf| leaf["text"] != "")
                                    .cloned(),
                            );
                        }
                        (from, to, runs)
                    }
                    _ => return Ok(false),
                };
                let node = json!({"type":"paragraph","content":runs});
                let caret =
                    self.paragraph
                        .replace_rich_selection_with_nodes(&from, &to, &[node])?;
                (caret.clone(), caret)
            }
        };
        self.editor
            .restore_selection(self.paragraph.revision(), selection);
        Ok(self.paragraph.revision() != revision)
    }

    fn publish(&self, target: &mut Value) {
        let runs = self.runs();
        if runs.is_empty() {
            if let Some(attrs) = target["attrs"].as_object_mut() {
                attrs.remove("caption");
                attrs.remove("captionContent");
            }
        } else {
            target["attrs"]["caption"] = json!(caption_text(runs).trim());
            target["attrs"]["captionContent"] = json!(runs);
        }
    }
}

impl Draw<'_, '_> {
    pub(super) fn needs_caption_button(&self, node: &Value) -> bool {
        self.content.note_layout
            && !self.editing_caption()
            && attr(node, "caption").is_empty()
            && !node["attrs"]["captionContent"]
                .as_array()
                .is_some_and(|runs| !runs.is_empty())
    }

    /// One line of caption text. An empty caption's placeholder takes exactly
    /// this height so that opening the editor in its place moves nothing.
    pub(super) fn caption_line(&self) -> f32 {
        let presentation = self.content.presentation;
        presentation.caption_size() * presentation.line_height
    }

    fn caption_style(&self) -> selection::TextStyle<'static> {
        let presentation = self.content.presentation;
        selection::TextStyle {
            base: Style::base(presentation.caption_size(), false, self.content.palette.muted),
            alignment: "center",
            line_spacing: presentation.line_height,
            render_math: false,
            font_revision: presentation.font_revision,
        }
    }

    pub(super) fn draw_caption_preview(&mut self, ui: &mut Ui<'_>, node: &Value) -> bool {
        if !self.content.note_layout {
            return false;
        }
        let Some(runs) = caption_runs(node) else {
            return false;
        };
        let link = selection::caption_preview(
            ui,
            self.version,
            &runs,
            &caption_text(&runs),
            self.caption_style(),
            self.content.palette,
            !self.content.read_only,
        );
        if let Some(href) = link {
            *self.action = Some(RichAction::FollowLink(href));
        }
        true
    }

    /// The table uses the actual button bounds to keep selection handles clear.
    pub(super) fn caption_or_add(&mut self, ui: &mut Ui<'_>, node: &Value, owner: Rect) -> Rect {
        if !self.needs_caption_button(node) {
            self.caption(ui, node);
            return Rect::default();
        }
        let line = self.caption_line();
        if self.content.read_only {
            ui.column().w_fill().h(line);
            return Rect::default();
        }
        let label = if kind(node) == "table" {
            "添加表注"
        } else {
            "添加图注"
        };
        let palette = self.content.palette;
        let show = !self.content.placing && ui.input().pointer.is_some_and(|(x, y)| {
            x >= owner.x && x < owner.right() && y >= owner.y && y < owner.bottom() + 38.
        });
        ui.column().w_fill().h(line).items_center().justify_center().children(|ui| {
            let clear = Color::hex(0).alpha(0.);
            let button = ui
                .button(label)
                .aria_label(label)
                .w(64)
                .metrics(line.min(24.), 8., 4., 12., 14.)
                .ghost()
                .colors(
                    clear,
                    palette.hover,
                    palette.active,
                    if show { palette.faint } else { clear },
                    palette.muted,
                )
                .response();
            if button.clicked() {
                self.begin_caption();
            }
            button.rect()
        })
    }

    pub(super) fn begin_caption(&mut self) {
        *self.action = Some(RichAction::BeginCaption(SemanticAnchor {
            block_index: self.index,
            path: self.path.clone(),
            byte_in_value: 0,
        }));
    }

    pub(super) fn editing_caption(&self) -> bool {
        !self.content.read_only && self.caption_draft
            .as_ref()
            .is_some_and(|draft| draft.at.block_index == self.index && draft.at.path == self.path)
    }

    pub(super) fn draw_caption_editor(&mut self, ui: &mut Ui<'_>) {
        let style = self.caption_style();
        let Some(draft) = self.caption_draft.as_mut() else {
            return;
        };
        draft.mounted = true;
        let palette = self.content.palette;
        let version = draft.paragraph.revision();
        draft.editor.bindings.clone_from(&self.editor.bindings);
        draft.editor.begin(false, &draft.paragraph, version, 0, 0, false);
        let runs: &[Value] = draft
            .paragraph
            .block_slice()
            .first()
            .and_then(|block| block.node.as_ref())
            .map_or(&[], children);
        let (click, field) = ui.column().w_fill().children_with_response(|ui| {
            draft.editor.draw(
                ui,
                self.version,
                0,
                &[],
                runs,
                self.content.dpi,
                style,
                palette,
            )
        });
        if draft.link.is_some() {
            return;
        }
        let focused = draft.editor.keyboard_block().is_some();
        let input = ui.input();
        let finish = input.keys.contains(&Key::Escape)
            || input.shortcuts.contains(&Shortcut::command(Key::Enter));
        let outside = input.pressed
            && input
                .pointer
                .is_some_and(|(x, y)| !field.rect().contains(x, y));
        if input.preedit.is_empty() && finish {
            ui.clear_focus();
            self.caption_draft.take();
            ui.request_repaint();
            return;
        }
        draft.blur = input.preedit.is_empty() && (outside || draft.focused && !focused);
        draft.focused |= focused;
        let edit = draft.editor.finish(
            ui,
            &draft.paragraph,
            palette,
            self.content.path,
            self.content.viewport,
        );
        match click {
            Some(selection::InlineClick::EditLink(index)) => {
                let at = SemanticAnchor {
                    block_index: 0,
                    path: vec![index],
                    byte_in_value: 0,
                };
                draft.pending.set(Some(RichAction::BeginInsert {
                    from: at.clone(),
                    to: at,
                    kind: InsertKind::Link,
                }));
            }
            Some(selection::InlineClick::FollowLink(href)) => {
                *self.action = Some(RichAction::FollowLink(href))
            }
            _ if !matches!(edit, None | Some(RichAction::MoveSelection(_))) => {
                draft.pending.set(edit)
            }
            _ => {}
        }
    }
}

impl RichView {
    pub(super) fn caption_tools(
        &mut self,
        ui: &mut Ui<'_>,
        document: &Document,
        body: Rect,
        palette: crate::Palette,
    ) -> Option<RichAction> {
        let dialog = self.caption_draft.as_ref()?.link.is_some();
        let toolbar = if dialog {
            None
        } else {
            self.selected_text_toolbar(ui, document, body, palette)
        };
        let draft = self.caption_draft.as_mut()?;
        let active = draft.tools_active.replace(false);
        let mut action = toolbar.or(draft.pending.take());
        if let Some(link) = &mut draft.link {
            action = link.show(ui, None, palette);
            if link.showing(ui) {
                return None;
            }
            draft.link = None;
            draft.blur = false;
            draft.focused = false;
            if let Some(selection) = draft.editor.selection().cloned() {
                draft
                    .editor
                    .restore_selection(draft.paragraph.revision(), selection);
            }
            ui.request_repaint();
        } else if draft.blur && !active && action.is_none() {
            self.caption_draft = None;
            ui.request_repaint();
            return None;
        }
        let action = action?;
        ui.request_repaint();
        match action {
            RichAction::BeginInsert {
                from,
                to,
                kind: InsertKind::Link,
            } => {
                draft.link = Some(InsertDraft::new(
                    &draft.paragraph,
                    from,
                    to,
                    InsertKind::Link,
                ));
                None
            }
            action @ (RichAction::FollowLink(_) | RichAction::Rejected(_)) => Some(action),
            action => match draft.edit(action) {
                Ok(true) => editing::rewrite_node(
                    document.block_slice().get(draft.at.block_index)?,
                    &draft.at.path,
                    |node| draft.publish(node),
                ),
                Ok(false) => None,
                Err(error) => Some(RichAction::Rejected(error.to_string())),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        format::{FileFormat, FileKind},
        palette::ThemeName,
        rich::handle_rich_action,
        tab::Tab,
    };
    use cpui::{App, Context, Offscreen};

    struct Pane(Tab);

    impl App for Pane {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            let loaded = self.0.ready_mut().unwrap();
            let note = loaded.note.as_mut().unwrap();
            let top = ui.row().w_fill().h(36).children(|ui| {
                note.view.formatting_toolbar(
                    ui,
                    &note.document,
                    0,
                    ThemeName::ChenGuang.palette(),
                    [true, false],
                )
            });
            let body = note.view.show(
                ui,
                &note.document,
                loaded.source.revision(),
                0,
                0,
                ThemeName::ChenGuang.palette(),
                664.,
                None,
            );
            if let Some(action) = top.or(body) {
                handle_rich_action(loaded, action).unwrap();
                ui.request_repaint();
            }
        }
    }

    fn bounds_for(cx: &Context, label: &str) -> cpui::accesskit::Rect {
        cx.accessibility()
            .nodes
            .iter()
            .find_map(|(_, item)| {
                (item.value() == Some(label) || item.label() == Some(label))
                    .then(|| item.bounds())
                    .flatten()
            })
            .unwrap_or_else(|| panic!("missing {label}"))
    }

    #[test]
    fn caption_toolbar_and_link_dialog_never_edit_the_body() {
        let image = json!({"type":"image","attrs":{"src":"missing.png","caption":"图注"}});
        let mut pane = Pane(Tab::draft(1, FileFormat::draft(FileKind::Markdown)));
        let tab = pane.0.ready_mut().unwrap();
        tab.source
            .replace(0..0, &format!("正文\n\n{}", authored_block(&image)));
        tab.sync_note().unwrap();
        let note = tab.note.as_mut().unwrap();
        note.view.caption_draft = Some(Box::new(
            Draft::new(&note.document, SemanticAnchor::block(1)).unwrap(),
        ));
        let mut cx = Context::new(ThemeName::ChenGuang.theme());
        let mut surface = Offscreen::new(760., 700., 1.).unwrap();
        for _ in 0..5 {
            cx.frame(&mut surface, &mut pane);
        }
        cx.input.keys.push(Key::SelectAll);
        for _ in 0..4 {
            cx.frame(&mut surface, &mut pane);
        }
        for label in ["加粗", "斜体 (Ctrl+I)"] {
            let bounds = cx
                .accessibility()
                .nodes
                .iter()
                .find_map(|(_, item)| {
                    (item.label() == Some(label))
                        .then(|| item.bounds())
                        .flatten()
                })
                .unwrap_or_else(|| panic!("missing {label}"));
            cx.input.pointer = Some((
                (bounds.x0 + bounds.x1) as f32 * 0.5,
                (bounds.y0 + bounds.y1) as f32 * 0.5,
            ));
            cx.frame(&mut surface, &mut pane);
            cx.input.pressed = true;
            cx.input.down = true;
            cx.frame(&mut surface, &mut pane);
            cx.input.released = true;
            cx.input.down = false;
            for _ in 0..4 {
                cx.frame(&mut surface, &mut pane);
            }
            assert!(
                pane.0
                    .ready()
                    .unwrap()
                    .note
                    .as_ref()
                    .unwrap()
                    .view
                    .caption_draft
                    .is_some(),
                "{label}"
            );
        }
        cx.input.shortcuts.push(Shortcut::command('k'));
        for _ in 0..6 {
            cx.frame(&mut surface, &mut pane);
        }
        cx.input.text = "./日落.md".into();
        cx.frame(&mut surface, &mut pane);
        cx.input.keys.push(Key::Enter);
        for _ in 0..3 {
            cx.frame(&mut surface, &mut pane);
        }
        let note = pane.0.ready().unwrap().note.as_ref().unwrap();
        let blocks = note.document.block_slice();
        assert_eq!(
            blocks[0].node.as_ref().unwrap()["content"][0],
            json!({"type":"text","text":"正文"})
        );
        let edited = &blocks[1].node.as_ref().unwrap()["attrs"]["captionContent"][0];
        assert_eq!(edited["text"], "图注");
        let marks = edited["marks"].as_array().unwrap();
        assert!(marks.iter().any(|mark| kind(mark) == "bold"), "{edited}");
        assert!(marks.iter().any(|mark| kind(mark) == "italic"), "{edited}");
        assert!(
            marks.iter().any(|mark| attr(mark, "href") == "./日落.md"),
            "{edited}"
        );
    }

    #[test]
    fn single_click_edits_the_caption_in_place_and_undo_preserves_the_figure() {
        let image = json!({"type":"image","attrs":{"src":"missing.png","alt":"替代文本"}});
        let slot = json!({"type":"imageSlot","content":[image]});
        let cell = json!({"type":"tableCell","content":[{"type":"paragraph"}]});
        for mut node in [
            image,
            json!({"type":"table","content":[{"type":"tableRow","content":[cell]}]}),
            json!({"type":"imageCollection","attrs":{"layout":"grid","columns":1},"content":[slot]}),
            json!({"type":"imageCollection","attrs":{"layout":"carousel","columns":2},"content":[slot,slot]}),
        ] {
            node["attrs"]["caption"] = json!("初始题注");
            let original = authored_block(&node);
            let mut pane = Pane(Tab::draft(1, FileFormat::draft(FileKind::Markdown)));
            let tab = pane.0.ready_mut().unwrap();
            tab.source.replace(0..0, &original);
            tab.sync_note().unwrap();
            let mut cx = Context::new(ThemeName::ChenGuang.theme());
            let mut surface = Offscreen::new(760., 700., 1.).unwrap();
            for _ in 0..4 {
                cx.frame(&mut surface, &mut pane);
            }
            let bounds = bounds_for(&cx, "初始题注");
            cx.input.pointer = Some((
                (bounds.x0 + bounds.x1) as f32 * 0.5,
                (bounds.y0 + bounds.y1) as f32 * 0.5,
            ));
            cx.input.pressed = true;
            cx.input.down = true;
            cx.frame(&mut surface, &mut pane);
            cx.input.released = true;
            cx.input.down = false;
            for _ in 0..3 {
                cx.frame(&mut surface, &mut pane);
            }
            if kind(&node) == "table" {
                let output = cx.frame(&mut surface, &mut pane);
                let editor = bounds_for(&cx, "表注");
                assert!((editor.y0 - bounds.y0).abs() < 1.0, "{bounds:?} {editor:?}");
                assert!((editor.y1 - bounds.y1).abs() < 1.0, "{bounds:?} {editor:?}");
                let caret = output.ime_area.expect("focused caption caret");
                assert!(
                    (editor.y0..editor.y1).contains(&(caret.y as f64)),
                    "{caret:?}"
                );
                assert!(caret.h < (editor.y1 - editor.y0) as f32, "{caret:?}");
            }
            cx.input.text = "追加".into();
            cx.frame(&mut surface, &mut pane);
            let tab = pane.0.ready_mut().unwrap();
            let note = tab.note.as_ref().unwrap();
            assert!(
                note.view.form.is_none() && note.view.caption_draft.is_some(),
                "{node}"
            );
            let edited = note.document.block_slice()[0].node.as_ref().unwrap();
            assert_eq!(edited["attrs"]["caption"], "初始题注追加", "{node}");
            assert_eq!(edited["content"], node["content"]);
            handle_rich_action(tab, RichAction::History { redo: false }).unwrap();
            cx.frame(&mut surface, &mut pane);
            if kind(&node) == "table" {
                let note = pane.0.ready().unwrap().note.as_ref().unwrap();
                assert_eq!(note.document.source(), original);
                cx.input.keys.push(Key::Enter);
                cx.frame(&mut surface, &mut pane);
                cx.input.text = "第二行".into();
                for _ in 0..3 {
                    cx.frame(&mut surface, &mut pane);
                }
                let editor = bounds_for(&cx, "表注");
                assert!((editor.y0 - bounds.y0).abs() < 1.0, "{bounds:?} {editor:?}");
                assert!(editor.y1 > bounds.y1 + 1.0, "{bounds:?} {editor:?}");
                cx.input.keys.push(Key::Escape);
                for _ in 0..3 {
                    cx.frame(&mut surface, &mut pane);
                }
                let preview = bounds_for(&cx, "初始题注\n第二行");
                assert!((preview.y1 - editor.y1).abs() < 1.0, "{preview:?} {editor:?}");
                continue;
            }
            if kind(&node) == "image" {
                cx.input.keys.push(Key::Enter);
                cx.frame(&mut surface, &mut pane);
                cx.input.text = "第二行".into();
                cx.frame(&mut surface, &mut pane);
                cx.input.keys.push(Key::SelectAll);
                cx.frame(&mut surface, &mut pane);
                cx.input.keys.push(Key::Copy);
                let output = cx.frame(&mut surface, &mut pane);
                assert_eq!(output.clipboard.as_deref(), Some("初始题注\n第二行"));
                cx.input.pointer = Some((24., 636.));
                cx.input.pressed = true;
                cx.input.down = true;
                cx.frame(&mut surface, &mut pane);
                let note = pane.0.ready().unwrap().note.as_ref().unwrap();
                assert!(note.view.caption_draft.is_none() && note.view.form.is_none());
                let edited = note.document.block_slice()[0].node.as_ref().unwrap();
                assert_eq!(edited["attrs"]["captionContent"][1]["type"], "hardBreak");
                assert_eq!(edited["attrs"]["caption"], "初始题注\n第二行");
                continue;
            }
            cx.input.keys.push(Key::Escape);
            cx.frame(&mut surface, &mut pane);
            let note = pane.0.ready().unwrap().note.as_ref().unwrap();
            assert_eq!(note.document.source(), original);
            assert!(note.view.caption_draft.is_none());
        }
    }
}
