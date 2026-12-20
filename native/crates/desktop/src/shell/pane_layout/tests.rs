use super::*;
use crate::{
    app::panes::{DragTab, Side},
    format::{FileFormat, FileKind},
    palette::ThemeName,
    session::View,
    tab::Tab,
};
use cpui::{App, Context, Offscreen};

type Operation = Box<dyn FnOnce(&mut Desktop, &mut Ui<'_>)>;

struct Workspace {
    desktop: Desktop,
    next: Option<Operation>,
}

impl App for Workspace {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        self.desktop.synchronize_panes();
        if let Some(next) = self.next.take() {
            next(&mut self.desktop, ui);
        }
        self.desktop.ui(ui);
    }
}

fn workspace() -> Workspace {
    let mut desktop = Desktop::new(Vec::new(), false);
    for (index, (title, heading)) in [
        ("Field notes.md", "Field notes"),
        ("Review.md", "Research review"),
        ("Checklist.md", "Checklist"),
        ("Outline.md", "Outline"),
        ("Reference.md", "Reference"),
    ]
    .into_iter()
    .enumerate()
    {
        let mut tab = Tab::draft(index as u64 + 1, FileFormat::draft(FileKind::Markdown));
        tab.title = title.to_owned();
        if index == 1 {
            tab.view = View::Source;
        }
        let note = format!(
            "# {heading}\n\nThe observations from the morning session.\n\n## Details\n\nA short passage to compare side by side.\n\n- Read the draft\n- Check the headings\n"
        );
        let loaded = tab.ready_mut().unwrap();
        loaded.source.replace(0..0, &note);
        loaded.source.select_range(0..0);
        desktop.tabs.push(tab);
    }
    desktop.active = Some(1);
    Workspace {
        desktop,
        next: None,
    }
}

fn frames(cx: &mut Context, target: &mut Offscreen, app: &mut Workspace) {
    for _ in 0..5 {
        cx.frame(target, app);
    }
}

fn bounds(cx: &Context, label: &str) -> Vec<Rect> {
    cx.accessibility()
        .nodes
        .iter()
        .filter_map(|(_, node)| {
            if node.label() != Some(label) {
                return None;
            }
            let r = node.bounds()?;
            Some(Rect::new(
                r.x0 as f32,
                r.y0 as f32,
                r.width() as f32,
                r.height() as f32,
            ))
        })
        .filter(|rect| rect.w > 0. && rect.h > 0.)
        .collect()
}

fn center(rect: Rect) -> (f32, f32) {
    (rect.x + rect.w * 0.5, rect.y + rect.h * 0.5)
}

fn assert_in_pane(cx: &Context, label: &str, pane: Rect) -> Rect {
    bounds(cx, label)
        .into_iter()
        .find(|rect| {
            let (x, y) = center(*rect);
            pane.contains(x, y)
        })
        .unwrap_or_else(|| panic!("{label}: {:?} outside {pane:?}", bounds(cx, label)))
}

fn click(cx: &mut Context, target: &mut Offscreen, app: &mut Workspace, rect: Rect) {
    cx.input.pointer = Some(center(rect));
    cx.frame(target, app);
    cx.input.down = true;
    cx.input.pressed = true;
    cx.frame(target, app);
    cx.input.down = false;
    cx.input.released = true;
    frames(cx, target, app);
}

fn capture(target: &Offscreen, name: &str) {
    let Some(directory) = std::env::var_os("NOTEBOARD_PANE_SCREENSHOTS") else {
        return;
    };
    crate::test_support::save_snapshot(target, directory.into(), &format!("{name}.png"));
}

#[test]
fn tab_menu_owns_the_pointer_over_the_block_gutter() {
    let mut app = workspace();
    let mut cx = Context::new(ThemeName::ChenGuang.theme());
    let mut target = Offscreen::new(1140., 640., 1.).unwrap();
    frames(&mut cx, &mut target, &mut app);
    let title = app.desktop.panes.tab_strips[&0].tabs[0].1;
    let paragraph = bounds(&cx, "正文段落")[0];
    cx.input.pointer = Some((paragraph.x + 8., center(paragraph).1));
    frames(&mut cx, &mut target, &mut app);
    let handle = bounds(&cx, "内容块操作")[0];
    cx.input.pointer = Some((center(title).0, title.bottom() - 4.));
    cx.input.secondary = true;
    frames(&mut cx, &mut target, &mut app);
    let item = bounds(&cx, "更多分屏")[0].intersect(handle);
    assert!(item.w > 0. && item.h > 0., "expected a menu over {handle:?}");
    cx.input.pointer = Some(center(item));
    cx.input.time = Some(std::time::Instant::now() + std::time::Duration::from_millis(320));
    frames(&mut cx, &mut target, &mut app);
    capture(&target, "tab-menu-over-gutter");
    assert!(bounds(&cx, "内容块操作").is_empty());
    click(&mut cx, &mut target, &mut app, item);
    assert!(!bounds(&cx, "移到左侧").is_empty());
    let move_down = bounds(&cx, "移到下方")[0];
    click(&mut cx, &mut target, &mut app, move_down);
    assert_eq!(app.desktop.panes.body_rects.len(), 2);
    let row = bounds(&cx, "正文段落")[0];
    cx.input.pointer = Some((row.x + 8., center(row).1));
    frames(&mut cx, &mut target, &mut app);
    assert!(!bounds(&cx, "内容块操作").is_empty());
}

#[test]
fn tab_drag_leaves_the_document_still_and_drops_over_its_controls() {
    let mut app = workspace();
    let source = &mut app.desktop.tabs[0].ready_mut().unwrap().source;
    source.replace(0..source.text().len(), &"正文段落。\n\n".repeat(100));
    source.select_range(0..0);
    let mut cx = Context::new(ThemeName::ChenGuang.theme());
    let mut target = Offscreen::new(1200., 640., 1.).unwrap();
    frames(&mut cx, &mut target, &mut app);
    let pane = app.desktop.panes.body_rects[&0];
    let nav = assert_in_pane(&cx, "展开导航面板", pane);
    let (_, tab) = app.desktop.panes.tab_strips[&0].tabs[1];
    cx.input.pointer = Some(center(tab));
    cx.input.down = true;
    cx.input.pressed = true;
    cx.frame(&mut target, &mut app);
    cx.input.pointer = Some((center(pane).0, pane.bottom() - 6.));
    frames(&mut cx, &mut target, &mut app);
    cx.input.scroll = 320.;
    frames(&mut cx, &mut target, &mut app);
    let note = app.desktop.tab(1).unwrap().ready().unwrap().note.as_ref().unwrap();
    assert!(note.view.reading_offset() < 1.);
    assert!(bounds(&cx, "内容块操作").is_empty());
    cx.input.pointer = Some(center(nav));
    frames(&mut cx, &mut target, &mut app);
    capture(&target, "tab-dock-preview");
    cx.input.down = false;
    cx.input.released = true;
    frames(&mut cx, &mut target, &mut app);
    assert_eq!(app.desktop.panes.body_rects.len(), 2);
    assert_eq!(app.desktop.panes.tabs(1), [2]);
    assert_eq!(app.desktop.active, Some(1));
    assert!(bounds(&cx, "收起导航面板").is_empty());
}

#[test]
fn horizontal_row_places_each_tab_in_the_window_header() {
    let mut app = workspace();
    let mut cx = Context::new(ThemeName::ChenGuang.theme());
    let mut target = Offscreen::new(1440., 860., 1.).unwrap();
    app.next = Some(Box::new(|desktop, ui| {
        desktop.split_tab(DragTab(0, 2), 0, Side::Right, false, ui);
    }));
    frames(&mut cx, &mut target, &mut app);
    let left = app.desktop.panes.body_rects[&0];
    let right = app.desktop.panes.body_rects[&1];
    assert_eq!(left.y, HEADER);
    assert_eq!(right.y, HEADER);
    assert_eq!(right.x - left.right(), PANE_DIVIDER);
    for (name, body) in [("Field notes.md", left), ("Review.md", right)] {
        assert_in_pane(&cx, name, Rect::new(body.x, 0., body.w, HEADER));
        assert_in_pane(&cx, "收起操作栏", Rect::new(body.x, body.y, body.w, 36.));
    }
    capture(&target, "side-by-side");
}

#[test]
fn stacked_tabs_leave_equal_content_heights() {
    let mut app = workspace();
    let mut cx = Context::new(ThemeName::ChenGuang.theme());
    let mut target = Offscreen::new(1100., 860., 1.).unwrap();
    app.next = Some(Box::new(|desktop, ui| {
        desktop.split_tab(DragTab(0, 2), 0, Side::Bottom, false, ui);
    }));
    frames(&mut cx, &mut target, &mut app);
    let upper = app.desktop.panes.body_rects[&0];
    let lower = app.desktop.panes.body_rects[&1];
    assert_eq!(upper.y, HEADER);
    assert!((upper.h - lower.h).abs() <= 1., "{upper:?} {lower:?}");
    assert!((lower.y - upper.bottom() - HEADER - PANE_DIVIDER).abs() <= 1.);
    assert_in_pane(
        &cx,
        "Review.md",
        Rect::new(lower.x, lower.y - HEADER, lower.w, HEADER),
    );
    capture(&target, "stacked");
}

#[test]
fn ctrl_locates_the_editing_pane_even_when_the_pointer_is_in_its_neighbor() {
    use std::time::{Duration, Instant};
    for duplicate in [false, true] {
        let mut app = workspace();
        let text = "可编辑的段落。\n\n".repeat(120);
        for tab in app
            .desktop
            .tabs
            .iter_mut()
            .filter(|tab| matches!(tab.id, 1 | 2))
        {
            tab.view = View::Note;
            let source = &mut tab.ready_mut().unwrap().source;
            source.replace(0..source.text().len(), &text);
            source.select_range(0..0);
        }
        let right_id = if duplicate { 1 } else { 2 };
        app.next = Some(Box::new(move |desktop, ui| {
            desktop.split_tab(DragTab(0, right_id), 0, Side::Right, duplicate, ui);
        }));
        let mut cx = Context::new(ThemeName::ChenGuang.theme());
        let mut target = Offscreen::new(1280., 740., 1.).unwrap();
        frames(&mut cx, &mut target, &mut app);
        let left = app.desktop.panes.body_rects[&0];
        let right = app.desktop.panes.body_rects[&1];
        let edit =
            |cx: &mut Context, target: &mut Offscreen, app: &mut Workspace, pane: Rect, label| {
                let tab = assert_in_pane(cx, label, Rect::new(pane.x, 0., pane.w, HEADER));
                click(cx, target, app, tab);
                let paragraph =
                    assert_in_pane(cx, "正文段落", Rect::new(pane.x, 165., pane.w, 160.));
                click(cx, target, app, paragraph);
            };
        edit(&mut cx, &mut target, &mut app, left, "Field notes.md");
        cx.input.scroll = 920.;
        frames(&mut cx, &mut target, &mut app);
        let reading = |app: &Workspace| {
            app.desktop
                .active_tab()
                .unwrap()
                .ready()
                .unwrap()
                .note
                .as_ref()
                .unwrap()
                .view
                .reading_offset()
        };
        let left_offset = reading(&app);
        assert!(left_offset > 500.);
        edit(
            &mut cx,
            &mut target,
            &mut app,
            right,
            if duplicate {
                "Field notes.md"
            } else {
                "Review.md"
            },
        );
        let caret = cx.frame(&mut target, &mut app).ime_area.unwrap();
        assert!(right.contains(caret.x, caret.y));
        cx.input.scroll = 1550.;
        frames(&mut cx, &mut target, &mut app);
        let right_offset = reading(&app);
        assert!(right_offset > 1100.);
        cx.input.pointer = Some(center(left));
        let now = Instant::now();
        for ms in [0, 185] {
            cx.input.control_released_alone = true;
            for frame in 0..7 {
                cx.input.time = Some(now + Duration::from_millis(ms + frame * 16));
                cx.frame(&mut target, &mut app);
            }
            assert_eq!(app.desktop.panes.active, 1);
            if ms == 0 {
                assert!((reading(&app) - right_offset).abs() < 2.);
            }
        }
        let caret = cx.frame(&mut target, &mut app).ime_area.unwrap();
        assert!(right.contains(caret.x, caret.y) && reading(&app) < 330.);
        capture(
            &target,
            if duplicate {
                "ctrl-same-document"
            } else {
                "ctrl-two-documents"
            },
        );
        let tab = assert_in_pane(&cx, "Field notes.md", Rect::new(left.x, 0., left.w, HEADER));
        click(&mut cx, &mut target, &mut app, tab);
        assert!((reading(&app) - left_offset).abs() < 2.);
        cx.input.pointer = Some(center(right));
        for ms in [1200, 1380] {
            cx.input.time = Some(now + Duration::from_millis(ms));
            cx.input.control_released_alone = true;
            frames(&mut cx, &mut target, &mut app);
        }
        let caret = cx.frame(&mut target, &mut app).ime_area.expect("reactivated tab caret");
        assert!(left.contains(caret.x, caret.y) && reading(&app) < 330.);
    }
}

#[test]
fn ctrl_locates_the_caret_in_a_mixed_note_and_plain_text_split() {
    use std::{
        path::Path,
        time::{Duration, Instant},
    };

    let mut app = workspace();
    app.desktop.caret_tip = crate::caret::Tip::Done;
    // The editable source of an NB tab is the projection used by its rich view.
    let note_text = "可编辑的笔记段落。\n\n".repeat(180);
    let plain_text = "0123456789  plain text\n".repeat(250);
    for (index, (title, text)) in [("Notebook.nb", note_text), ("Log.txt", plain_text)]
        .into_iter()
        .enumerate()
    {
        let mut tab = Tab::draft(index as u64 + 1, FileFormat::for_path(Path::new(title)));
        tab.title = title.to_owned();
        let source = &mut tab.ready_mut().unwrap().source;
        assert!(source.replace(0..0, &text));
        source.select_range(0..0);
        app.desktop.tabs[index] = tab;
    }
    app.next = Some(Box::new(|desktop, ui| {
        desktop.split_tab(DragTab(0, 2), 0, Side::Right, false, ui);
        desktop.activate_in_group(0, 1, ui);
    }));
    let mut theme = ThemeName::ChenGuang.theme();
    theme.motion = 0.;
    let mut cx = Context::new(theme);
    let mut target = Offscreen::new(1280., 740., 1.).unwrap();
    frames(&mut cx, &mut target, &mut app);
    let left = app.desktop.panes.body_rects[&0];
    let right = app.desktop.panes.body_rects[&1];
    let paragraph = assert_in_pane(&cx, "正文段落", Rect::new(left.x, 200., left.w, 100.));
    let plain = assert_in_pane(&cx, "源码编辑器", right);
    let pick = |x, y| Rect::new(x - 1., y - 1., 2., 2.);
    let caret = |cx: &mut Context, target: &mut Offscreen, app: &mut Workspace| {
        cx.frame(target, app).ime_area.filter(|area| area.w <= 6.)
    };
    let now = Instant::now();
    let tick = |cx: &mut Context, target: &mut Offscreen, app: &mut Workspace, ms, ctrl| {
        cx.input.time = Some(now + Duration::from_millis(ms));
        cx.input.control_released_alone = ctrl;
        cx.frame(target, app);
    };

    for (group, pane, neighbor, at) in [
        (1, right, left, pick(plain.x + 100., plain.y + 240.)),
        (0, left, right, pick(paragraph.x + 35., center(paragraph).1)),
    ] {
        click(&mut cx, &mut target, &mut app, at);
        assert_eq!(app.desktop.panes.active, group);
        let original = caret(&mut cx, &mut target, &mut app).expect("first body click focuses text");
        assert!(
            pane.contains(original.x, original.y) && (center(original).1 - center(at).1).abs() < 18.,
            "the first click should put the caret on the clicked line, got {original:?} for {at:?}"
        );
        let active_byte = |app: &Workspace| {
            app.desktop.active_tab().unwrap().ready().unwrap().source.caret()
        };
        let original_byte = active_byte(&app);
        assert!(original_byte > 0);

        cx.input.pointer = Some(center(neighbor));
        let start = if group == 1 { 0 } else { 2400 };
        tick(&mut cx, &mut target, &mut app, start, false);
        let before = target.snapshot().pixels.clone();
        tick(&mut cx, &mut target, &mut app, start + 50, true);
        let pulse = target.snapshot();
        let (x, y) = center(original);
        let stride = pulse.width as usize;
        let changed = before
            .iter()
            .zip(&pulse.pixels)
            .enumerate()
            .filter(|(i, (a, b))| {
                let px = (i % stride) as f32;
                let py = (i / stride) as f32;
                (px - x).abs() <= 55. && (py - y).abs() <= 55. && a != b
            })
            .count();
        assert!(changed > 80, "the pulse should mark the caret in pane {group}");
        assert_eq!(active_byte(&app), original_byte);

        // A selection still has an active end. Ctrl must locate that end
        // without collapsing the selection or activating the hovered pane.
        cx.input.shift = true;
        cx.input.keys.push(cpui::Key::Right);
        tick(&mut cx, &mut target, &mut app, start + 700, false);
        cx.input.shift = false;
        frames(&mut cx, &mut target, &mut app);
        let selected = |app: &Workspace| {
            app.desktop.active_tab().unwrap().ready().unwrap().source.selection()
        };
        let range = selected(&app);
        assert!(range.start == original_byte && range.end > original_byte);
        cx.input.pointer = Some(center(pane));
        cx.input.scroll = 1520.;
        frames(&mut cx, &mut target, &mut app);
        assert!(caret(&mut cx, &mut target, &mut app).is_none());
        cx.input.pointer = Some(center(neighbor));
        tick(&mut cx, &mut target, &mut app, start + 800, true);
        assert!(caret(&mut cx, &mut target, &mut app).is_none());
        tick(&mut cx, &mut target, &mut app, start + 990, true);
        frames(&mut cx, &mut target, &mut app);
        let returned = caret(&mut cx, &mut target, &mut app).expect("double Ctrl returns to text");
        assert!(pane.contains(returned.x, returned.y));
        assert_eq!(app.desktop.panes.active, group);
        assert_eq!(selected(&app), range);
        assert_eq!(active_byte(&app), range.end);
    }
}

#[test]
fn grid_keeps_toolbars_and_navigation_with_their_panes_beside_a_reference() {
    let mut app = workspace();
    let mut cx = Context::new(ThemeName::ChenGuang.theme());
    let mut target = Offscreen::new(1440., 860., 1.).unwrap();
    app.next = Some(Box::new(|desktop, ui| {
        desktop.split_tab(DragTab(0, 2), 0, Side::Right, false, ui);
        desktop.split_tab(DragTab(0, 3), 0, Side::Bottom, false, ui);
        desktop.split_tab(DragTab(0, 4), 1, Side::Bottom, false, ui);
    }));
    frames(&mut cx, &mut target, &mut app);
    capture(&target, "grid");
    app.next = Some(Box::new(|desktop, ui| desktop.open_reference(5, ui)));
    frames(&mut cx, &mut target, &mut app);
    let bodies = app.desktop.panes.body_rects.clone();
    assert_eq!(bodies.len(), 4);
    assert_eq!(app.desktop.reference.active(), Some(5));
    assert!(bodies[&1].right() < 1440. - 200.);
    for (group, name) in [
        (0, "Field notes.md"),
        (1, "Review.md"),
        (2, "Checklist.md"),
        (3, "Outline.md"),
    ] {
        let body = bodies[&group];
        assert_in_pane(
            &cx,
            name,
            Rect::new(body.x, body.y - HEADER, body.w, HEADER),
        );
        assert_in_pane(&cx, "收起操作栏", body);
    }
    let lower = bodies[&3];
    let trigger = assert_in_pane(&cx, "展开导航面板", lower);
    click(&mut cx, &mut target, &mut app, trigger);
    assert_eq!(app.desktop.active, Some(4));
    let panel = assert_in_pane(&cx, "收起导航面板", lower);
    let other = bodies[&0];
    let toolbar = assert_in_pane(&cx, "收起操作栏", other);
    click(&mut cx, &mut target, &mut app, toolbar);
    assert_eq!(app.desktop.active, Some(1));
    assert_eq!(bodies, app.desktop.panes.body_rects);
    assert_eq!(assert_in_pane(&cx, "收起导航面板", lower), panel);
    assert_eq!(bounds(&cx, "收起操作栏").len(), 3);

    cx.input.pointer = Some((center(other).0, other.y + 12.));
    let time = std::time::Instant::now();
    cx.input.time = Some(time);
    cx.frame(&mut target, &mut app);
    cx.input.time = Some(time + std::time::Duration::from_millis(250));
    frames(&mut cx, &mut target, &mut app);
    let handle = assert_in_pane(&cx, "展开操作栏", other);
    assert!(
        (center(handle).0 - center(other).0).abs() <= 1.,
        "{handle:?} {other:?}"
    );
    capture(&target, "grid-with-reference");
    click(&mut cx, &mut target, &mut app, handle);
    assert_eq!(bounds(&cx, "收起操作栏").len(), 4);
}
