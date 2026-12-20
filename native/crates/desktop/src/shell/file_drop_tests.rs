use super::*;
use cpui::CursorIcon;

fn pointer_target(harness: &Harness, label: &str) -> (f32, f32) {
    let bounds = harness
        .context
        .accessibility()
        .nodes
        .iter()
        .find(|(_, node)| node.label() == Some(label) || node.value() == Some(label))
        .and_then(|(_, node)| node.bounds())
        .unwrap_or_else(|| panic!("missing drop target {label}"));
    (
        ((bounds.x0 + bounds.x1) / 2.0) as f32,
        ((bounds.y0 + bounds.y1) / 2.0) as f32,
    )
}

fn drop_files(harness: &mut Harness, point: (f32, f32), paths: Vec<std::path::PathBuf>) {
    harness.context.input.pointer = Some(point);
    harness.context.input.dropped = paths;
    harness.frame();
    harness.frame();
}

fn open_fixture(paths: Vec<std::path::PathBuf>) -> Harness {
    let mut app = Harness {
        app: Desktop::new(paths, false),
        context: Context::new(ThemeName::ChenGuang.theme()),
        target: Offscreen::new(1200.0, 790.0, 1.0).unwrap(),
    };
    app.frame();
    app.frame();
    app
}

#[test]
fn external_drop_targets_real_workspace_folder_and_travels_through_file_history() {
    let tmp = tempfile::tempdir().unwrap();
    let workspace = tmp.path().join("Workspace");
    let folder = workspace.join("归档");
    fs::create_dir_all(&folder).unwrap();
    let external = tmp.path().join("导入.txt");
    fs::write(&external, "external file").unwrap();
    let copy = folder.join("导入.txt");
    let mut harness = open_fixture(vec![workspace]);
    harness.wait_until(|app| !app.tree.rows.is_empty());
    harness.frame();
    let point = pointer_target(&harness, "归档");
    drop_files(&mut harness, point, vec![external.clone()]);
    harness.wait_until(|app| !app.files.busy && copy.exists());
    assert!(harness.app.tabs.is_empty());
    assert_eq!(fs::read_to_string(&copy).unwrap(), "external file");
    harness.shortcut('z');
    harness.wait_until(|app| !app.files.busy && !copy.exists());
    harness.shortcut('y');
    harness.wait_until(|app| !app.files.busy && copy.exists());
    assert_eq!(fs::read_to_string(&external).unwrap(), "external file");

    drop_files(&mut harness, (600.0, 20.0), vec![external]);
    harness.wait_until(|app| app.active_tab().and_then(Tab::ready).is_some());
    assert_eq!(harness.app.active_tab().unwrap().title, "导入.txt");
    let another = tmp.path().join("另一个文件.txt");
    fs::write(&another, "other").unwrap();
    drop_files(&mut harness, (600.0, 300.0), vec![another]);
    assert_eq!(harness.app.tabs.len(), 2);
    assert_eq!(harness.app.active_tab().unwrap().title, "另一个文件.txt");
}

fn center(rect: cpui::Rect) -> (f32, f32) {
    (rect.x + rect.w / 2., rect.y + rect.h / 2.)
}

fn drag_to(h: &mut Harness, from: (f32, f32), to: (f32, f32)) {
    h.context.input.pointer = Some(from);
    h.context.input.pressed = true;
    h.context.input.down = true;
    h.frame();
    h.context.input.pointer = Some(to);
    h.frame();
    h.frame();
}

fn release_drag(h: &mut Harness) {
    h.context.input.down = false;
    h.context.input.released = true;
    h.frame();
    h.frame();
}

#[test]
fn dropped_files_split_one_nested_group_and_a_tab_inserts_between_groups() {
    let tmp = tempfile::tempdir().unwrap();
    let files: Vec<_> = ["a.txt", "b.txt", "c.txt", "d.txt", "e.txt"].into_iter().map(|name| {
        let path = tmp.path().join(name);
        fs::write(&path, name).unwrap();
        path
    }).collect();
    let mut h = open_fixture(vec![files[0].clone()]);
    h.wait_until(|app| app.active_tab().and_then(Tab::ready).is_some());
    h.frame();
    let left = h.app.panes.body_rects[&0];
    drop_files(&mut h, center(left), vec![files[1].clone()]);
    drop_files(&mut h, (left.right() - 5., center(left).1), vec![files[2].clone()]);
    let right = h.app.panes.active;
    assert_ne!(0, right);
    let upper_right = h.app.panes.body_rects[&right];
    drop_files(&mut h, (center(upper_right).0, upper_right.bottom() - 68.), files[3..].to_vec());
    let lower = h.app.panes.active;
    let lower_rect = h.app.panes.group_rects[&lower];
    assert!(lower_rect.y > upper_right.y + 100.);
    assert_eq!(lower_rect.x, upper_right.x);
    assert_eq!(h.app.panes.group_rects.len(), 3);
    assert_eq!(h.app.panes.tabs(lower).len(), 2);

    let [(left, first), (right, second)] = h.app.panes.tab_strips[&0].tabs[..] else {
        panic!("the left pane should display both tabs");
    };
    let [(remaining, _), (moved, from)] = h.app.panes.tab_strips[&lower].tabs[..] else {
        panic!("the lower pane should display both tabs");
    };
    let to = ((first.right() + second.x) / 2., center(first).1);
    let body_sample = center(h.app.panes.body_rects[&0]);
    let marker_sample = (second.x + 1., to.1);
    let pixel = |h: &Harness, (x, y): (f32, f32)| {
        let image = h.target.snapshot();
        image.pixels[y as usize * image.width as usize + x as usize]
    };
    let body_before = pixel(&h, body_sample);
    let marker_before = pixel(&h, marker_sample);
    drag_to(&mut h, center(from), to);
    assert_eq!(pixel(&h, body_sample), body_before);
    assert_ne!(pixel(&h, marker_sample), marker_before);
    release_drag(&mut h);
    assert_eq!(h.app.panes.tabs(0), [left, moved, right]);
    assert_eq!(h.app.panes.tabs(lower), [remaining]);
    assert_eq!(h.app.panes.active, 0);
}

#[test]
fn tab_dropped_on_the_first_movement_can_split_the_editor() {
    let tmp = tempfile::tempdir().unwrap();
    let paths: Vec<_> = ["a.txt", "b.txt"].into_iter().map(|name| {
        let path = tmp.path().join(name);
        fs::write(&path, name).unwrap();
        path
    }).collect();
    let mut h = open_fixture(vec![paths[0].clone()]);
    h.wait_until(|app| app.active_tab().and_then(Tab::ready).is_some());
    let body = h.app.panes.body_rects[&0];
    drop_files(&mut h, center(body), vec![paths[1].clone()]);
    let (id, tab) = h.app.panes.tab_strips[&0].tabs[1];
    h.context.input.pointer = Some(center(tab));
    h.context.input.pressed = true;
    h.context.input.down = true;
    h.frame();
    h.context.input.pointer = Some((body.right() - 30., center(body).1));
    release_drag(&mut h);
    let group = h.app.panes.active;
    assert_ne!(group, 0);
    assert_eq!(h.app.panes.tabs(group), [id]);
    assert_eq!(h.app.panes.tabs(0).len(), 1);
}

#[test]
fn dragging_the_only_document_to_its_own_edge_opens_a_second_view() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("reading.md");
    fs::write(&path, "正文").unwrap();
    let mut h = open_fixture(vec![path]);
    h.wait_until(|app| app.active_tab().and_then(Tab::ready).is_some());
    h.frame();
    let body = h.app.panes.body_rects[&0];
    let (id, tab) = h.app.panes.tab_strips[&0].tabs[0];
    drag_to(&mut h, center(tab), (body.x + body.w * 0.71, center(body).1));
    release_drag(&mut h);
    assert_eq!(h.app.panes.group_rects.len(), 2);
    assert_ne!(h.app.panes.active, 0);
    assert_eq!(h.app.panes.tabs(0), [id]);
    assert_eq!(h.app.panes.tabs(h.app.panes.active), [id]);
}

#[test]
fn explorer_drag_shades_the_resulting_pane_and_leaves_the_file_in_place() {
    let tmp = tempfile::tempdir().unwrap();
    let first = tmp.path().join("first.txt");
    let second = tmp.path().join("second.txt");
    fs::write(&first, "first").unwrap();
    fs::write(&second, "second").unwrap();
    let mut h = open_fixture(vec![first]);
    h.wait_until(|app| app.tree.rows.len() == 2 && app.active_tab().and_then(Tab::ready).is_some());
    h.frame();
    let body = h.app.panes.body_rects[&0];
    let split = center(body).1;
    let inside = [(body.x + body.w * 0.22, split + 36.), (body.x + body.w * 0.76, body.bottom() - 60.)];
    let outside = (body.x + body.w * 0.76, split - 90.);
    let pixel = |h: &Harness, (x, y): (f32, f32)| {
        let image = h.target.snapshot();
        image.pixels[y as usize * image.width as usize + x as usize]
    };
    let before = inside.map(|point| pixel(&h, point));
    let outside_before = pixel(&h, outside);
    let row = pointer_target(&h, "second.txt");
    drag_to(&mut h, row, (center(body).0, body.bottom() - 6.));
    let cursor = h.frame().cursor;
    assert_eq!(cursor, CursorIcon::Copy);
    assert_eq!(pixel(&h, outside), outside_before);
    for (point, before) in inside.into_iter().zip(before) {
        assert_ne!(pixel(&h, point), before, "missing split preview at {point:?}");
    }
    release_drag(&mut h);
    let group = h.app.panes.active;
    assert_ne!(group, 0);
    assert_eq!(h.app.active_tab().unwrap().title, "second.txt");
    assert_eq!(fs::read_to_string(second).unwrap(), "second");
    for point in inside {
        assert!(h.app.panes.group_rects[&group].contains(point.0, point.1));
    }
}

#[test]
fn pane_plus_opens_a_new_document_in_its_own_inactive_group() {
    let tmp = tempfile::tempdir().unwrap();
    let left = tmp.path().join("left.txt");
    let right = tmp.path().join("right.txt");
    fs::write(&left, "left").unwrap();
    fs::write(&right, "right").unwrap();
    let mut h = open_fixture(vec![left]);
    h.frame();
    let rect = h.app.panes.body_rects[&0];
    drop_files(&mut h, (rect.right() - 5., center(rect).1), vec![right]);
    let right_group = h.app.panes.active;
    let point = center(h.app.panes.body_rects[&0]);
    h.click(point.0, point.1);
    assert_eq!(h.app.panes.active, 0);
    let strip = h.app.panes.tab_strips[&right_group].area.rect();
    let plus = label_bounds(&h, "新建或打开").into_iter()
        .find(|bounds| { let (x,y) = center(*bounds); strip.contains(x, y) }).unwrap();
    let point = center(plus);
    h.click(point.0, point.1);
    let point = h.menu_entry("新建文本文档 (.txt)");
    h.click(point.0, point.1);
    assert_eq!(h.app.panes.active, right_group);
    assert_eq!(h.app.panes.tabs(0).len(), 1);
    assert_eq!(h.app.panes.tabs(right_group).len(), 2);
    assert!(h.app.active_tab().unwrap().path.is_none());
}

#[test]
fn pointer_drag_inside_explorer_moves_the_entry_and_keeps_undo() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().to_path_buf();
    let source = root.join("source.txt");
    let folder = root.join("目标文件夹");
    fs::create_dir(&folder).unwrap();
    fs::write(&source, "move me").unwrap();
    let nested = folder.join("内层文件夹");
    fs::create_dir(&nested).unwrap();
    let dest = nested.join("source.txt");
    let mut harness = open_fixture(vec![root]);
    harness.wait_until(|app| app.tree.rows.len() == 2);
    harness.frame();
    let from = pointer_target(&harness, "source.txt");
    let to = pointer_target(&harness, "目标文件夹");
    harness.context.input.pointer = Some(from);
    harness.context.input.pressed = true;
    harness.context.input.down = true;
    assert_eq!(harness.frame().cursor, CursorIcon::Pointer);
    harness.context.input.pointer = Some((from.0 + 4.0, from.1));
    assert_eq!(harness.frame().cursor, CursorIcon::Pointer);
    harness.context.input.pointer = Some((from.0 + 5.0, from.1));
    assert_eq!(harness.frame().cursor, CursorIcon::NotAllowed);
    assert!(harness.app.drops.folder_hover().is_none());
    harness.context.input.pointer = Some(pointer_target(&harness, "回到主界面"));
    assert_eq!(harness.frame().cursor, CursorIcon::NotAllowed);
    harness.context.input.pointer = Some(to);
    let start = std::time::Instant::now();
    harness.context.input.time = Some(start);
    assert_eq!(harness.frame().cursor, CursorIcon::Move);
    harness.context.input.time = Some(start + Duration::from_millis(500));
    harness.frame();
    assert!(!harness.app.tree.is_expanded(&folder));
    harness.context.input.time = Some(start + Duration::from_millis(650));
    harness.frame();
    harness.wait_until(|app| {
        app.tree
            .rows
            .iter()
            .any(|row| row.path.ends_with("内层文件夹"))
    });
    harness.frame();
    let inner = pointer_target(&harness, "内层文件夹");
    harness.context.input.pointer = Some(inner);
    assert_eq!(harness.frame().cursor, CursorIcon::Move);
    harness.context.input.down = false;
    harness.context.input.released = true;
    assert_eq!(harness.frame().cursor, CursorIcon::Pointer);
    harness.wait_until(|app| !app.files.busy && dest.exists());
    assert!(
        harness
            .app
            .tree
            .paths()
            .iter()
            .any(|path| path.ends_with("内层文件夹"))
    );
    assert!(!source.exists());
    assert!(harness.app.tabs.is_empty());
    harness.shortcut('z');
    harness.wait_until(|app| !app.files.busy && source.exists());
    assert!(!dest.exists());
}

#[test]
fn explorer_drag_rejects_own_subtree_and_clears_feedback_on_cancel() {
    let tmp = tempfile::tempdir().unwrap();
    let folder = tmp.path().join("A");
    let child = folder.join("child");
    fs::create_dir_all(&child).unwrap();
    fs::create_dir(tmp.path().join("B")).unwrap();
    let mut harness = open_fixture(vec![tmp.path().to_owned()]);
    harness.wait_until(|app| app.tree.rows.len() == 2);
    harness.frame();
    let from = pointer_target(&harness, "A");
    harness.click(from.0, from.1);
    harness.wait_until(|app| app.tree.rows.len() == 3);
    harness.frame();
    harness.context.input.pointer = Some(from);
    harness.context.input.pressed = true;
    harness.context.input.down = true;
    harness.frame();
    harness.context.input.pointer = Some(pointer_target(&harness, "B"));
    assert_eq!(harness.frame().cursor, CursorIcon::Move);
    for label in ["A", "child"] {
        harness.context.input.pointer = Some(pointer_target(&harness, label));
        assert_eq!(harness.frame().cursor, CursorIcon::NotAllowed);
        assert!(harness.app.drops.folder_hover().is_none());
    }
    harness.context.input.pointer = Some(pointer_target(&harness, "B"));
    assert_eq!(harness.frame().cursor, CursorIcon::Move);
    harness.context.input.keys.push(Key::Escape);
    assert_eq!(harness.frame().cursor, CursorIcon::Pointer);
    assert!(harness.app.drops.folder_hover().is_none());
    harness.context.input.down = false;
    harness.context.input.released = true;
    assert_eq!(harness.frame().cursor, CursorIcon::Pointer);
    assert!(!harness.app.files.busy);
    assert!(child.is_dir());
}

#[test]
fn explorer_drag_moves_the_selection_in_one_history_step() {
    let temporary = tempfile::tempdir().unwrap();
    let root = temporary.path();
    let folder = root.join("A");
    let child = folder.join("child");
    let target = root.join("B");
    let existing = target.join("existing.txt");
    let source = root.join("source.txt");
    fs::create_dir_all(&child).unwrap();
    fs::create_dir(&target).unwrap();
    fs::write(&existing, "stay here").unwrap();
    fs::write(&source, "move me").unwrap();

    let mut harness = open_fixture(vec![root.to_owned()]);
    harness.wait_until(|app| app.tree.rows.len() == 3);
    for (label, expected_rows) in [("A", 4), ("B", 5)] {
        harness.frame();
        let (x, y) = pointer_target(&harness, label);
        harness.click(x, y);
        harness.wait_until(|app| app.tree.rows.len() == expected_rows);
    }
    harness.frame();
    harness.context.input.command = true;
    for label in ["B", "A", "child", "existing.txt", "source.txt"] {
        let (x, y) = pointer_target(&harness, label);
        harness.click(x, y);
    }
    harness.context.input.command = false;

    harness.context.input.pointer = Some(pointer_target(&harness, "source.txt"));
    harness.context.input.pressed = true;
    harness.context.input.down = true;
    harness.frame();
    for label in ["A", "child"] {
        harness.context.input.pointer = Some(pointer_target(&harness, label));
        assert_eq!(harness.frame().cursor, CursorIcon::NotAllowed);
        assert!(harness.app.drops.folder_hover().is_none());
    }
    harness.context.input.pointer = Some(pointer_target(&harness, "B"));
    assert_eq!(harness.frame().cursor, CursorIcon::Move);
    harness.context.input.down = false;
    harness.context.input.released = true;
    harness.frame();

    let moved_child = target.join("A").join("child");
    let moved_source = target.join("source.txt");
    harness.wait_until(|app| !app.files.busy && moved_child.is_dir() && moved_source.is_file());
    assert!(!folder.exists() && !source.exists());
    assert_eq!(fs::read_to_string(&existing).unwrap(), "stay here");
    assert_eq!(harness.app.status, Some(("已移动 2 项".to_owned(), false)));
    assert!(harness.app.tabs.is_empty());

    harness.shortcut('z');
    harness.wait_until(|app| !app.files.busy && child.is_dir() && source.is_file());
    assert!(!moved_child.exists() && !moved_source.exists());
    harness.shortcut('y');
    harness.wait_until(|app| !app.files.busy && moved_child.is_dir() && moved_source.is_file());
    assert!(!folder.exists() && !source.exists());
}

#[test]
fn image_drop_into_rich_canvas_is_one_edit_and_rejects_mixed_batches() {
    let temporary = tempfile::tempdir().unwrap();
    let body = "可以插入图片的正文";
    let source = temporary.path().join("note.md");
    let picture = temporary.path().join("Photo.png");
    let foreign = temporary.path().join("other.txt");
    fs::write(&source, body).unwrap();
    fs::write(&foreign, "not an image").unwrap();
    fs::write(&picture, test_image_png()).unwrap();
    let mut harness = open_fixture(vec![source]);
    harness.app.drops.image_staging = Some(temporary.path().join("drafts"));
    harness.wait_until(|app| app.active_tab().and_then(Tab::ready).is_some());
    harness.frame();
    harness.frame();
    let point = pointer_target(&harness, "正文段落");
    drop_files(&mut harness, point, vec![picture.clone(), foreign]);
    assert_eq!(harness.app.tabs.len(), 1);
    assert!(!harness.app.active_tab().unwrap().dirty());
    drop_files(&mut harness, point, vec![picture.clone()]);
    harness.wait_until(|app| {
        app.active_tab()
            .and_then(Tab::ready)
            .is_some_and(|loaded| loaded.source.text().contains(".noteboard-assets"))
    });
    harness.shortcut('z');
    assert_eq!(
        harness
            .app
            .active_tab()
            .and_then(Tab::ready)
            .unwrap()
            .source
            .text(),
        body
    );
    let frame = harness.app.panes.body_rects[&0];
    drop_files(&mut harness, (frame.right() - 5., center(frame).1), vec![picture]);
    assert!(harness.app.panes.split());
    assert_eq!(harness.app.active_tab().unwrap().title, "Photo.png");
}

fn rich_blocks(harness: &Harness) -> Vec<serde_json::Value> {
    let loaded = harness.app.active_tab().and_then(Tab::ready).unwrap();
    let note = loaded.note.as_ref().unwrap();
    note.document.block_slice().iter().filter_map(|block| block.node.clone()).collect()
}

fn label_bounds(harness: &Harness, label: &str) -> Vec<cpui::Rect> {
    harness
        .context
        .accessibility()
        .nodes
        .iter()
        .filter(|(_, node)| node.label() == Some(label))
        .filter_map(|(_, node)| node.bounds())
        .map(|b| cpui::Rect::new(b.x0 as f32, b.y0 as f32, b.width() as f32, b.height() as f32))
        .collect()
}

fn wait_for_photo(h: &mut Harness, label: &str) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while !h.context.accessibility().nodes.iter().any(|(_, node)| {
        node.label() == Some(label) && node.role() == cpui::accesskit::Role::Button
    }) {
        assert!(Instant::now() < deadline, "{label} did not finish loading");
        h.frame();
        thread::sleep(Duration::from_millis(3));
    }
}

fn drag_photo(h: &mut Harness, label: &str, to: (f32, f32)) {
    let from = pointer_target(h, label);
    h.context.input.pointer = Some(from);
    h.frame();
    h.context.input.pressed = true;
    h.context.input.down = true;
    h.frame();
    // Start vertically so a carousel treats this as a drag, not a page turn.
    h.context.input.pointer = Some((from.0, from.1 + 12.));
    h.frame();
    h.context.input.pointer = Some(to);
    assert_eq!(h.frame().cursor, CursorIcon::Move);
    h.context.input.down = false;
    h.context.input.released = true;
    h.frame();
    settle(h);
}

fn staged(node: &serde_json::Value) -> bool {
    node["attrs"]["src"].as_str().is_some_and(|src| src.contains(".noteboard-assets"))
}

/// A note with an opening paragraph, a 2-cell grid whose second cell is
/// empty, a standalone image and a closing paragraph.
fn media_note(folder: &std::path::Path) -> (std::path::PathBuf, String) {
    use serde_json::json;
    fs::write(folder.join("cover.png"), test_image_png()).unwrap();
    let photo = json!({"type":"image","attrs":{"src":"cover.png","alt":"封面"}});
    let grid = json!({"type":"imageCollection","attrs":{"layout":"grid","columns":2},"content":[
        {"type":"imageSlot","content":[photo]}, {"type":"imageSlot"}]});
    let single = json!({"type":"image","attrs":{"src":"cover.png","alt":"单图","width":"50%"}});
    let body = format!(
        "开头段落\n\n{}\n\n{}\n\n结尾段落\n",
        noteboard_document::authored_block(&grid),
        noteboard_document::authored_block(&single),
    );
    let path = folder.join("note.md");
    fs::write(&path, &body).unwrap();
    (path, body)
}

fn settle(harness: &mut Harness) {
    harness.wait_until(|app| app.active_tab().and_then(Tab::ready).is_some());
    for _ in 0..6 {
        harness.frame();
    }
}

#[test]
fn clipboard_images_use_the_placement_worker_and_undo_as_one_edit() {
    use crate::image_sources::image_items;
    use noteboard_document::{Arrange, PlaceTarget, SemanticAnchor};

    // An offscreen frame reads its own clipboard write without opening the system clipboard.
    struct Paste(Desktop, Option<cpui::ClipboardImage>);
    impl cpui::App for Paste {
        fn ui(&mut self, ui: &mut cpui::Ui<'_>) {
            let Some(image) = self.1.take() else { return };
            ui.copy_image(image);
            let items = image_items(&ui.clipboard_data().unwrap());
            let id = self.0.active_tab().unwrap().id;
            let target = PlaceTarget::Boundary {
                at: SemanticAnchor { block_index: 0, path: vec![], byte_in_value: 0 },
                after: false,
                arrange: Arrange::Separate,
            };
            self.0.place_items(id, items, target, false, ui);
        }
    }

    let temporary = tempfile::tempdir().unwrap();
    let (note, body) = media_note(temporary.path());
    let mut harness = open_fixture(vec![note]);
    harness.app.drops.image_staging = Some(temporary.path().join("drafts"));
    settle(&mut harness);
    let image = cpui::ClipboardImage::from_png(test_image_png()).unwrap();
    let mut paste = Paste(harness.app, Some(image));
    harness.context.frame(&mut harness.target, &mut paste);
    harness.app = paste.0;
    harness.wait_until(|app| {
        app.active_tab().and_then(Tab::ready)
            .is_some_and(|loaded| loaded.source.text().contains(".noteboard-assets"))
    });
    assert!(staged(&rich_blocks(&harness)[0]));
    harness.shortcut('z');
    let loaded = harness.app.active_tab().and_then(Tab::ready).unwrap();
    assert_eq!(loaded.source.text(), body);
}

fn paste_fixture(folder: &std::path::Path) -> (Harness, String) {
    let (note, body) = media_note(folder);
    let mut h = open_fixture(vec![note]);
    h.app.drops.image_staging = Some(folder.join("drafts"));
    settle(&mut h);
    focus_opening(&mut h);
    (h, body)
}

fn focus_opening(h: &mut Harness) {
    let p = label_bounds(h, "正文段落")[0];
    h.click(p.x + 2., p.y + p.h * 0.5);
    h.key(Key::End);
}

fn single_photo(h: &Harness) -> (f32, f32) {
    let r = label_bounds(h, "单图")[0];
    (r.x + r.w * 0.5, r.y + 72.)
}

fn note_source(h: &Harness) -> String {
    h.app.active_tab().and_then(Tab::ready).unwrap().source.text()
}

fn wait_for_image(h: &mut Harness) {
    h.wait_until(|app| app.active_tab().and_then(Tab::ready)
        .is_some_and(|tab| tab.source.text().contains(".noteboard-assets")));
}

// Drive the real Ctrl+V path. The rich-text fallback also needs an in-memory
// equivalent of the host clipboard's decoded selection for this one frame.
fn paste_at(mut h: Harness, point: (f32, f32), text: Option<&'static str>, confirm: bool) -> Harness {
    struct Paste {
        app: Desktop,
        clipboard: Option<cpui::TransferData>,
        dialog: bool,
    }

    impl cpui::App for Paste {
        fn ui(&mut self, ui: &mut cpui::Ui<'_>) {
            if let Some(data) = self.clipboard.take() {
                if let Some(image) = data.image {
                    ui.copy_image(image);
                } else {
                    ui.copy_text(data.text.unwrap());
                }
                let data = ui.clipboard_data().unwrap();
                let nodes = data.image.map(|image| {
                    let root = self.app.drops.image_staging.as_ref().unwrap();
                    let src = noteboard_workspace::image_assets::stage_bytes(root, "png", image.png()).unwrap();
                    vec![serde_json::json!({"type":"image", "attrs":{"src":src,"alt":"图片"}})]
                });
                crate::rich::OFFSCREEN_PASTE.set(Some(noteboard_clipboard::DecodedPaste {
                    plain: data.text.unwrap_or_default(),
                    structured: nodes.is_some(),
                    nodes,
                }));
            }
            self.app.ui(ui);
            self.dialog = ui.is_dialog_open("noteboard-place-confirm");
        }
    }

    h.context.input.pointer = Some(point);
    h.frame();
    h.context.input.text = text.unwrap_or_default().to_owned();
    h.context.input.push_shortcut(Shortcut::command('v'));
    let mut paste = Paste {
        app: h.app,
        clipboard: Some(cpui::TransferData {
            text: text.map(str::to_owned),
            image: text.is_none().then(|| cpui::ClipboardImage::from_png(test_image_png()).unwrap()),
            ..Default::default()
        }),
        dialog: false,
    };
    h.context.frame(&mut h.target, &mut paste);
    let intercepted = crate::rich::OFFSCREEN_PASTE.take().is_some();
    if confirm {
        assert!(intercepted, "the caret handled a paste over the photo");
        let deadline = Instant::now() + Duration::from_secs(5);
        while !paste.dialog {
            assert!(Instant::now() < deadline, "confirmation did not open: {:?}", paste.app.status);
            h.context.frame(&mut h.target, &mut paste);
            thread::sleep(Duration::from_millis(3));
        }
    }
    assert_eq!(paste.dialog, confirm);
    h.app = paste.app;
    h.frame();
    h
}

#[test]
fn hover_paste_fills_an_empty_cell_once_without_confirming() {
    let tmp = tempfile::tempdir().unwrap();
    let (h, body) = paste_fixture(tmp.path());
    let point = pointer_target(&h, "添加图片");
    let mut h = paste_at(h, point, None, false);
    wait_for_image(&mut h);
    let blocks = rich_blocks(&h);
    assert_eq!(blocks.len(), 4);
    assert!(staged(&blocks[1]["content"][1]["content"][0]));
    assert_eq!(blocks[0]["content"][0]["text"], "开头段落");
    h.shortcut('z');
    assert_eq!(note_source(&h), body);
}

#[test]
fn hover_paste_confirms_replacement_and_escape_keeps_the_original() {
    for key in [Key::Escape, Key::Enter] {
        let tmp = tempfile::tempdir().unwrap();
        let (h, body) = paste_fixture(tmp.path());
        let photo = single_photo(&h);
        let mut h = paste_at(h, photo, None, true);
        assert_eq!(note_source(&h), body);
        assert!(!label_bounds(&h, "以后不再询问").is_empty());
        h.key(key);
        assert!(label_bounds(&h, "以后不再询问").is_empty());
        if key == Key::Enter {
            let blocks = rich_blocks(&h);
            assert_eq!(blocks.len(), 4);
            assert!(staged(&blocks[2]));
            assert_eq!(blocks[2]["attrs"]["width"], "50%");
            h.shortcut('z');
        }
        assert_eq!(note_source(&h), body);
        assert!(!h.app.active_tab().unwrap().dirty());
    }
}

#[test]
fn text_over_a_photo_and_images_over_whitespace_paste_at_the_caret() {
    let tmp = tempfile::tempdir().unwrap();
    let (h, body) = paste_fixture(tmp.path());
    let photo = single_photo(&h);
    let mut h = paste_at(h, photo, Some("文字"), false);
    assert_eq!(note_source(&h), body.replacen("开头段落", "开头段落文字", 1));
    h.shortcut('z');
    assert_eq!(note_source(&h), body);
    settle(&mut h);
    focus_opening(&mut h);
    let first = label_bounds(&h, "正文段落")[0];
    let mut h = paste_at(h, (first.x - 20., first.y + 5.), None, false);
    let blocks = rich_blocks(&h);
    assert_eq!(blocks[0]["content"][0]["text"], "开头段落");
    assert!(staged(&blocks[1]), "{blocks:?}");
    assert_eq!(blocks[blocks.len() - 3]["type"], "imageCollection");
    assert_eq!(blocks[blocks.len() - 2]["attrs"]["alt"], "单图");
    h.shortcut('z');
    assert_eq!(note_source(&h), body);
}

#[test]
fn hover_paste_confirmation_uses_the_source_revision_after_batched_edits() {
    let tmp = tempfile::tempdir().unwrap();
    let (mut h, _) = paste_fixture(tmp.path());
    let id = h.app.active_tab().unwrap().id;
    let loaded = h.app.tab_mut(id).unwrap().ready_mut().unwrap();
    loaded.source.replace(0..0, "a");
    loaded.source.replace(0..0, "b");
    settle(&mut h);
    focus_opening(&mut h);
    let body = note_source(&h);
    let photo = single_photo(&h);
    let mut h = paste_at(h, photo, None, true);
    h.key(Key::Enter);
    assert!(staged(&rich_blocks(&h)[2]));
    h.shortcut('z');
    assert_eq!(note_source(&h), body);
}

#[test]
fn confirming_with_dont_ask_again_emits_the_choice_without_saving_settings() {
    let tmp = tempfile::tempdir().unwrap();
    let (h, _) = paste_fixture(tmp.path());
    let point = single_photo(&h);
    let mut h = paste_at(h, point, None, true);
    h.click_label("以后不再询问");
    assert!(!h.app.drops.stop_asking_requested);
    h.key(Key::Enter);
    assert!(staged(&rich_blocks(&h)[2]), "Enter must accept the card even with checkbox focus");
    assert!(h.app.drops.stop_asking_requested, "Enter must keep the checkbox choice");
}

#[test]
fn an_external_drop_keeps_the_held_edge_and_the_announced_image_count() {
    for (count, actual, edge) in [(1, 1, true), (2, 1, false), (1, 2, false)] {
        let tmp = tempfile::tempdir().unwrap();
        let (mut h, body) = paste_fixture(tmp.path());
        let bounds = label_bounds(&h, "单图")[0];
        let (mut x, y) = single_photo(&h);
        if edge {
            // Move four pixels past the nominal band, still inside hysteresis.
            h.app.drops.image_hover = Some(((bounds.x + 3., y), count));
            h.frame();
            x = bounds.x + (bounds.w * 0.2).clamp(16., 72.) + 4.;
        }
        h.app.drops.image_hover = Some(((x, y), count));
        h.frame();
        h.app.drops.image_hover = None;
        // Virtual names and readable images can disagree in either direction.
        let picture = tmp.path().join("incoming.png");
        fs::write(&picture, test_image_png()).unwrap();
        drop_files(&mut h, (x, y), vec![picture; actual]);
        wait_for_image(&mut h);
        let blocks = rich_blocks(&h);
        let pair = &blocks[2];
        assert_eq!(pair["type"], "imageCollection", "hover count {count}: {pair}");
        let original = usize::from(edge);
        let cells = pair["content"].as_array().unwrap();
        assert_eq!(cells.len(), actual + 1);
        assert_eq!(cells[original]["content"][0]["attrs"]["alt"], "单图");
        assert_eq!(cells.iter().filter(|cell| staged(&cell["content"][0])).count(), actual);
        h.shortcut('z');
        assert_eq!(note_source(&h), body);
    }
}

#[test]
fn leaving_an_invalid_hover_restores_hover_paste() {
    // The shell editor rectangle includes a docked outline outside the note
    // viewport. Simulate that extra area without changing navigation settings.
    struct Miss(Desktop);
    impl cpui::App for Miss {
        fn ui(&mut self, ui: &mut cpui::Ui<'_>) {
            let id = self.0.active_tab().unwrap().id;
            self.0.route_file_drops(ui, crate::app::file_drop::Layout {
                note: Some((id, cpui::Rect::new(0., 0., 1500., 800.))),
                ..Default::default()
            });
        }
    }
    let tmp = tempfile::tempdir().unwrap();
    let (mut h, _) = paste_fixture(tmp.path());
    let mut miss = Miss(h.app);
    miss.0.drops.image_hover = Some(((1300., 240.), 1));
    h.context.frame(&mut h.target, &mut miss);
    h.app = miss.0;
    h.app.drops.image_hover = None;
    settle(&mut h);
    focus_opening(&mut h);
    let point = pointer_target(&h, "添加图片");
    let mut h = paste_at(h, point, None, false);
    wait_for_image(&mut h);
    assert!(staged(&rich_blocks(&h)[1]["content"][1]["content"][0]));
}

#[cfg(windows)]
#[test]
fn escape_during_a_drag_suppresses_only_the_release_click() {
    let tmp = tempfile::tempdir().unwrap();
    let (mut h, body) = paste_fixture(tmp.path());
    wait_for_photo(&mut h, "单图");
    let viewing = |h: &Harness| h.app.active_tab().and_then(Tab::ready).unwrap()
        .note.as_ref().unwrap().view.viewing_editable_photo();
    let from = single_photo(&h);
    h.context.input.pointer = Some(from);
    h.context.input.pressed = true;
    h.context.input.down = true;
    h.frame();
    h.context.input.pointer = Some(pointer_target(&h, "添加图片"));
    assert_eq!(h.frame().cursor, CursorIcon::Move);
    h.key(Key::Escape);
    h.context.input.pointer = Some(from);
    h.context.input.down = false;
    h.context.input.released = true;
    h.frame();
    assert!(!viewing(&h));
    assert_eq!(note_source(&h), body);
    h.click(from.0, from.1);
    assert!(viewing(&h), "an ordinary click should still open the viewer");
}

#[test]
fn a_source_edit_invalidates_an_open_confirmation_even_on_enter() {
    let tmp = tempfile::tempdir().unwrap();
    let (h, body) = paste_fixture(tmp.path());
    let photo = single_photo(&h);
    let mut h = paste_at(h, photo, None, true);
    let id = h.app.active_tab().unwrap().id;
    h.app.tab_mut(id).unwrap().ready_mut().unwrap().source.replace(0..0, "编辑");
    h.key(Key::Enter);
    assert_eq!(note_source(&h), format!("编辑{body}"));
    assert!(label_bounds(&h, "以后不再询问").is_empty());
}

#[test]
fn a_sidebar_image_batch_over_the_limit_is_refused_before_staging() {
    let tmp = tempfile::tempdir().unwrap();
    let (mut h, body) = paste_fixture(tmp.path());
    let paths = (0..=crate::image_sources::MAX_ITEMS)
        .map(|i| tmp.path().join(format!("{i}.png"))).collect();
    h.app.drops.start_move(tmp.path(), paths, (0., 0.));
    h.context.input.down = true;
    h.context.input.pointer = Some(pointer_target(&h, "添加图片"));
    assert_eq!(h.frame().cursor, CursorIcon::NotAllowed);
    h.context.input.down = false;
    h.context.input.released = true;
    h.frame();
    assert!(h.app.status.as_ref().is_some_and(|(message, _)| message.contains("256")));
    assert_eq!(note_source(&h), body);
    assert!(!tmp.path().join("drafts").exists());
}

#[test]
fn dropped_images_fill_a_cell_pair_up_beside_a_photo_and_group_between_blocks() {
    let temporary = tempfile::tempdir().unwrap();
    let (note, body) = media_note(temporary.path());
    let picture = temporary.path().join("新图.png");
    fs::write(&picture, test_image_png()).unwrap();
    let mut harness = open_fixture(vec![note]);
    harness.app.drops.image_staging = Some(temporary.path().join("drafts"));
    settle(&mut harness);
    let source = |harness: &Harness| harness.app.active_tab().and_then(Tab::ready).unwrap().source.text().to_owned();

    // An empty cell takes the image; the rest of the grid stays put.
    let cell = pointer_target(&harness, "添加图片");
    drop_files(&mut harness, cell, vec![picture.clone()]);
    harness.wait_until(|app| app.active_tab().and_then(Tab::ready).is_some_and(|l| l.source.text().contains(".noteboard-assets")));
    let grid = rich_blocks(&harness)[1].clone();
    assert_eq!(grid["type"], "imageCollection");
    assert_eq!(grid["content"][0]["content"][0]["attrs"]["src"], "cover.png");
    assert!(staged(&grid["content"][1]["content"][0]), "{grid}");
    harness.shortcut('z');
    assert_eq!(source(&harness), body);
    settle(&mut harness);

    // The right edge of a standalone image pairs the new one beside it.
    let photo = label_bounds(&harness, "单图")[0];
    // The photo runs past the window bottom; aim near its top, still on the right edge.
    drop_files(&mut harness, (photo.right() - 4., photo.y + 40.), vec![picture.clone()]);
    harness.wait_until(|app| app.active_tab().and_then(Tab::ready).is_some_and(|l| l.source.text().contains(".noteboard-assets")));
    let pair = rich_blocks(&harness)[2].clone();
    assert_eq!(pair["type"], "imageCollection", "{pair}");
    assert_eq!(pair["attrs"]["columns"], 2);
    assert_eq!(pair["attrs"]["width"], "50%");
    assert_eq!(pair["content"][0]["content"][0]["attrs"]["src"], "cover.png");
    assert!(staged(&pair["content"][1]["content"][0]), "{pair}");
    settle(&mut harness);
    let placed = label_bounds(&harness, "新图")[0];
    assert!(placed.y > 0. && placed.bottom() <= 790., "{placed:?}");
    harness.shortcut('z');
    assert_eq!(source(&harness), body);
    // Revealing the pair can move the opening paragraph above the viewport.
    harness.context.input.scroll = -1000.;
    settle(&mut harness);

    // Two images above the opening paragraph become one grid.
    let opening = label_bounds(&harness, "正文段落")[0];
    drop_files(&mut harness, (opening.x + 20., opening.y + 2.), vec![picture.clone(), picture]);
    harness.wait_until(|app| app.active_tab().and_then(Tab::ready).is_some_and(|l| l.source.text().contains(".noteboard-assets")));
    let blocks = rich_blocks(&harness);
    let group = &blocks[0];
    assert_eq!(blocks.len(), 5, "{blocks:?}");
    assert_eq!(group["type"], "imageCollection", "{group}");
    assert_eq!(group["attrs"]["layout"], "grid");
    assert!(staged(&group["content"][0]["content"][0]) && staged(&group["content"][1]["content"][0]));
    harness.shortcut('z');
    assert_eq!(source(&harness), body);
}

#[test]
fn placement_options_rearrange_staged_images_as_one_undoable_edit() {
    let temporary = tempfile::tempdir().unwrap();
    let (note, body) = media_note(temporary.path());
    let picture = temporary.path().join("新图.png");
    fs::write(&picture, test_image_png()).unwrap();
    let mut harness = open_fixture(vec![note]);
    harness.app.drops.image_staging = Some(temporary.path().join("drafts"));
    let text = |h: &Harness| h.app.active_tab().and_then(Tab::ready).unwrap().source.text();

    for switches in [1, 2] {
        settle(&mut harness);
        let opening = label_bounds(&harness, "正文段落")[0];
        let point = (opening.x + 20., opening.y + 2.);
        drop_files(&mut harness, point, vec![picture.clone(), picture.clone()]);
        harness.context.input.pointer = Some((900., 630.));
        harness.wait_until(|app| app.active_tab().and_then(Tab::ready)
            .is_some_and(|l| l.source.text().contains(".noteboard-assets")));
        settle(&mut harness);
        assert_eq!(rich_blocks(&harness)[0]["attrs"]["layout"], "grid");
        let button = label_bounds(&harness, "放置选项")[0];
        assert!((button.x - point.0).abs() < 30. && (button.y - point.1).abs() < 30.);
        harness.click_label("放置选项");
        harness.click_label("逐张");
        settle(&mut harness);
        let blocks = rich_blocks(&harness);
        assert!(staged(&blocks[0]) && staged(&blocks[1]), "{blocks:?}");
        if switches == 2 {
            harness.click_label("放置选项");
            harness.click_label("轮播");
            settle(&mut harness);
            let group = &rich_blocks(&harness)[0];
            assert_eq!(group["attrs"]["layout"], "carousel");
            assert!(staged(&group["content"][0]["content"][0]) && staged(&group["content"][1]["content"][0]));
        }
        let result = text(&harness);
        if switches == 1 {
            harness.context.input.pointer = Some((760., 370.));
            harness.context.input.scroll = 900.;
            settle(&mut harness);
            assert!(label_bounds(&harness, "放置选项").is_empty());
            harness.context.input.scroll = -900.;
            settle(&mut harness);
            assert!(label_bounds(&harness, "放置选项").is_empty());
        }
        harness.shortcut('z');
        assert_eq!(text(&harness), body);
        assert!(label_bounds(&harness, "放置选项").is_empty());
        harness.shortcut('y');
        assert_eq!(text(&harness), result);
        harness.shortcut('z');
    }
}

#[test]
fn placement_options_turn_a_swap_into_a_replacement_and_back() {
    use serde_json::json;
    let temporary = tempfile::tempdir().unwrap();
    let note = temporary.path().join("note.md");
    let slot = |name: &str| {
        let src = format!("{name}.png");
        fs::write(temporary.path().join(&src), test_image_png()).unwrap();
        json!({"type":"imageSlot","content":[{"type":"image","attrs":{"src":src,"alt":name}}]})
    };
    let grid = json!({"type":"imageCollection","attrs":{"layout":"grid","columns":2},
        "content":[slot("甲图"), slot("乙图")]});
    let body = format!("{}\n\n结尾段落\n", noteboard_document::authored_block(&grid));
    fs::write(&note, &body).unwrap();
    let mut harness = open_fixture(vec![note]);
    let first = |h: &Harness| rich_blocks(h)[0]["content"][0]["content"][0]["attrs"]["src"].clone();
    let second = |h: &Harness| rich_blocks(h)[0]["content"][1]["content"][0]["attrs"]["src"].clone();
    for swap_back in [false, true] {
        settle(&mut harness);
        let to = pointer_target(&harness, "乙图");
        drag_photo(&mut harness, "甲图", to);
        assert_eq!(first(&harness), "乙图.png");
        assert_eq!(second(&harness), "甲图.png");
        harness.click_label("放置选项");
        harness.click_label("替换");
        settle(&mut harness);
        assert!(first(&harness).is_null());
        assert_eq!(second(&harness), "甲图.png");
        if swap_back {
            harness.click_label("放置选项");
            harness.click_label("互换");
            settle(&mut harness);
            assert_eq!(first(&harness), "乙图.png");
            harness.key(Key::Escape);
            assert!(label_bounds(&harness, "放置选项").is_empty());
        } else {
            harness.click_label("放置选项");
            harness.click(300., 105.);
            assert!(label_bounds(&harness, "放置选项").is_empty());
        }
        harness.shortcut('z');
        assert_eq!(harness.app.active_tab().and_then(Tab::ready).unwrap().source.text(), body);
    }
}

#[test]
fn pasting_near_the_bottom_reveals_the_image_and_keeps_typing_after_it() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("note.md");
    let text = "正文内容\n\n".repeat(60);
    fs::write(&path, &text).unwrap();
    let mut h = open_fixture(vec![path]);
    h.app.drops.image_staging = Some(tmp.path().join("drafts"));
    settle(&mut h);
    let p = label_bounds(&h, "正文段落").into_iter()
        .find(|r| r.y > 620. && r.bottom() < 740.).unwrap();
    let point = (p.x + 16., p.y + p.h / 2.);
    h.click(point.0, point.1);
    h.key(Key::End);
    let mut h = paste_at(h, point, None, false);
    wait_for_photo(&mut h, "图片");
    settle(&mut h);
    let image = label_bounds(&h, "图片").into_iter().max_by(|a, b| a.h.total_cmp(&b.h)).unwrap();
    let area = h.app.active_tab().unwrap().ready().unwrap().note.as_ref().unwrap().view.reading_viewport();
    assert!(image.y >= area.y - 1. && image.y <= area.y + 9., "image: {image:?}, area: {area:?}");
    h.context.input.text.push_str("继续");
    settle(&mut h);
    let pasted = note_source(&h);
    assert!(pasted.find("继续").unwrap() > pasted.find(".noteboard-assets").unwrap());
    h.shortcut('z');
    h.shortcut('z');
    assert_eq!(note_source(&h), text);
}

#[test]
fn moving_a_photo_between_paragraphs_reveals_the_whole_photo() {
    let tmp = tempfile::tempdir().unwrap();
    fs::write(tmp.path().join("photo.png"), test_image_png()).unwrap();
    let image = noteboard_document::authored_block(&serde_json::json!({
        "type":"image","attrs":{"src":"photo.png","alt":"插图","width":"50%"}
    }));
    let file = tmp.path().join("note.md");
    fs::write(&file, format!("{}{image}\n\n上段\n\n下段\n\n{}", "前文\n\n".repeat(24), "后文\n\n".repeat(24))).unwrap();
    let mut h = open_fixture(vec![file]);
    settle(&mut h);
    h.context.input.pointer = Some((720., 400.));
    h.context.input.scroll = 1000.;
    settle(&mut h);
    wait_for_photo(&mut h, "插图");
    settle(&mut h);
    let gap = |h: &Harness| {
        let bottom = label_bounds(h, "插图")[0].bottom();
        let mut below = label_bounds(h, "正文段落").into_iter().filter(|r| r.y >= bottom);
        (below.next().unwrap().bottom() + below.next().unwrap().y) / 2.
    };
    h.context.input.scroll = gap(&h) - 680.;
    settle(&mut h);
    let to = (720., gap(&h));
    drag_photo(&mut h, "插图", to);
    let moved = label_bounds(&h, "插图")[0];
    assert!(note_source(&h).contains(&format!("上段\n\n{image}\n\n下段")));
    assert!(moved.y >= 100. && (to.1..=760.).contains(&moved.bottom()), "{moved:?}");
}

#[test]
fn moving_a_tall_photo_into_a_grid_keeps_the_receiving_row_in_place() {
    use noteboard_document::authored_block;
    use serde_json::json;
    let tmp = tempfile::tempdir().unwrap();
    fs::write(tmp.path().join("photo.png"), test_image_png()).unwrap();
    let photo = json!({"type":"image","attrs":{"src":"photo.png","alt":"原图","width":"45%"}});
    let grid = json!({"type":"imageCollection","attrs":{"layout":"grid","columns":2,"width":"50%"},
        "content":[{"type":"imageSlot","content":[{"type":"image","attrs":{"src":"photo.png","alt":"邻图"}}]},
            {"type":"imageSlot"}]});
    // Removing the source changes the layout inside the same outer block.
    let group = authored_block(&json!({"type":"blockquote","content":[photo,grid]}));
    let file = tmp.path().join("note.md");
    fs::write(&file, format!("{}{group}\n\n{}", "前文\n\n".repeat(24), "后文\n\n".repeat(24))).unwrap();
    let mut h = open_fixture(vec![file]);
    settle(&mut h);
    h.context.input.pointer = Some((720., 400.));
    h.context.input.scroll = 1000.;
    settle(&mut h);
    wait_for_photo(&mut h, "原图");
    settle(&mut h);
    h.context.input.scroll = label_bounds(&h, "邻图")[0].y - 480.;
    settle(&mut h);
    let before = label_bounds(&h, "邻图")[0];
    let to = pointer_target(&h, "添加图片");
    drag_photo(&mut h, "原图", to);
    let after = label_bounds(&h, "原图")[0];
    assert!(after.x > before.right(), "the photo should occupy the second cell");
    assert!((before.y - after.y).abs() < 2., "row moved from {} to {}", before.y, after.y);
}

#[test]
fn dragging_a_carousel_photo_into_a_new_grid_row_keeps_the_photo_in_view() {
    use serde_json::json;

    let temporary = tempfile::tempdir().unwrap();
    let note = temporary.path().join("note.md");
    fs::write(temporary.path().join("photo.png"), test_image_png()).unwrap();
    let slot = |label| {
        json!({"type":"imageSlot","content":[{"type":"image","attrs":{"src":"photo.png","alt":label}}]})
    };
    let carousel = json!({"type":"imageCollection","attrs":{"layout":"carousel","width":"50%"},
        "content":[slot("待移动图片"), slot("轮播第二张")]});
    let grid = json!({"type":"imageCollection","attrs":{"layout":"grid","columns":2,"width":"50%"},
        "content":[slot("宫格第一张"), slot("宫格第二张")]});
    let body = format!(
        "开头段落\n\n{}{}\n\n{}\n\n{}",
        "前面的正文。\n\n".repeat(28),
        noteboard_document::authored_block(&carousel),
        noteboard_document::authored_block(&grid),
        "后面的正文。\n\n".repeat(28),
    );
    fs::write(&note, body).unwrap();
    let mut h = open_fixture(vec![note]);
    settle(&mut h);
    focus_opening(&mut h);

    h.context.input.pointer = Some((750., 400.));
    for _ in 0..8 {
        if label_bounds(&h, "宫格第一张").first().is_some_and(|r| r.y < 640.) {
            break;
        }
        h.context.input.scroll = 300.;
        settle(&mut h);
    }
    wait_for_photo(&mut h, "宫格第一张");
    h.context.input.pointer = Some(pointer_target(&h, "宫格第一张"));
    settle(&mut h);
    let footer = pointer_target(&h, "+ 加行");
    // Place near the bottom so the new row needs room to come into view.
    h.context.input.scroll = footer.1 - 730.;
    settle(&mut h);
    h.context.input.pointer = Some(pointer_target(&h, "宫格第一张"));
    settle(&mut h);
    let to = pointer_target(&h, "+ 加行");
    drag_photo(&mut h, "待移动图片", to);

    let blocks = rich_blocks(&h);
    let grid = blocks.iter().find(|block| block["attrs"]["layout"] == "grid").unwrap();
    assert_eq!(grid["content"][2]["content"][0]["attrs"]["alt"], "待移动图片");
    let moved = label_bounds(&h, "待移动图片")[0];
    assert!(moved.y > 100. && moved.bottom() <= 760., "{moved:?}");

    h.context.input.pointer = Some((750., 400.));
    h.context.input.scroll = -10_000.;
    settle(&mut h);
    assert!(label_bounds(&h, "待移动图片").is_empty());
}

#[test]
fn a_delayed_drop_keeps_the_readers_new_position_and_caret() {
    use crate::rich::{RichAction, handle_rich_action};
    use noteboard_document::{Arrange, PlaceSource, PlaceTarget, SemanticAnchor};
    let tmp = tempfile::tempdir().unwrap();
    let file = tmp.path().join("note.md");
    fs::write(&file, format!("{}末段", "开头\n\n".repeat(60))).unwrap();
    let mut h = open_fixture(vec![file]);
    settle(&mut h);
    let tab = h.app.active_tab().unwrap();
    let id = tab.id;
    let view = &tab.ready().unwrap().note.as_ref().unwrap().view;
    let target = PlaceTarget::Boundary {
        at: SemanticAnchor::block(0), after: false, arrange: Arrange::Separate,
    };
    let point = pointer_target(&h, "正文段落");
    let anchor = view.placement_anchor(point, point.1);

    // Hold the worker's result until after a scroll and a new text selection.
    h.context.input.pointer = Some((750., 400.));
    h.context.input.scroll = 10_000.;
    settle(&mut h);
    let last_paragraph = |h: &Harness| *label_bounds(h, "正文段落").last().unwrap();
    let end = last_paragraph(&h);
    h.click(end.x + 2., end.y + end.h * 0.5);
    h.key(Key::End);
    let image = serde_json::json!({"type":"image","attrs":{"src":"photo.png"}});
    handle_rich_action(h.app.tab_mut(id).unwrap().ready_mut().unwrap(), RichAction::Place {
        source: PlaceSource::New(vec![image]), target, anchor: Some(anchor),
    }).unwrap();
    settle(&mut h);
    assert!((last_paragraph(&h).y - end.y).abs() < 2.);
    h.context.input.text = "继续".into();
    settle(&mut h);
    assert!(note_source(&h).contains("末段继续"));
}

#[test]
fn appending_a_batch_at_the_end_shows_the_first_new_grid_row() {
    use serde_json::json;
    let tmp = tempfile::tempdir().unwrap();
    let note = tmp.path().join("note.md");
    let picture = tmp.path().join("批量.png");
    fs::write(&picture, test_image_png()).unwrap();
    let grid = json!({"type":"imageCollection","attrs":{"layout":"grid","columns":2,"width":"50%"},
        "content":[{"type":"imageSlot"}, {"type":"imageSlot"}]});
    fs::write(&note, format!("{}{}", "前文\n\n".repeat(28), noteboard_document::authored_block(&grid))).unwrap();
    let mut h = open_fixture(vec![note]);
    h.app.drops.image_staging = Some(tmp.path().join("drafts"));
    settle(&mut h);
    h.context.input.pointer = Some((750., 400.));
    h.context.input.scroll = 10_000.;
    settle(&mut h);
    h.context.input.pointer = Some(pointer_target(&h, "添加图片"));
    settle(&mut h);
    let footer = pointer_target(&h, "+ 加行");
    drop_files(&mut h, footer, vec![picture; 12]);
    wait_for_image(&mut h);
    wait_for_photo(&mut h, "批量");
    settle(&mut h);
    let first = label_bounds(&h, "批量")[0];
    assert!(first.y > 100. && first.bottom() <= 760., "{first:?}");
}

#[test]
fn dropping_a_file_on_the_carousel_footer_shows_the_new_page() {
    use serde_json::json;
    let tmp = tempfile::tempdir().unwrap();
    let note = tmp.path().join("note.md");
    let picture = tmp.path().join("新增页.png");
    fs::write(&picture, test_image_png()).unwrap();
    let carousel = json!({"type":"imageCollection","attrs":{"layout":"carousel"},
        "content":[{"type":"imageSlot"}, {"type":"imageSlot"}]});
    fs::write(&note, noteboard_document::authored_block(&carousel)).unwrap();
    let mut h = open_fixture(vec![note]);
    h.app.drops.image_staging = Some(tmp.path().join("drafts"));
    settle(&mut h);
    let footer = pointer_target(&h, "下一张图片");
    drop_files(&mut h, footer, vec![picture]);
    wait_for_image(&mut h);
    settle(&mut h);
    assert!(staged(&rich_blocks(&h)[0]["content"][2]["content"][0]));
    assert!(!label_bounds(&h, "新增页").is_empty());
}

#[test]
fn an_image_dragged_from_the_sidebar_is_copied_into_an_empty_cell() {
    let temporary = tempfile::tempdir().unwrap();
    let workspace = temporary.path().join("Workspace");
    fs::create_dir(&workspace).unwrap();
    let (note, body) = media_note(&workspace);
    fs::write(workspace.join("侧栏图.png"), test_image_png()).unwrap();
    let mut harness = open_fixture(vec![workspace.clone(), note]);
    harness.app.drops.image_staging = Some(temporary.path().join("drafts"));
    harness.wait_until(|app| app.tree.rows.iter().any(|row| row.path.ends_with("侧栏图.png")));
    settle(&mut harness);
    let from = pointer_target(&harness, "侧栏图.png");
    let cell = pointer_target(&harness, "添加图片");
    harness.context.input.pointer = Some(from);
    harness.context.input.pressed = true;
    harness.context.input.down = true;
    harness.frame();
    harness.context.input.pointer = Some((from.0 + 12., from.1));
    harness.frame();
    harness.context.input.pointer = Some(cell);
    assert_eq!(harness.frame().cursor, CursorIcon::Copy);
    harness.context.input.down = false;
    harness.context.input.released = true;
    harness.frame();
    harness.wait_until(|app| app.active_tab().and_then(Tab::ready).is_some_and(|l| l.source.text().contains(".noteboard-assets")));
    assert!(staged(&rich_blocks(&harness)[1]["content"][1]["content"][0]));
    assert!(label_bounds(&harness, "放置选项").is_empty());
    assert!(workspace.join("侧栏图.png").exists(), "the sidebar file is copied, not moved");
    harness.shortcut('z');
    let loaded = harness.app.active_tab().and_then(Tab::ready).unwrap();
    assert_eq!(loaded.source.text(), body);
}
