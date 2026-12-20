use noteboard_document::{Document, Format};
use std::path::PathBuf;

const SHOWCASE: &str = include_str!("../../../../src/features/welcome/showcase.nb");

#[test]
fn welcome_is_authorable_and_survives_editing_and_reopening() {
    let mut doc = Document::open(Format::NoteBoard, SHOWCASE);
    let source = doc.source().to_owned();
    if let Some(dir) = std::env::var_os("NOTEBOARD_TEST_SNAPSHOT_DIR") {
        std::fs::write(PathBuf::from(dir).join("welcome-source.txt"), &source).unwrap();
    }
    assert_eq!(doc.try_serialize().unwrap(), SHOWCASE);
    let reserved = source
        .lines()
        .filter(|l| l.starts_with("::: native") || l.starts_with("::: preserved"))
        .count();
    assert_eq!(
        reserved, 0,
        "reserved blocks in the complete welcome document"
    );
    assert!(!source.contains("<!-- noteboard-table"));
    assert!(source.contains("Ctrl+S") && source.contains("![夕阳下的群山与飞鸟]"));
    let blocks = doc.block_slice().len();
    let revised = source
        .replacen("暮色里的群山", "日落后的群山", 1)
        .replace("Ctrl+S", "Ctrl+Alt+S")
        .replacen("evening.png", "sunset.png", 1);
    doc.replace(0..source.len(), &revised).unwrap();
    let disk = doc.try_serialize().unwrap();
    let reopened = Document::open(Format::NoteBoard, &disk);
    assert_eq!(reopened.block_slice().len(), blocks);
    assert_eq!(reopened.source(), revised);
    assert!(
        disk.contains("日落后的群山") && disk.contains("Ctrl+Alt+S") && disk.contains("sunset.png")
    );
}
