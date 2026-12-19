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
fn disk_paths_only_and_whole_image_batches_are_previewed_for_notes() {
    let mut layout = fixture();
    let note = (300.0, 160.0);
    let images = [PathBuf::from("Photo.PNG"), PathBuf::from("照片.jpg")];
    let mixed = [images[0].clone(), PathBuf::from("brief.txt")];
    assert!(matches!(
        layout.hover_destination(note, &images),
        Destination::Note(7)
    ));
    assert!(matches!(
        layout.hover_destination(note, &mixed),
        Destination::Unavailable
    ));
    assert!(matches!(
        layout.hover_destination((300.0, 25.0), &mixed),
        Destination::Open
    ));
    for point in [note, (300.0, 25.0), (50.0, 72.0)] {
        assert!(matches!(
            layout.hover_destination(point, &[]),
            Destination::Unavailable
        ));
        assert!(matches!(
            layout.hover_destination(point, &vec![images[0].clone(); MAX_PATHS + 1]),
            Destination::Unavailable
        ));
    }
    layout.blocked = true;
    assert!(matches!(
        layout.hover_destination(note, &images),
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
        let Destination::Folder { directory, .. } = layout.hover_destination(at, &paths) else {
            panic!("a folder or its child should target that folder");
        };
        assert_eq!(directory, Path::new("Workspace").join("归档"));
        drops.external_hover = Some(directory);
        assert!(drops.hover_path_hint().unwrap().0.starts_with("复制到 "));
    }
    assert!(matches!(
        layout.hover_destination((185.0, 72.0), &paths),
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
