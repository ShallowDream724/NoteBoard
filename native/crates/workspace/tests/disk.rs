use noteboard_workspace::{
    Encoding, TextFile, natural_compare, open_text, open_text_with_encoding,
};
use std::{cmp::Ordering, fs, io::ErrorKind};

#[test]
fn mixed_line_endings_and_utf8_bom_survive_localized_edit() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("文档.md");
    fs::write(&path, "\u{feff}# 标题\r\n\n正文\r末行").unwrap();
    let (mut file, text) = open_text(&path).unwrap();
    assert_eq!(file.encoding(), Encoding::Utf8Bom);
    file.save(&text.replace("正文", "内容")).unwrap();
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        "\u{feff}# 标题\r\n\n内容\r末行"
    );
}

#[test]
fn competing_editors_reject_even_same_length_replacement() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("new.txt");
    let mut first = TextFile::create_new(&path, "1111").unwrap();
    let (mut second, _) = open_text(&path).unwrap();
    first.save("2222").unwrap();
    assert_eq!(
        second.save("3333").unwrap_err().kind(),
        ErrorKind::AlreadyExists
    );
    assert_eq!(
        TextFile::create_new(&path, "4444").unwrap_err().kind(),
        ErrorKind::AlreadyExists
    );
    assert_eq!(fs::read(&path).unwrap(), b"2222");
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
}

#[test]
fn failed_encoding_conversion_keeps_disk_and_original_encoding() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("legacy.txt");
    fs::write(&path, [0xd6, 0xd0]).unwrap();
    let (mut file, text) = open_text_with_encoding(&path, Encoding::Gbk).unwrap();
    assert_eq!(text, "中");
    assert!(file.save("🙂").is_err());
    assert_eq!(file.encoding(), Encoding::Gbk);
    assert_eq!(fs::read(path).unwrap(), [0xd6, 0xd0]);
}

#[test]
fn long_numeric_file_names_keep_natural_order() {
    assert_eq!(natural_compare("1.md", "00001.md"), Ordering::Equal);
    assert_eq!(
        natural_compare("f9999999999999999999999", "F10000000000000000000000"),
        Ordering::Less
    );
}

#[test]
fn concurrent_writers_cannot_both_replace_the_same_revision() {
    use std::sync::{Arc, Barrier};
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("同时编辑.md");
    fs::write(&path, "初始版本").unwrap();
    let barrier = Arc::new(Barrier::new(2));
    let results = std::thread::scope(|threads| {
        let handles = ["甲", "乙"].map(|replacement| {
            let (mut file, _) = open_text(&path).unwrap();
            let ready = barrier.clone();
            threads.spawn(move || {
                ready.wait();
                file.save(replacement)
            })
        });
        handles.map(|h| h.join().unwrap().is_ok())
    });
    assert_eq!(results.iter().filter(|&&saved| saved).count(), 1);
    assert!(matches!(
        fs::read_to_string(path).unwrap().as_str(),
        "甲" | "乙"
    ));
}
