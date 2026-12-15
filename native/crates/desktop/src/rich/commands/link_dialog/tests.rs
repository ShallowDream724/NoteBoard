use super::*;
use crate::{
    palette::ThemeName,
    rich::{RichView, commands::InsertKind},
};
use cpui::{App, Context, Offscreen};
use noteboard_document::{Document, Format, SemanticAnchor};

struct Form {
    draft: InsertDraft,
    action: Option<RichAction>,
}

impl App for Form {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        if let Some(action) = self.draft.show(ui, None, ThemeName::ChenGuang.palette()) {
            self.action = Some(action);
        }
    }
}

fn open(text: &str, length: usize) -> (Form, Context, Offscreen) {
    let document = Document::open(Format::Markdown, text);
    let mut view = RichView::new();
    let start = document
        .semantic_anchor_at(text.find("示例").unwrap())
        .unwrap();
    let end = SemanticAnchor {
        byte_in_value: start.byte_in_value + length,
        ..start.clone()
    };
    view.queue_insert(&document, start, end, InsertKind::Link);
    let mut form = Form {
        draft: view.insert.take().unwrap(),
        action: None,
    };
    let mut ctx = Context::new(ThemeName::ChenGuang.theme());
    let mut target = Offscreen::new(680., 410., 1.).unwrap();
    for _ in 0..5 {
        ctx.frame(&mut target, &mut form);
    }
    (form, ctx, target)
}

#[test]
fn link_dialog_focus_and_submission_follow_the_original_selection() {
    let (mut form, mut ctx, mut target) = open("示例", 0);
    ctx.input.text.push_str("名称");
    ctx.frame(&mut target, &mut form);
    assert_eq!(form.draft.title, "名称");
    assert!(form.draft.source.is_empty());

    let (mut form, mut ctx, mut target) = open("示例", "示例".len());
    assert_eq!(form.draft.title, "示例");
    ctx.input.text.push_str("./资料.md");
    ctx.frame(&mut target, &mut form);
    ctx.input.keys.push(cpui::Key::Enter);
    ctx.frame(&mut target, &mut form);
    assert!(
        matches!(form.action, Some(RichAction::FormatSelection { format: RichFormat::Link(Some(ref href)), .. }) if href == "./资料.md")
    );

    let (mut form, mut ctx, mut target) = open("[示例](./旧.md)", 0);
    assert!(form.draft.replace_link);
    assert_eq!(form.draft.title, "示例");
    ctx.input.text.push_str("新名称");
    ctx.frame(&mut target, &mut form);
    assert_eq!(form.draft.title, "新名称");
    assert!(matches!(
        form.draft.link_action(false),
        Some(RichAction::PasteSelection { .. })
    ));
    form.draft.source = "javascript:alert(1)".into();
    assert!(form.draft.link_action(false).is_none());
    assert!(matches!(
        form.draft.link_action(true),
        Some(RichAction::FormatSelection {
            format: RichFormat::Link(None),
            ..
        })
    ));
}
