use super::{RichAction, handle_rich_action};
use crate::{
    format::{FileFormat, FileKind},
    palette::ThemeName,
    tab::{Note, Tab},
};
use cpui::{App, Context, Key, Offscreen, Ui};
use noteboard_document::SemanticAnchor;

struct Pane(Tab);

impl Pane {
    fn new(kind: FileKind, source: &str, byte: usize) -> Self {
        let mut tab = Tab::draft(1, FileFormat::draft(kind));
        let loaded = tab.ready_mut().unwrap();
        loaded.source.replace(0..0, source);
        loaded.sync_note().unwrap();
        loaded.source.select_range(byte..byte);
        let note = loaded.note.as_mut().unwrap();
        let at = note
            .document
            .semantic_anchor_at(byte)
            .unwrap_or_else(|| SemanticAnchor::block(0));
        note.view
            .restore_selection(loaded.source.revision(), (at.clone(), at));
        Self(tab)
    }

    fn note(&self) -> &Note {
        self.0.ready().unwrap().note.as_ref().unwrap()
    }

    fn history(&mut self, redo: bool) {
        handle_rich_action(self.0.ready_mut().unwrap(), RichAction::History { redo }).unwrap();
    }
}

impl App for Pane {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        let loaded = self.0.ready_mut().unwrap();
        let note = loaded.note.as_mut().unwrap();
        let caret = loaded.source.caret();
        if let Some(action) = note.view.show(
            ui,
            &note.document,
            loaded.source.revision(),
            caret,
            caret,
            ThemeName::ChenGuang.palette(),
            420.,
            None,
        ) {
            handle_rich_action(loaded, action).unwrap();
            ui.request_repaint();
        }
    }
}

#[test]
fn list_keyboard_typing_enter_soft_break_exit_and_shared_history() {
    for kind in [FileKind::Markdown, FileKind::NoteBoard] {
        let mut pane = Pane::new(kind, "", 0);
        let mut cx = Context::new(ThemeName::ChenGuang.theme());
        let mut surface = Offscreen::new(640., 440., 1.).unwrap();
        for _ in 0..3 {
            cx.frame(&mut surface, &mut pane);
        }
        cx.input.text.push_str("8.");
        cx.frame(&mut surface, &mut pane);
        assert_eq!(pane.note().document.block_slice()[0].text, "8.");
        cx.input.text.push(' ');
        cx.frame(&mut surface, &mut pane);
        assert_eq!(
            pane.note().document.block_slice()[0].node.as_ref().unwrap()["type"],
            "orderedList"
        );
        pane.history(false);
        assert_eq!(pane.note().document.block_slice()[0].text, "8. ");
        pane.history(true);
        for _ in 0..2 {
            cx.frame(&mut surface, &mut pane);
        }
        cx.input.text.push_str("甲");
        cx.frame(&mut surface, &mut pane);
        cx.input.shift = true;
        cx.input.keys.push(Key::Enter);
        cx.frame(&mut surface, &mut pane);
        cx.input.shift = false;
        cx.input.text.push_str("乙");
        cx.frame(&mut surface, &mut pane);
        let doc = &pane.note().document;
        assert_eq!(
            doc.block_slice()[0].node.as_ref().unwrap()["content"]
                .as_array()
                .unwrap()
                .len(),
            1
        );
        let before = doc.source().to_owned();
        cx.input.keys.push(Key::Enter);
        cx.frame(&mut surface, &mut pane);
        let doc = &pane.note().document;
        let end = doc.rich_block_text_range(0).unwrap().1;
        assert_eq!(doc.numbering_context(&end).unwrap().start, 9);
        assert_eq!(end.path, [1, 0]);
        let split = doc.source().to_owned();
        pane.history(false);
        assert_eq!(pane.note().document.source(), before);
        pane.history(true);
        assert_eq!(pane.note().document.source(), split);
        for _ in 0..2 {
            cx.frame(&mut surface, &mut pane);
        }
        cx.input.keys.push(Key::Enter);
        cx.frame(&mut surface, &mut pane);
        let doc = &pane.note().document;
        assert_eq!(doc.block_slice().len(), 2);
        assert_eq!(
            doc.block_slice()[1].node.as_ref().unwrap()["type"],
            "paragraph"
        );
        pane.history(false);
        assert_eq!(pane.note().document.source(), split);
    }
}

#[test]
fn list_keyboard_backspace_lifts_then_joins_as_separate_history_entries() {
    let source = "7. 甲\n8. 乙\n9. 丙";
    let mut pane = Pane::new(FileKind::NoteBoard, source, source.find('乙').unwrap());
    let mut cx = Context::new(ThemeName::ChenGuang.theme());
    let mut surface = Offscreen::new(640., 440., 1.).unwrap();
    for _ in 0..3 {
        cx.frame(&mut surface, &mut pane);
    }
    cx.input.keys.push(Key::Backspace);
    cx.frame(&mut surface, &mut pane);
    assert_eq!(pane.note().document.block_slice()[1].text, "乙");
    let lifted = pane.note().document.source().to_owned();
    cx.input.keys.push(Key::Backspace);
    cx.frame(&mut surface, &mut pane);
    assert_eq!(pane.note().document.block_slice()[0].text, "甲乙");
    let joined = pane.note().document.source().to_owned();
    pane.history(false);
    assert_eq!(pane.note().document.source(), lifted);
    pane.history(false);
    assert_eq!(pane.note().document.source(), source);
    pane.history(true);
    pane.history(true);
    assert_eq!(pane.note().document.source(), joined);
}

#[test]
fn list_keyboard_ctrl_z_y_share_history_with_source_mode() {
    use crate::{app::Desktop, session::View};
    use cpui::Shortcut;
    use std::time::{Duration, Instant};

    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("note.md");
    let source = "7. first";
    std::fs::write(&path, source).unwrap();
    let mut desktop = Desktop::new(vec![path], false);
    let mut cx = Context::new(ThemeName::ChenGuang.theme());
    let mut surface = Offscreen::new(1040., 640., 1.).unwrap();
    let deadline = Instant::now() + Duration::from_secs(8);
    let id = loop {
        cx.frame(&mut surface, &mut desktop);
        if let Some(tab) = desktop.active_tab().filter(|tab| tab.ready().is_some()) {
            break tab.id;
        }
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(4));
    };
    desktop.set_view(View::Note);
    let loaded = desktop.tab_mut(id).unwrap().ready_mut().unwrap();
    let at = loaded
        .note
        .as_ref()
        .unwrap()
        .document
        .rich_block_text_range(0)
        .unwrap()
        .1;
    handle_rich_action(
        loaded,
        RichAction::BreakSelection {
            from: at.clone(),
            to: at,
            soft: false,
        },
    )
    .unwrap();
    let split = loaded.source.text();
    assert_ne!(split, source);
    for (mode, redo) in [
        (View::Source, false),
        (View::Note, true),
        (View::Note, false),
        (View::Source, true),
    ] {
        desktop.set_view(mode);
        for _ in 0..2 {
            cx.frame(&mut surface, &mut desktop);
        }
        cx.input.keys.push(if redo { Key::Redo } else { Key::Undo });
        cx.input
            .shortcuts
            .push(Shortcut::command(if redo { 'y' } else { 'z' }));
        cx.frame(&mut surface, &mut desktop);
        cx.frame(&mut surface, &mut desktop);
        let loaded = desktop.tab(id).unwrap().ready().unwrap();
        assert_eq!(
            loaded.source.text(),
            if redo { split.as_str() } else { source }
        );
        if mode == View::Note {
            assert_eq!(
                loaded.note.as_ref().unwrap().document.source(),
                loaded.source.text()
            );
        }
    }
}

#[test]
fn custom_container_title_survives_cancel_and_key_repeat() {
    for header in ["note title=\"方法\"", "fold \"方法\" open"] {
        let source = format!("前文\n\n::: {header}\n::: blank\n:::\n:::\n\n后文");
        let mut pane = Pane::new(FileKind::NoteBoard, &source, 0);
        let loaded = pane.0.ready_mut().unwrap();
        let note = loaded.note.as_mut().unwrap();
        let inside = SemanticAnchor { block_index: 1, path: vec![0], byte_in_value: 0 };
        note.view.restore_selection(loaded.source.revision(), (inside.clone(), inside));
        let mut cx = Context::new(ThemeName::ChenGuang.theme());
        let mut surface = Offscreen::new(640., 440., 1.).unwrap();
        for _ in 0..3 { cx.frame(&mut surface, &mut pane); }
        for (key, repeat) in [
            (Key::Backspace, false), (Key::Backspace, true),
            (Key::Escape, false), (Key::Backspace, false),
        ] {
            cx.input.push_key_event(key, repeat);
            cx.frame(&mut surface, &mut pane);
            assert_eq!(pane.note().document.source(), source);
        }
        cx.input.push_key(Key::Backspace);
        cx.frame(&mut surface, &mut pane);
        cx.input.push_key_event(Key::Backspace, true);
        cx.frame(&mut surface, &mut pane);
        assert_eq!(pane.note().document.source(), "前文\n\n后文");
        assert_eq!(pane.0.ready().unwrap().source.caret(), "前文".len());
        pane.history(false);
        assert_eq!(pane.note().document.source(), source);
    }
}

#[test]
fn list_keyboard_empty_container_backspace_preserves_neighbors_and_undo() {
    use noteboard_document::ContainerKind;
    for kind in [
        ContainerKind::Callout,
        ContainerKind::Quote,
        ContainerKind::Disclosure,
    ] {
        let mut pane = Pane::new(FileKind::NoteBoard, "前文后文", "前文".len());
        let loaded = pane.0.ready_mut().unwrap();
        let anchor = loaded
            .note
            .as_ref()
            .unwrap()
            .document
            .semantic_anchor_at("前文".len())
            .unwrap();
        handle_rich_action(loaded, RichAction::InsertContainer { anchor, kind }).unwrap();
        let before = loaded.source.text();
        let mut cx = Context::new(ThemeName::ChenGuang.theme());
        let mut surface = Offscreen::new(640., 440., 1.).unwrap();
        for _ in 0..3 {
            cx.frame(&mut surface, &mut pane);
        }
        cx.input.keys.push(Key::Backspace);
        cx.frame(&mut surface, &mut pane);
        let blocks = pane.note().document.block_slice();
        assert_eq!(blocks.len(), 2, "{}", pane.note().document.source());
        assert_eq!(
            (blocks[0].text.as_str(), blocks[1].text.as_str()),
            ("前文", "后文")
        );
        pane.history(false);
        assert_eq!(pane.note().document.source(), before);
        pane.history(true);
        assert_eq!(pane.note().document.block_slice().len(), 2);
    }
}

fn input_frame(cx: &mut Context, surface: &mut Offscreen, pane: &mut Pane, text: &str) {
    cx.input.text.push_str(text);
    cx.frame(surface, pane);
}

#[test]
fn writing_input_inline_orders_ime_and_literal_history() {
    for kind in [FileKind::Markdown, FileKind::NoteBoard] {
        for (key, mark, symbols_first) in [
            ("*", "bold", false), ("*", "bold", true),
            ("=", "highlight", false), ("=", "highlight", true),
        ] {
            let mut pane = Pane::new(kind, "", 0);
            let mut cx = Context::new(ThemeName::ChenGuang.theme());
            let mut surface = Offscreen::new(640., 440., 1.).unwrap();
            for _ in 0..3 { cx.frame(&mut surface, &mut pane); }
            for _ in 0..if symbols_first { 4 } else { 2 } {
                input_frame(&mut cx, &mut surface, &mut pane, key);
            }
            input_frame(&mut cx, &mut surface, &mut pane, "中文");
            if !symbols_first {
                input_frame(&mut cx, &mut surface, &mut pane, key);
                assert_eq!(pane.note().document.block_slice()[0].text, format!("{key}{key}中文{key}"));
                input_frame(&mut cx, &mut surface, &mut pane, key);
            }
            let node = || pane.note().document.block_slice()[0].node.as_ref().unwrap();
            assert_eq!(node()["content"][0]["marks"][0]["type"], mark, "{kind:?} symbols first: {symbols_first}, {}", node());
            assert_eq!(node()["content"][0]["text"], "中文");
            let formatted = pane.note().document.source().to_owned();
            pane.history(false);
            assert_eq!(pane.note().document.block_slice()[0].text, format!("{key}{key}中文{key}{key}"));
            pane.history(true);
            assert_eq!(pane.note().document.source(), formatted);
        }
    }
}

#[test]
fn writing_input_fences_transfer_the_first_key_and_undo_the_literal() {
    for kind in [FileKind::Markdown, FileKind::NoteBoard] {
        for (opener, block_kind, body) in [
            ("```rust", "codeBlock", "x"), ("···js", "codeBlock", "x"),
            ("$$", "mathBlock", "x"), ("￥￥", "mathBlock", "x"), ("¥¥", "mathBlock", "x"),
        ] {
            let mut pane = Pane::new(kind, "", 0);
            let mut cx = Context::new(ThemeName::ChenGuang.theme());
            let mut surface = Offscreen::new(640., 440., 1.).unwrap();
            for _ in 0..3 { cx.frame(&mut surface, &mut pane); }
            for ch in opener.chars() {
                input_frame(&mut cx, &mut surface, &mut pane, ch.encode_utf8(&mut [0; 4]));
            }
            assert_eq!(pane.note().document.block_slice()[0].text, opener);
            let literal = pane.note().document.source().to_owned();
            cx.input.keys.push(Key::Enter);
            cx.frame(&mut surface, &mut pane);
            assert_eq!(pane.note().document.block_slice()[0].node.as_ref().unwrap()["type"], block_kind, "{opener}");
            pane.history(false);
            assert_eq!(pane.note().document.source(), literal);
            pane.history(true);
            // Confirm again through the keyboard to exercise the new editor's focus.
            pane.history(false);
            cx.frame(&mut surface, &mut pane);
            cx.input.keys.push(Key::Enter);
            cx.frame(&mut surface, &mut pane);
            if block_kind == "mathBlock" {
                assert!(pane.note().view.source_draft.is_some(), "{kind:?} {opener} draft after Enter");
            }
            input_frame(&mut cx, &mut surface, &mut pane, body);
            pane.0.ready_mut().unwrap().sync_note().unwrap();
            cx.frame(&mut surface, &mut pane);
            assert_eq!(pane.note().document.block_slice()[0].text, body, "{kind:?} {opener}, draft: {:?}", pane.note().view.source_draft.as_ref().map(|d| (&d.text, d.was_focused)));
        }
    }
}
