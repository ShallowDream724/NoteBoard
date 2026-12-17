use super::*;
use crate::rich::{RichAction, handle_rich_action};
use noteboard_document::{
    BlockEdit, ContainerEdit, ContainerKind, RichFormat, TableArea, TableEdit, authored_block,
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
