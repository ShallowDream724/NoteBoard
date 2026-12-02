use super::{RichAction, attr, children, kind, text_of};
use cpui::Ui;
use noteboard_document::{Document, SemanticAnchor};
use serde_json::Value;

const DIALOG: &str = "noteboard-annotation-edit";

#[derive(Clone)]
pub(crate) enum Target {
    Selection(SemanticAnchor, SemanticAnchor),
    Existing(String),
}

pub(super) struct Draft {
    target: Target,
    original: String,
    text: String,
    open: bool,
}

impl Draft {
    pub(super) fn new(document: &Document, target: Target) -> Option<Self> {
        let original = match &target {
            Target::Selection(..) => String::new(),
            Target::Existing(id) => children(document.rich_annotation(id)?)
                .iter()
                .map(text_of)
                .collect::<Vec<_>>()
                .join("\n"),
        };
        Some(Self {
            target,
            text: original.clone(),
            original,
            open: false,
        })
    }

    pub(super) fn showing(&self, ui: &Ui<'_>) -> bool {
        !self.open || ui.is_dialog_open(DIALOG)
    }

    pub(super) fn show(&mut self, ui: &mut Ui<'_>) -> Option<RichAction> {
        if !self.open {
            self.open = true;
            ui.open_dialog(DIALOG);
        }
        let title = if matches!(self.target, Target::Selection(..)) {
            "添加说明"
        } else {
            "补充说明"
        };
        let apply = ui
            .dialog(DIALOG)
            .title(title)
            .children(|ui| {
                ui.column().w_fill().gap(8).children(|ui| {
                    ui.textarea(&mut self.text)
                        .placeholder("说明正文")
                        .w_fill()
                        .multiline(8)
                        .autofocus();
                    ui.row().justify_end().gap(6).children(|ui| {
                        if ui.button("取消").ghost().clicked() {
                            ui.close_dialog(DIALOG);
                        }
                        ui.button("保存说明")
                            .primary()
                            .disabled(self.text.trim().is_empty() || self.text == self.original)
                            .clicked()
                    })
                })
            })
            .unwrap_or(false);
        if !apply {
            return None;
        }
        ui.close_dialog(DIALOG);
        Some(RichAction::SaveAnnotation {
            target: self.target.clone(),
            text: self.text.clone(),
        })
    }
}

pub(super) fn ids(node: &Value, result: &mut Vec<String>) {
    let id = attr(node, "annotationId");
    if !id.is_empty() && !result.iter().any(|value| value == id) {
        result.push(id.to_owned());
    }
    for mark in node["marks"].as_array().into_iter().flatten() {
        if kind(mark) == "annotationReference" {
            let id = attr(mark, "id");
            if !id.is_empty() && !result.iter().any(|value| value == id) {
                result.push(id.to_owned());
            }
        }
    }
    for child in children(node) {
        ids(child, result);
    }
}
