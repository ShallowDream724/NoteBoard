use super::{RichAction, RichView, attr, children, handle_rich_action, kind};
use crate::{
    Palette,
    format::{FileFormat, FileKind},
    recovery::{AnnotationSnapshot, EditorRevision, RecoveredAnnotation},
    source::SourceEditor,
    tab::{LoadedTab, Tab, TabContent},
};
use cpui::Ui;
use noteboard_document::{Document, SemanticAnchor};
use serde_json::Value;
use std::path::Path;

mod readers;
pub(super) use readers::Readers;

pub(super) fn reference(node: &Value) -> Option<&str> {
    node["marks"]
        .as_array()?
        .iter()
        .find(|mark| kind(mark) == "annotationReference")
        .map(|mark| attr(mark, "id"))
        .filter(|id| !id.is_empty())
}

pub(super) fn short_references(nodes: &[Value]) -> Vec<usize> {
    let mut dotted = Vec::new();
    let mut i = 0;
    while i < nodes.len() {
        let Some(id) = reference(&nodes[i]) else {
            i += 1;
            continue;
        };
        let start = i;
        let mut length = 0;
        while i < nodes.len() && reference(&nodes[i]) == Some(id) {
            if length <= 100 {
                length += nodes[i]["text"]
                    .as_str()
                    .unwrap_or_default()
                    .chars()
                    .take(101 - length)
                    .count();
            }
            i += 1;
        }
        if length <= 100 {
            dotted.extend(start..i);
        }
    }
    dotted
}

const DIALOG: &str = "noteboard-annotation-edit";

#[derive(Clone, Debug, serde::Deserialize, serde::Serialize)]
pub(crate) enum Target {
    Selection(
        #[serde(with = "StoredAnchor")] SemanticAnchor,
        #[serde(with = "StoredAnchor")] SemanticAnchor,
    ),
    Existing(String),
}

#[derive(serde::Deserialize, serde::Serialize)]
#[serde(remote = "SemanticAnchor")]
struct StoredAnchor {
    block_index: usize,
    path: Vec<usize>,
    byte_in_value: usize,
}

pub(super) struct Draft {
    target: Target,
    body: Box<LoadedTab>,
    open: bool,
    finished: bool,
    focus: bool,
    error: Option<String>,
}

impl Draft {
    pub(super) fn new(document: &Document, target: Target) -> Result<Self, String> {
        let id = match &target {
            Target::Selection(..) => None,
            Target::Existing(id) => Some(id.as_str()),
        };
        let document = document
            .annotation_draft(id)
            .map_err(|error| error.to_string())?;
        Self::with_document(document, target)
    }

    fn with_document(document: Document, target: Target) -> Result<Self, String> {
        let TabContent::Ready(mut body) =
            Tab::draft(0, FileFormat::draft(FileKind::Markdown)).content
        else {
            unreachable!("draft tab is immediately available");
        };
        body.source = SourceEditor::new(document.source());
        body.source.set_language("markdown");
        if let Some(note) = &mut body.note {
            note.document = document;
            note.view = RichView::annotation_body();
        }
        body.sync_note()?;
        Ok(Self {
            target,
            body,
            open: false,
            finished: false,
            focus: true,
            error: None,
        })
    }

    pub(super) fn showing(&self, ui: &Ui<'_>) -> bool {
        !self.finished && (self.dirty() || !self.open || ui.is_dialog_open(DIALOG))
    }

    fn dirty(&self) -> bool {
        !self.finished && self.body.edited()
    }

    pub(super) fn configure(&mut self, presentation: super::Presentation) {
        if let Some(note) = &mut self.body.note {
            note.view.configure(presentation);
        }
    }

    pub(super) fn set_shortcuts(&mut self, bindings: &crate::preferences::Bindings) {
        if let Some(note) = &mut self.body.note {
            note.view.set_shortcuts(bindings);
        }
    }

    pub(super) fn show(
        &mut self,
        ui: &mut Ui<'_>,
        palette: Palette,
        document_path: Option<&Path>,
    ) -> Option<RichAction> {
        let escape = ui.input().keys.contains(&cpui::Key::Escape)
            && ui.input().preedit.is_empty()
            && self.body.block.is_none()
            && self.body.note.as_ref().is_none_or(|note| {
                !note.view.dialog_open(ui)
                    && note.view.viewer.is_none()
                    && note.view.source_draft.is_none()
                    && note.view.editor.pending_paste.is_none()
            });
        if self.finished || escape {
            self.finished = true;
            ui.close_dialog(DIALOG);
            return None;
        }
        if !self.open || (self.dirty() && !ui.is_dialog_open(DIALOG)) {
            self.open = true;
            ui.open_dialog(DIALOG);
        }
        let title = if matches!(self.target, Target::Selection(..)) {
            "添加说明"
        } else {
            "补充说明"
        };
        let action = ui
            .dialog(DIALOG)
            .title(title)
            .children(|ui| {
                ui.column().w_fill().gap(8).children(|ui| {
                    let editor_action = self.editor(ui, palette, document_path);
                    if let Some(error) = &self.error {
                        ui.text(error).text_sm().text_color(palette.muted);
                    }
                    ui.row().justify_end().gap(6).children(|ui| {
                        if ui.available_width() >= 400. {
                            ui.text("Enter 保存 · Shift + Enter 换行")
                                .text_size(11)
                                .text_color(palette.muted);
                        }
                        if let Target::Existing(id) = &self.target
                            && ui.button("删除说明").ghost().clicked()
                        {
                            return Some(RichAction::RemoveAnnotation(id.clone()));
                        }
                        if ui.button("取消").ghost().clicked() {
                            self.finished = true;
                            ui.close_dialog(DIALOG);
                            return None;
                        }
                        let available = self.body.note.as_ref().is_some_and(|note| {
                            note.document
                                .block_slice()
                                .iter()
                                .any(|block| block.node.is_some())
                        });
                        let changed = self.dirty();
                        let pressed = ui
                            .button("保存说明")
                            .primary()
                            .disabled(!available || !changed)
                            .clicked();
                        if let Some(action @ RichAction::FollowLink(_)) = editor_action {
                            return Some(action);
                        }
                        if (pressed || matches!(editor_action, Some(RichAction::SubmitAnnotation)))
                            && available
                            && changed
                        {
                            self.body.apply_block();
                            if let Err(error) = self.body.sync_note() {
                                self.error = Some(error);
                                return None;
                            }
                            let content = self
                                .body
                                .note
                                .as_ref()?
                                .document
                                .block_slice()
                                .iter()
                                .filter_map(|block| block.node.clone())
                                .collect();
                            Some(RichAction::SaveAnnotation {
                                target: self.target.clone(),
                                content,
                            })
                        } else {
                            None
                        }
                    })
                })
            })
            .flatten();
        action
    }

    fn editor(
        &mut self,
        ui: &mut Ui<'_>,
        palette: Palette,
        path: Option<&Path>,
    ) -> Option<RichAction> {
        let pane = &mut *self.body;
        if let Err(error) = pane.sync_note() {
            self.error = Some(error);
            return None;
        }
        let resize = ui.window_size().1;
        let height = (resize * 0.43).clamp(190.0, 345.0);
        let width = ui.available_width();
        let mut apply = false;
        let mut cancel = false;
        if let Some(block) = &mut pane.block {
            ui.row().w_fill().justify_end().gap(5).children(|ui| {
                cancel = ui.button("取消块编辑").small().ghost().clicked();
                apply = ui.button("应用块修改").small().outline().clicked();
            });
            let focus = std::mem::take(&mut block.focus);
            block.source.show(ui, palette, width, 115.0, focus);
        }
        if apply {
            pane.apply_block();
        }
        if cancel {
            pane.block = None;
        }
        let caret = pane.source.caret();
        let source = pane
            .block
            .as_ref()
            .map_or(&pane.source, |block| &block.source);
        let history = [
            source.history_order(false).is_some(),
            source.history_order(true).is_some(),
        ];
        let selection = pane.source.selection();
        let anchor = if caret == selection.start {
            selection.end
        } else {
            selection.start
        };
        let action = if let Some(note) = &mut pane.note {
            if std::mem::take(&mut self.focus) {
                note.view.focus_at_source(&note.document, caret);
            }
            let command = ui
                .row()
                .w_fill()
                .h(35.0)
                .gap(3)
                .items_center()
                .children(|ui| {
                    note.view
                        .formatting_toolbar(ui, &note.document, caret, palette, history)
                });
            let edit = note.view.show(
                ui,
                &note.document,
                pane.source.revision(),
                caret,
                anchor,
                palette,
                height,
                path,
            );
            if !note.view.dialog_open(ui) {
                if note.view.editor.bindings.pressed(ui, "edit.redo") {
                    pane.source.redo();
                } else if note.view.editor.bindings.pressed(ui, "edit.undo") {
                    pane.source.undo();
                }
            }
            command.or(edit)
        } else {
            None
        };
        match action {
            action @ Some(RichAction::SubmitAnnotation | RichAction::FollowLink(_)) => action,
            Some(action) => {
                self.error = handle_rich_action(pane, action).err();
                ui.request_repaint();
                None
            }
            None => None,
        }
    }
}

impl RichView {
    pub(crate) fn annotation_open(&self, ui: &Ui<'_>) -> bool {
        self.annotation.as_ref().is_some_and(|draft| draft.showing(ui))
    }

    pub(crate) fn annotation_revision(&self) -> Option<EditorRevision> {
        let draft = self.annotation.as_ref().filter(|draft| draft.dirty())?;
        Some(EditorRevision::of(&draft.body))
    }

    pub(crate) fn snapshot_annotation(&self) -> Option<AnnotationSnapshot> {
        let draft = self.annotation.as_ref().filter(|draft| draft.dirty())?;
        Some(AnnotationSnapshot {
            target: draft.target.clone(),
            source: draft.body.source.text_rope().clone(),
            block: crate::recovery::snapshot_block(&draft.body),
            caret: draft.body.source.caret(),
        })
    }

    pub(crate) fn restore_annotation(
        &mut self,
        recovered: RecoveredAnnotation,
    ) -> Result<(), String> {
        let document = Document::open(noteboard_document::Format::Markdown, &recovered.source);
        let mut draft = Draft::with_document(document, recovered.target)?;
        draft.body.source.invalidate_saved_snapshot();
        draft
            .body
            .source
            .select_range(recovered.caret..recovered.caret);
        self.annotation = Some(draft);
        Ok(())
    }

    pub(super) fn complete_annotation(&mut self, result: &Result<(), String>) {
        if let Some(draft) = &mut self.annotation {
            match result {
                Ok(()) => draft.finished = true,
                Err(error) => draft.error = Some(error.clone()),
            }
        }
    }
}

pub(super) struct Marker {
    pub id: String,
    pub endpoint: Option<SemanticAnchor>,
}

pub(super) fn markers(node: &Value, block: usize) -> Vec<Marker> {
    fn collect(node: &Value, block: usize, path: &mut Vec<usize>, result: &mut Vec<Marker>) {
        let id = attr(node, "annotationId");
        if !id.is_empty() {
            register(result, id, None);
        }
        for mark in node["marks"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|mark| kind(mark) == "annotationReference")
        {
            let id = attr(mark, "id");
            if !id.is_empty() {
                let endpoint = node["text"].as_str().map(|text| SemanticAnchor {
                    block_index: block,
                    path: path.clone(),
                    byte_in_value: text.len(),
                });
                register(result, id, endpoint);
            }
        }
        for (i, child) in children(node).iter().enumerate() {
            path.push(i);
            collect(child, block, path, result);
            path.pop();
        }
    }
    fn register(result: &mut Vec<Marker>, id: &str, endpoint: Option<SemanticAnchor>) {
        if let Some(previous) = result.iter_mut().find(|marker| marker.id == id) {
            if endpoint.is_some() {
                previous.endpoint = endpoint;
            }
        } else {
            result.push(Marker {
                id: id.to_owned(),
                endpoint,
            });
        }
    }
    let mut result = Vec::new();
    collect(node, block, &mut Vec::new(), &mut result);
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::palette::ThemeName;
    use cpui::{App, Context, Key, Offscreen};
    use noteboard_document::{Format, RichFormat, TextMark};

    struct Pane {
        draft: Draft,
        saved: Option<RichAction>,
    }

    impl App for Pane {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            if let Some(action) = self.draft.show(ui, ThemeName::ChenGuang.palette(), None) {
                self.saved = Some(action);
            }
        }
    }

    #[test]
    fn escape_cancels_a_changed_annotation_without_submitting() {
        let parent = Document::open(Format::Markdown, "锚点文字");
        let caret = parent.semantic_anchor_at(0).unwrap();
        let mut app = Pane {
            draft: Draft::new(&parent, Target::Selection(caret.clone(), caret)).unwrap(),
            saved: None,
        };
        let mut ctx = Context::new(ThemeName::ChenGuang.theme());
        let mut target = Offscreen::new(760.0, 680.0, 1.0).unwrap();
        for _ in 0..4 {
            ctx.frame(&mut target, &mut app);
        }
        ctx.input.text.push_str("未保存");
        ctx.frame(&mut target, &mut app);
        assert!(app.draft.dirty());
        ctx.input.keys.push(Key::Escape);
        ctx.frame(&mut target, &mut app);
        assert!(app.draft.finished && app.saved.is_none());
        assert_eq!(parent.source(), "锚点文字");
    }

    #[test]
    fn annotation_dialog_edits_rich_content_and_submits_on_enter() {
        let parent = Document::open(Format::Markdown, "锚点文字");
        let caret = parent.semantic_anchor_at(0).unwrap();
        let mut app = Pane {
            draft: Draft::new(&parent, Target::Selection(caret.clone(), caret)).unwrap(),
            saved: None,
        };
        let mut ctx = Context::new(ThemeName::ChenGuang.theme());
        let mut target = Offscreen::new(760.0, 680.0, 1.0).unwrap();
        for _ in 0..4 {
            ctx.frame(&mut target, &mut app);
        }
        assert!(ctx.frame(&mut target, &mut app).ime);
        ctx.input.text.push_str("一条说明");
        ctx.frame(&mut target, &mut app);
        let pane = &mut *app.draft.body;
        pane.sync_note().unwrap();
        let source = &pane.note.as_ref().unwrap().document;
        let from = source.semantic_anchor_at(0).unwrap();
        let to = SemanticAnchor {
            byte_in_value: "一条说明".len(),
            ..from.clone()
        };
        handle_rich_action(
            pane,
            RichAction::FormatSelection {
                from,
                to,
                format: RichFormat::Mark(TextMark::Bold),
            },
        )
        .unwrap();
        ctx.frame(&mut target, &mut app);
        ctx.input.keys.push(Key::Enter);
        ctx.frame(&mut target, &mut app);
        let Some(RichAction::SaveAnnotation { content, .. }) = app.saved else {
            panic!("Enter must submit the annotation");
        };
        assert_eq!(content[0]["content"][0]["text"], "一条说明");
        assert_eq!(content[0]["content"][0]["marks"][0]["type"], "bold");
        assert_eq!(parent.source(), "锚点文字");
    }
}
