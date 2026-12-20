use super::*;
use crate::rich::{RichAction, handle_rich_action};
use noteboard_document::{
    BlockEdit, ContainerEdit, ContainerKind, RichFormat, SemanticAnchor, TableArea, TableEdit,
    authored_block,
};
use serde_json::json;

fn button(h: &Harness, label: &str) -> Option<(f32, f32)> {
    h.context
        .accessibility()
        .nodes
        .iter()
        .find(|(_, node)| node.label() == Some(label))
        .and_then(|(_, node)| node.bounds())
        .map(|r| (((r.x0 + r.x1) / 2.) as f32, ((r.y0 + r.y1) / 2.) as f32))
}

fn history(h: &mut Harness, redo: bool) {
    h.context
        .input
        .keys
        .push(if redo { Key::Redo } else { Key::Undo });
    h.shortcut(if redo { 'y' } else { 'z' });
    for _ in 0..3 {
        h.frame();
    }
}

fn focused_caret(h: &mut Harness) -> cpui::Rect {
    let caret = h.frame().ime_area.expect("visible text input");
    assert!(
        caret.w <= 3. && caret.h > 10. && caret.y >= 72. && caret.bottom() < 720.,
        "{caret:?}"
    );
    caret
}

fn fixture(source: &str, name: &str) -> (tempfile::TempDir, Harness) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(name);
    fs::write(&path, source).unwrap();
    let mut h = Harness {
        app: Desktop::new(vec![path], false),
        context: Context::new(ThemeName::ChenGuang.theme()),
        target: Offscreen::new(1100., 740., 1.).unwrap(),
    };
    h.wait_until(|app| app.active_tab().is_some_and(|tab| tab.ready().is_some()));
    h.app.sidebar_hidden = true;
    for _ in 0..6 {
        h.frame();
    }
    if button(&h, "收起导航面板").is_some() {
        h.click_label("收起导航面板");
    }
    (dir, h)
}

#[test]
fn replacing_all_from_the_body_keeps_typing_outside_a_removed_code_preview() {
    let original = "```rust\nx\n```\n\n正文\n\n- 列表";
    let (_dir, mut h) = fixture(original, "代码.md");
    let (x, y) = button(&h, "正文段落").unwrap();
    h.click(x, y);
    h.key(Key::SelectAll);
    for ch in ['新', '文'] {
        h.context.input.text.push(ch);
        h.frame();
        h.frame();
    }
    let text = h.app.active_tab().unwrap().ready().unwrap().source.text();
    assert_eq!(text, "新文");
    focused_caret(&mut h);
}

#[test]
fn deleting_before_a_code_preview_keeps_typing_at_the_cut() {
    let original = "## 标题\n\n- 列表\n\n```rust\nx\n```\n\n末尾";
    let (_dir, mut h) = fixture(original, "代码.md");
    let id = h.app.active.unwrap();
    let loaded = h.app.tab_mut(id).unwrap().ready_mut().unwrap();
    let note = loaded.note.as_mut().unwrap();
    let start = note.document.rich_block_text_range(0).unwrap().0;
    let end = note.document.rich_block_text_range(1).unwrap().1;
    note.view.restore_selection(loaded.source.revision(), (start, end));
    for _ in 0..3 {
        h.frame();
    }
    h.key(Key::Delete);
    focused_caret(&mut h);
    history(&mut h, false);
    assert_eq!(h.app.active_tab().unwrap().ready().unwrap().source.text(), original);
    history(&mut h, true);
    focused_caret(&mut h);
    h.context.input.text.push('新');
    h.frame();
    assert_eq!(h.app.active_tab().unwrap().ready().unwrap().source.text(), "新\n\n```rust\nx\n```\n\n末尾");
}

#[test]
fn dragging_from_a_heading_into_a_list_supports_delete_undo_redo_and_typing() {
    let original = "前文 *保留*\n\n## 2.3 标题\n\n- 第一项\n- 第二项\n- 第三项 **保留**\n\n## 2.4 下一节\n\n后文\n";
    let deleted = "前文 *保留*\n\n- 第三项 **保留**\n\n## 2.4 下一节\n\n后文\n";
    for key in [Key::Backspace, Key::Delete] {
        let (_dir, mut h) = fixture(original, "笔记.md");
        let mut paragraphs: Vec<_> = h.context.accessibility().nodes.iter()
            .filter(|(_, node)| node.label() == Some("正文段落"))
            .filter_map(|(_, node)| node.bounds())
            .collect();
        paragraphs.sort_by(|a, b| a.y0.total_cmp(&b.y0));
        let (heading, item) = (paragraphs[1], paragraphs[3]);
        h.context.input.pointer = Some(((heading.x0 + 1.) as f32, ((heading.y0 + heading.y1) / 2.) as f32));
        h.frame();
        h.context.input.pressed = true;
        h.context.input.down = true;
        h.frame();
        h.context.input.pointer = Some(((item.x1 - 1.) as f32, ((item.y0 + item.y1) / 2.) as f32));
        h.frame();
        h.context.input.down = false;
        h.context.input.released = true;
        h.frame();

        let note = h.app.active_tab().unwrap().ready().unwrap().note.as_ref().unwrap();
        let selection = note.view.statistics_selection().unwrap().clone();
        assert_eq!(note.document.rich_selection_text(&selection.0, &selection.1).unwrap(), "2.3 标题\n第一项\n第二项");
        h.key(key);
        assert_eq!(h.app.active_tab().unwrap().ready().unwrap().source.text(), deleted);
        let caret = focused_caret(&mut h);
        history(&mut h, false);
        let loaded = h.app.active_tab().unwrap().ready().unwrap();
        assert_eq!(loaded.source.text(), original);
        assert_eq!(loaded.note.as_ref().unwrap().view.statistics_selection(), Some(&selection));
        history(&mut h, true);
        assert_eq!(focused_caret(&mut h), caret);
        h.context.input.text.push('新');
        h.frame();
        assert_eq!(h.app.active_tab().unwrap().ready().unwrap().source.text(), deleted.replace("第三项", "新第三项"));
    }
}

#[test]
fn typed_rule_returns_to_prose_in_one_undo_step() {
    for marker in ["***", "---"] {
        let (_dir, mut h) = fixture("开头", "分隔线.md");
        let (x, y) = button(&h, "正文段落").unwrap();
        h.click(x, y);
        h.key(Key::End);
        h.key(Key::Enter);
        let source = |h: &Harness| h.app.active_tab().unwrap().ready().unwrap().source.text();
        assert_eq!(source(&h), "开头\n\n");
        for ch in marker.chars() {
            h.context.input.text.push(ch);
            h.frame();
        }
        let literal = source(&h);
        h.key(Key::Enter);
        assert_eq!(source(&h), "开头\n\n---\n\n");
        focused_caret(&mut h);
        history(&mut h, false);
        assert_eq!(source(&h), literal);
        history(&mut h, true);
        focused_caret(&mut h);
        h.context.input.text.push('新');
        h.frame();
        assert_eq!(source(&h), "开头\n\n---\n\n新");
    }
}

#[test]
fn adjacent_rule_deletion_keeps_the_typing_edge_through_history() {
    for (source, key, paragraph, expected) in [
        ("甲\n\n---\n\n乙", Key::Delete, SemanticAnchor::block(0), "甲新"),
        ("甲\n\n---\n\n乙", Key::Backspace, SemanticAnchor::block(2), "新乙"),
        (
            "> 甲\n>\n> ---\n>\n> 乙\n\n丙",
            Key::Backspace,
            SemanticAnchor { block_index: 0, path: vec![2], byte_in_value: 0 },
            "新乙",
        ),
    ] {
        let (_dir, mut h) = fixture(source, "分隔线.md");
        let id = h.app.active.unwrap();
        let loaded = h.app.tab_mut(id).unwrap().ready_mut().unwrap();
        let note = loaded.note.as_mut().unwrap();
        let (start, end) = note.document.rich_subtree_text_range(&paragraph).unwrap();
        let caret = if key == Key::Delete { end } else { start };
        note.view.restore_selection(loaded.source.revision(), (caret.clone(), caret));
        for _ in 0..3 {
            h.frame();
        }
        focused_caret(&mut h);

        h.key(key);
        let current = h.app.active_tab().unwrap().ready().unwrap().source.text();
        assert!(!current.contains("---"));
        assert!(current.contains('甲') && current.contains('乙'));
        history(&mut h, false);
        assert_eq!(h.app.active_tab().unwrap().ready().unwrap().source.text(), source);
        history(&mut h, true);
        focused_caret(&mut h);
        h.context.input.text.push_str("新");
        h.frame();
        let current = h.app.active_tab().unwrap().ready().unwrap().source.text();
        assert!(current.contains(expected), "{current}");
        if !paragraph.path.is_empty() {
            assert!(current.contains("> 新乙") && current.ends_with('丙'));
        }
    }
}

#[test]
fn adjacent_structure_deletion_requires_two_presses_and_preserves_the_typing_edge() {
    for (source, key, paragraph, retained, typed) in [
        ("甲\n\n```rust\nx\n```\n\n乙", Key::Delete, SemanticAnchor::block(0), "甲\n\n乙", "甲新\n\n乙"),
        ("甲\n\n$$\nx^2\n$$\n\n乙", Key::Backspace, SemanticAnchor::block(2), "甲\n\n乙", "甲\n\n新乙"),
        (
            "> 甲\n>\n> > [!NOTE]\n> > 提示\n>\n> 乙\n\n丙",
            Key::Backspace,
            SemanticAnchor { block_index: 0, path: vec![2], byte_in_value: 0 },
            "> 甲\n> \n> 乙\n\n丙",
            "> 甲\n> \n> 新乙\n\n丙",
        ),
    ] {
        let (_dir, mut h) = fixture(source, "结构块.md");
        let id = h.app.active.unwrap();
        let loaded = h.app.tab_mut(id).unwrap().ready_mut().unwrap();
        let note = loaded.note.as_mut().unwrap();
        let (start, end) = note.document.rich_subtree_text_range(&paragraph).unwrap();
        let caret = if key == Key::Delete { end } else { start };
        let caret_byte = note.document.source_byte_at(&caret).unwrap();
        note.view.restore_selection(loaded.source.revision(), (caret.clone(), caret));
        for _ in 0..3 {
            h.frame();
        }
        h.key(key);
        for _ in 0..3 {
            h.context.input.push_key_event(key, true);
            h.frame();
        }
        assert_eq!(h.app.active_tab().unwrap().ready().unwrap().source.text(), source);
        h.key(Key::Escape);
        let loaded = h.app.active_tab().unwrap().ready().unwrap();
        assert_eq!(loaded.source.selection(), caret_byte..caret_byte);
        focused_caret(&mut h);
        h.context.input.push_key_event(key, true);
        h.frame();
        h.key(key);
        assert_eq!(h.app.active_tab().unwrap().ready().unwrap().source.text(), source);
        h.key(key);
        assert_eq!(h.app.active_tab().unwrap().ready().unwrap().source.text(), retained);
        focused_caret(&mut h);

        history(&mut h, false);
        let loaded = h.app.active_tab().unwrap().ready().unwrap();
        assert_eq!(loaded.source.text(), source);
        assert_eq!(loaded.source.selection(), caret_byte..caret_byte);
        history(&mut h, true);
        focused_caret(&mut h);
        h.context.input.text.push_str("新");
        h.frame();
        assert_eq!(h.app.active_tab().unwrap().ready().unwrap().source.text(), typed);
    }
}

#[test]
fn clicking_a_rule_deletes_only_that_block() {
    for (source, key, retained) in [
        ("---", Key::Delete, None),
        ("- 甲\n\n---\n\n- 乙", Key::Backspace, Some(("- 甲", "- 乙"))),
        ("> 甲\n>\n> ---\n>\n> 乙", Key::Delete, Some(("> 甲", "> 乙"))),
    ] {
        let (_dir, mut h) = fixture(source, "分隔线.md");
        h.click_label("分隔线");
        h.key(key);
        let current = h.app.active_tab().unwrap().ready().unwrap().source.text();
        assert!(!current.contains("---"), "{current}");
        if let Some((first, last)) = retained {
            assert!(current.contains(first) && current.contains(last), "{current}");
        } else {
            assert_eq!(current, "");
            focused_caret(&mut h);
        }
        history(&mut h, false);
        assert_eq!(h.app.active_tab().unwrap().ready().unwrap().source.text(), source);
    }
}

#[test]
fn undo_unwrap_keeps_the_showcase_disclosure_and_a_working_caret_in_view() {
    let (_dir, mut h) = fixture(
        include_str!("../../../../../src/features/welcome/showcase.nb"),
        "欢迎使用 NoteBoard.nb",
    );
    for _ in 0..36 {
        h.context.input.pointer = Some((560., 330.));
        h.context.input.scroll = 250.;
        for _ in 0..4 {
            h.frame();
        }
        if button(&h, "折叠块操作").is_some_and(|(_, y)| (220.0..510.0).contains(&y)) {
            break;
        }
    }
    let (_, y) = button(&h, "折叠块操作").unwrap();
    h.click_label("折叠块操作");
    let (x, menu_y) = h.menu_entry("还原为正文");
    h.click(x, menu_y);
    for _ in 0..4 {
        h.frame();
    }
    assert!((focused_caret(&mut h).y - y).abs() < 50.);
    assert!(button(&h, "折叠块操作").is_none());
    for redo in [false, true, false, true, false] {
        history(&mut h, redo);
        if !redo {
            assert!((button(&h, "折叠块操作").unwrap().1 - y).abs() < 25.);
            assert!(button(&h, "展开内容").is_some());
        }
        assert!((focused_caret(&mut h).y - y).abs() < 90.);
    }
    let para = h
        .context
        .accessibility()
        .nodes
        .iter()
        .filter_map(|(_, node)| {
            (node.label() == Some("正文段落"))
                .then(|| node.bounds())
                .flatten()
        })
        .find(|r| 200. < r.y0 && r.y1 < 680.)
        .unwrap();
    // A press can arrive before the user releases Ctrl from the last undo.
    h.context.input.command = true;
    h.click(para.x0 as f32 + 30., para.y0 as f32 + 10.);
    h.context.input.command = false;
    let caret = focused_caret(&mut h);
    assert!((caret.y - para.y0 as f32).abs() < 15.);
    let other = h
        .context
        .accessibility()
        .nodes
        .iter()
        .filter_map(|(_, node)| {
            (node.label() == Some("正文段落"))
                .then(|| node.bounds())
                .flatten()
        })
        .find(|r| r.y0 > para.y1 && r.y1 < 680.)
        .unwrap();
    h.click(other.x0 as f32 + 52., other.y0 as f32 + 10.);
    let caret = focused_caret(&mut h);
    assert!((caret.y - other.y0 as f32).abs() < 15.);
    let byte = h.app.active_tab().unwrap().ready().unwrap().source.caret();
    h.context.input.preedit = "ji".into();
    assert!(focused_caret(&mut h).x > caret.x);
    h.context.input.preedit.clear();
    h.context.input.text.push_str("继续写");
    h.frame();
    assert!(
        h.app.active_tab().unwrap().ready().unwrap().source.text()[byte..].starts_with("继续写")
    );
    history(&mut h, false);
    assert_eq!(focused_caret(&mut h), caret);

    // Scrolling away after an undo must keep the insertion point alive even
    // when that paragraph is no longer in the visible range.
    h.context.input.pointer = Some((560., 330.));
    h.context.input.scroll = -1800.;
    for _ in 0..6 {
        h.frame();
    }
    let start = std::time::Instant::now();
    for ms in [0, 800, 1020] {
        h.context.input.control_released_alone = true;
        for frame in 0..6 {
            h.context.input.time = Some(start + std::time::Duration::from_millis(ms + 16 * frame));
            h.frame();
        }
        if ms < 1020 {
            assert!(
                h.frame()
                    .ime_area
                    .is_none_or(|r| r.y > 720. || r.bottom() < 72.)
            );
        }
    }
    assert_eq!(
        h.app.active_tab().unwrap().ready().unwrap().source.caret(),
        byte
    );
    assert!((focused_caret(&mut h).y - 390.).abs() < 70.);
}

#[test]
fn checkbox_history_tracks_the_clicked_task_even_when_the_caret_was_elsewhere() {
    let source = "起始段落\n\n- [ ] 第一项\n- [ ] 第二项\n\n末尾";
    let (_dir, mut h) = fixture(source, "清单.md");
    let second = h
        .context
        .accessibility()
        .nodes
        .iter()
        .filter(|(_, node)| node.label() == Some("切换完成状态"))
        .filter_map(|(_, node)| node.bounds())
        .max_by(|a, b| a.y0.total_cmp(&b.y0))
        .unwrap();
    h.click(
        ((second.x0 + second.x1) / 2.) as f32,
        ((second.y0 + second.y1) / 2.) as f32,
    );
    for _ in 0..3 {
        h.frame();
    }
    for redo in [false, true, false] {
        history(&mut h, redo);
        let loaded = h.app.active_tab().unwrap().ready().unwrap();
        assert_eq!(loaded.source.text() != source, redo);
        assert!(loaded.source.text()[loaded.source.caret()..].starts_with("第二项"));
        focused_caret(&mut h);
    }
}

#[test]
fn repeated_history_restores_container_and_nested_cell_carets() {
    let para = |text: &str| json!({"type":"paragraph","content":[{"type":"text","text":text}]});
    let callout = json!({"type":"githubAlert","attrs":{"kind":"tip"},"content":[para("提示正文")]});
    let quote = json!({"type":"blockquote","content":[para("引用正文")]});
    let nested = json!({"type":"disclosure","attrs":{"open":true,"title":"展开"},
        "content":[para("容器内容"),callout]});
    let table = json!({"type":"table","content":[{"type":"tableRow","content":[
        {"type":"tableCell","content":[para("首格")]},
        {"type":"tableCell","content":[{"type":"heading","attrs":{"level":2},"content":[{"type":"text","text":"目标单元格"}]}]}
    ]}]});
    for (node, action, expected) in [
        (
            quote,
            RichAction::BlockEdit {
                range: 1..2,
                operation: BlockEdit::RestoreParagraph,
            },
            "引用正文",
        ),
        (
            nested,
            RichAction::Container {
                index: 1,
                path: vec![1],
                expected: ContainerKind::Callout,
                operation: ContainerEdit::Unwrap,
            },
            "提示正文",
        ),
        (
            table,
            RichAction::Table {
                index: 1,
                path: vec![],
                operation: TableEdit::FormatCells {
                    area: TableArea {
                        rows: 0..1,
                        columns: 1..2,
                    },
                    format: RichFormat::Paragraph,
                },
            },
            "目标单元格",
        ),
    ] {
        let source = format!("前文\n\n{}\n\n后文", authored_block(&node));
        let (_dir, mut h) = fixture(&source, "容器.md");
        if matches!(action, RichAction::Table { .. }) {
            // A whole-cell selection hands the keyboard to the grid, clearing
            // the prose selection. Undo must reclaim it from this state.
            let cell = h
                .context
                .accessibility()
                .nodes
                .iter()
                .filter_map(|(_, node)| {
                    (node.label() == Some("正文段落"))
                        .then(|| node.bounds())
                        .flatten()
                })
                .max_by(|a, b| a.x0.total_cmp(&b.x0))
                .unwrap();
            h.click(cell.x0 as f32 - 5., cell.y0 as f32 + 10.);
            assert!(button(&h, "表格选区").is_some());
        }
        let id = h.app.active.unwrap();
        let loaded = h.app.tab_mut(id).unwrap().ready_mut().unwrap();
        handle_rich_action(loaded, action).unwrap();
        for _ in 0..4 {
            h.frame();
        }
        let edited = h.app.active_tab().unwrap().ready().unwrap().source.text();
        assert_ne!(edited, source);
        for redo in [false, true, false] {
            history(&mut h, redo);
            let loaded = h.app.active_tab().unwrap().ready().unwrap();
            let text = loaded.source.text();
            assert_eq!(text, if redo { &edited } else { &source }.as_str());
            assert!(
                text[loaded.source.caret()..].starts_with(expected),
                "{expected} at {}",
                loaded.source.caret()
            );
            focused_caret(&mut h);
        }
        for word in ["甲", "乙", "丙"] {
            h.context.input.text.push_str(word);
            h.frame();
        }
        for _ in 0..3 {
            h.context.input.keys.push(Key::Undo);
            h.context.input.push_shortcut(Shortcut::command('z'));
            h.frame();
        }
        assert_eq!(
            h.app.active_tab().unwrap().ready().unwrap().source.text(),
            source
        );
        focused_caret(&mut h);
        h.context.input.text.push_str("重写");
        h.frame();
        assert!(
            h.app
                .active_tab()
                .unwrap()
                .ready()
                .unwrap()
                .source
                .text()
                .contains(&format!("重写{expected}"))
        );
    }
}
