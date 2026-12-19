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
    let unexpected = tmp.path().join("不要打开.txt");
    fs::write(&unexpected, "other").unwrap();
    drop_files(&mut harness, (600.0, 300.0), vec![unexpected]);
    assert_eq!(harness.app.tabs.len(), 1);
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
    fs::write(&foreign, "drop this only on the title bar").unwrap();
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
    drop_files(&mut harness, point, vec![picture]);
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
    harness.shortcut('z');
    assert_eq!(source(&harness), body);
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
        let from = pointer_target(&harness, "甲图");
        let to = pointer_target(&harness, "乙图");
        harness.context.input.pointer = Some(from);
        harness.frame();
        harness.context.input.pressed = true;
        harness.context.input.down = true;
        harness.frame();
        harness.context.input.pointer = Some(to);
        harness.frame();
        harness.context.input.down = false;
        harness.context.input.released = true;
        harness.frame();
        settle(&mut harness);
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
