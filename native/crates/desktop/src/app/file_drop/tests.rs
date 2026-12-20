use super::*;

fn fixture() -> Layout {
    let root = PathBuf::from("Workspace");
    Layout {
        titlebar: Some(Rect::new(0.0, 0.0, 600.0, 36.0)),
        home: None,
        note: Some((7, Rect::new(200.0, 36.0, 400.0, 400.0))),
        explorer: Some(Explorer {
            rect: Rect::new(0.0, 36.0, 200.0, 400.0),
            rows: vec![
                Row {
                    path: root.join("归档"),
                    folder: true,
                    rect: Rect::new(0.0, 60.0, 180.0, 24.0),
                },
                Row {
                    path: root.join("归档/example.md"),
                    folder: false,
                    rect: Rect::new(0.0, 84.0, 180.0, 24.0),
                },
            ],
            root,
            scrollbar: Some(Rect::new(180.0, 60.0, 20.0, 376.0)),
        }),
        blocked: false,
    }
}

#[test]
fn notes_accept_image_offers_but_open_and_tree_targets_require_disk_paths() {
    let mut layout = fixture();
    let note = (300.0, 160.0);
    let images = [PathBuf::from("Photo.PNG"), PathBuf::from("照片.jpg")];
    let mixed = [images[0].clone(), PathBuf::from("brief.txt")];
    let hover = |at, paths: &[PathBuf], images| Layout::hover_destination(layout.destination(at), paths, images);
    assert!(matches!(
        hover(note, &images, 2),
        Destination::Note(7)
    ));
    assert!(matches!(
        hover(note, &mixed, 0),
        Destination::Unavailable
    ));
    assert!(matches!(
        hover((300.0, 25.0), &mixed, 0),
        Destination::Open
    ));
    assert!(matches!(
        hover(note, &[], 1),
        Destination::Note(7)
    ));
    assert!(matches!(
        hover(note, &[], 0),
        Destination::Unavailable
    ));
    for point in [(300.0, 25.0), (50.0, 72.0)] {
        assert!(matches!(
            hover(point, &[], 1),
            Destination::Unavailable
        ));
        assert!(matches!(
            hover(
                point,
                &vec![images[0].clone(); MAX_PATHS + 1],
                MAX_PATHS + 1
            ),
            Destination::Unavailable
        ));
    }
    layout.blocked = true;
    assert!(matches!(
        Layout::hover_destination(layout.destination(note), &images, 2),
        Destination::Unavailable
    ));
    assert!(matches!(
        layout.destination((50.0, 72.0)),
        Destination::Unavailable
    ));
}

#[test]
fn external_folder_feedback_and_edge_scrolling_follow_the_drop_pointer() {
    let layout = fixture();
    let paths = [PathBuf::from("导入.txt")];
    let mut drops = Drops::default();
    for at in [(50.0, 72.0), (50.0, 94.0)] {
        let Destination::Folder { directory, .. } = Layout::hover_destination(layout.destination(at), &paths, 0) else {
            panic!("a folder or its child should target that folder");
        };
        assert_eq!(directory, Path::new("Workspace").join("归档"));
        drops.external_hover = Some(directory);
        assert!(drops.hover_path_hint().unwrap().0.starts_with("复制到 "));
    }
    assert!(matches!(
        Layout::hover_destination(layout.destination((185.0, 72.0)), &paths, 0),
        Destination::Unavailable
    ));
    let tree = layout.explorer.as_ref().unwrap();
    let scroll = |drops: &Drops, at| {
        drops
            .hover_point(at, Some((550.0, 100.0)))
            .and_then(|p| tree.edge_scroll(p, 30.0, 800.0))
    };
    assert_eq!(scroll(&drops, Some((50.0, 65.0))), Some(23.0));
    assert_eq!(scroll(&drops, Some((50.0, 430.0))), Some(37.0));
    assert_eq!(tree.edge_scroll((50.0, 430.0), 420.0, 800.0), Some(424.0));
    assert_eq!(scroll(&drops, Some((50.0, 200.0))), None);
    assert_eq!(scroll(&drops, None), None);
    drops.external_hover = None;
    assert_eq!(scroll(&drops, Some((50.0, 430.0))), None);
    assert!(drops.hover_path_hint().is_none());
}

#[test]
fn staging_uses_the_content_type_and_rejects_a_web_page_with_an_svg_logo() {
    let temp = tempfile::tempdir().unwrap();
    let svg = b"<?xml version='1.0'?><!--icon--><svg xmlns='http://www.w3.org/2000/svg'/>";
    let items = vec![
        ImageItem::Bytes {
            name: "original.png".into(),
            bytes: svg.to_vec(),
        },
        ImageItem::Bytes {
            name: "wrong.svg".into(),
            bytes: cpui_render::png::encode(1, 1, &[1; 4]),
        },
    ];
    let nodes = read_images(items, temp.path()).unwrap();
    assert!(nodes[0]["attrs"]["src"].as_str().unwrap().ends_with(".svg"));
    assert_eq!(nodes[0]["attrs"]["alt"], "original");
    assert!(nodes[1]["attrs"]["src"].as_str().unwrap().ends_with(".png"));
    let page = ImageItem::Bytes {
        name: "logo.svg".into(),
        bytes: b"<html><svg/></html>".to_vec(),
    };
    assert!(
        read_images(vec![page], temp.path())
            .unwrap_err()
            .contains("不是可识别的图片")
    );
}

#[test]
fn one_budget_covers_all_images_before_any_file_is_staged() {
    let temp = tempfile::tempdir().unwrap();
    let item = ImageItem::Bytes {
        name: "a.svg".into(),
        bytes: b"<svg/>".to_vec(),
    };
    let other = ImageItem::Bytes {
        name: "b.png".into(),
        bytes: vec![0; crate::image_sources::MAX_IMAGE_BYTES - 5],
    };
    let error = read_images(vec![item, other], temp.path()).unwrap_err();
    assert!(error.contains("32 MiB"));
    assert!(!temp.path().join(".noteboard-assets").exists());
}
