use super::*;
use crate::palette::ThemeName;
use cpui::{App, Context, Offscreen};
use noteboard_document::Format;

struct Note(RichView, Document);

impl App for Note {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        self.0.show(
            ui,
            &self.1,
            self.1.revision(),
            0,
            0,
            ThemeName::ChenGuang.palette(),
            520.,
            None,
        );
    }
}

fn frames(ctx: &mut Context, target: &mut Offscreen, note: &mut Note) {
    for _ in 0..4 {
        ctx.frame(target, note);
    }
}

fn hover(ctx: &mut Context, target: &mut Offscreen, note: &mut Note, label: &str) {
    let tree = ctx.accessibility();
    let rect = tree
        .nodes
        .iter()
        .filter_map(|(_, n)| (n.label() == Some(label)).then(|| n.bounds()).flatten())
        .find(|r| r.x0 >= 560.)
        .unwrap_or_else(|| panic!("missing control {label}"));
    ctx.input.pointer = Some((
        (rect.x0 + rect.x1) as f32 / 2.,
        (rect.y0 + rect.y1) as f32 / 2.,
    ));
    ctx.frame(target, note);
}

fn click(ctx: &mut Context, target: &mut Offscreen, note: &mut Note, label: &str) {
    hover(ctx, target, note, label);
    ctx.input.down = true;
    ctx.input.pressed = true;
    ctx.frame(target, note);
    ctx.input.down = false;
    ctx.input.released = true;
    frames(ctx, target, note);
}

#[test]
fn continuous_scroll_over_the_navigation_trigger_keeps_the_document_moving() {
    let mut note = Note(
        RichView::new(),
        Document::open(Format::Markdown, &"正文\n\n".repeat(60)),
    );
    let mut ctx = Context::new(ThemeName::ChenGuang.theme());
    let mut target = Offscreen::new(800., 520., 1.).unwrap();
    frames(&mut ctx, &mut target, &mut note);
    let mut now = Instant::now();
    ctx.input.time = Some(now);
    hover(&mut ctx, &mut target, &mut note, "展开导航面板");
    for _ in 0..6 {
        let before = note.0.scroll.offset;
        now += Duration::from_millis(60);
        ctx.input.time = Some(now);
        ctx.input.scroll = 18.;
        ctx.frame(&mut target, &mut note);
        assert!(note.0.scroll.offset > before + 16.);
        assert!(note.0.navigation.panel.is_none());
    }
    ctx.input.pointer = Some((30., 400.));
    ctx.frame(&mut target, &mut note);
    hover(&mut ctx, &mut target, &mut note, "展开导航面板");
    ctx.input.time = Some(now + PREVIEW_DELAY);
    frames(&mut ctx, &mut target, &mut note);
    assert!(note.0.navigation.surface.peek);
}

#[test]
fn floating_navigation_preserves_reading_width_and_distinguishes_fold_from_jump() {
    let mut note = Note(
        RichView::new(),
        Document::open(Format::Markdown, "# First\n\n## Child\n\n# Peer\n\nBody"),
    );
    let mut ctx = Context::new(ThemeName::ChenGuang.theme());
    let mut target = Offscreen::new(800., 520., 1.).unwrap();
    frames(&mut ctx, &mut target, &mut note);
    let width = note.0.scroll.viewport.w;
    assert!(note.0.navigation.panel == Some(Panel::Outline));
    click(&mut ctx, &mut target, &mut note, "收起First");
    assert_eq!(note.0.navigation.surface.collapsed.len(), 1);
    assert!(note.0.navigation.quick_history.is_empty());
    assert!(
        ctx.accessibility()
            .nodes
            .iter()
            .all(|(_, n)| n.label() != Some("Child") || n.bounds().is_none_or(|r| r.x0 < 560.))
    );
    click(&mut ctx, &mut target, &mut note, "展开First");
    click(&mut ctx, &mut target, &mut note, "Peer");
    assert!(note.0.quick_return_available(note.1.revision()));
    click(&mut ctx, &mut target, &mut note, "返回跳转前的位置");
    assert!(!note.0.quick_return_available(note.1.revision()));
    click(&mut ctx, &mut target, &mut note, "书签");
    click(&mut ctx, &mut target, &mut note, "添加书签");
    assert_eq!(note.0.navigation.bookmarks.entries.len(), 1);
    click(&mut ctx, &mut target, &mut note, "收起导航面板");
    assert!(note.0.navigation.panel.is_none());
    assert_eq!(note.0.scroll.viewport.w, width);
    click(&mut ctx, &mut target, &mut note, "展开导航面板");
    assert!(note.0.navigation.panel == Some(Panel::Bookmarks));
    click(&mut ctx, &mut target, &mut note, "收起导航面板");
    let mut now = Instant::now();
    for pin in [false, true] {
        ctx.input.time = Some(now);
        hover(&mut ctx, &mut target, &mut note, "展开导航面板");
        assert!(note.0.navigation.panel.is_none());
        now += PREVIEW_DELAY;
        ctx.input.time = Some(now);
        frames(&mut ctx, &mut target, &mut note);
        for _ in 0..10 {
            now += Duration::from_millis(16);
            ctx.input.time = Some(now);
            ctx.frame(&mut target, &mut note);
        }
        frames(&mut ctx, &mut target, &mut note);
        assert!(note.0.navigation.surface.peek);
        ctx.input.pointer = Some((569., 80.)); // Outer half of the resize grip.
        ctx.frame(&mut target, &mut note);
        assert!(note.0.navigation.surface.leave_since.is_none());
        if pin {
            click(&mut ctx, &mut target, &mut note, "固定导航面板");
        }
        ctx.input.pointer = Some((30., 400.));
        ctx.frame(&mut target, &mut note);
        assert!(note.0.navigation.panel.is_some());
        for _ in 0..18 {
            now += Duration::from_millis(16);
            ctx.input.time = Some(now);
            ctx.frame(&mut target, &mut note);
        }
        frames(&mut ctx, &mut target, &mut note);
        assert_eq!(note.0.navigation.panel.is_some(), pin);
    }
}

#[test]
fn find_across_blurred_runs_and_blocks_restores_the_mask_without_editing() {
    let mut doc = Document::empty(Format::NoteBoard);
    doc.set_source(
        "# 开始\n\n问题：\\blur{湖畔}**木屋**和\\blur{树下的答案}\n\n湖畔木屋和未公开的答案",
    )
    .unwrap();
    doc.edit_rich_blocks(2..3, noteboard_document::BlockEdit::Conceal)
        .unwrap();
    let before = (doc.revision(), doc.source().to_owned());
    let mut note = Note(RichView::new(), doc);
    let mut ctx = Context::new(ThemeName::ChenGuang.theme());
    let mut target = Offscreen::new(800., 520., 1.).unwrap();
    frames(&mut ctx, &mut target, &mut note);
    let original = note.0.editor.selection().cloned();
    let width = note.0.scroll.viewport.w;
    assert!(note.0.navigation.panel == Some(Panel::Outline));
    note.0.open_find();
    frames(&mut ctx, &mut target, &mut note);
    assert!(note.0.navigation.panel == Some(Panel::Outline));
    assert_eq!(note.0.scroll.viewport.w, width);
    assert!(ctx.accessibility().nodes.iter().any(|(_, node)| node.label() == Some("关闭查找")));
    ctx.input.text.push_str("湖畔木屋");
    frames(&mut ctx, &mut target, &mut note);
    let nav = &note.0.navigation;
    assert_eq!(nav.matches.len(), 2);
    assert!(nav.matches.iter().all(|hit| !hit.label.contains("答案")));
    assert!(nav.matches.iter().all(|hit| hit.emphasis.is_none()));
    assert!(note.0.editor.find_hit.is_none());
    // Sample well past the filter radius. A whole-block reveal would turn
    // the blurred answer back into high-contrast text next to the match.
    let suffix = |note: &Note, target: &Offscreen| {
        let end = &note.0.navigation.matches[1].selection.1;
        let rect = note.0.editor.caret_rect(end).unwrap();
        let image = target.snapshot();
        let mut darkest = 255;
        for y in rect.y as usize..rect.bottom() as usize {
            let start = y * image.width as usize + rect.x as usize;
            for pixel in &image.pixels[start + 24..start + 80] {
                darkest = darkest.min((pixel >> 16) & 255);
            }
        }
        darkest
    };
    let masked = suffix(&note, &target);
    assert!(masked < 255);
    for expected in [1, 2, 1] {
        ctx.input.keys.push(Key::Enter);
        frames(&mut ctx, &mut target, &mut note);
        let (a, b) = note.0.editor.find_hit.as_ref().unwrap();
        assert_eq!((a.block_index, b.block_index), (expected, expected));
        assert_eq!(a.path == b.path, expected == 2);
        assert_eq!(note.0.editor.selection(), original.as_ref());
        assert!(suffix(&note, &target).abs_diff(masked) <= 2);
    }
    ctx.input.keys.push(Key::Escape);
    frames(&mut ctx, &mut target, &mut note);
    assert!(note.0.editor.find_hit.is_none());
    assert!(!note.0.navigation.find_open);
    assert!(note.0.navigation.panel == Some(Panel::Outline));
    assert_eq!((note.1.revision(), note.1.source().to_owned()), before);
}
