use std::path::PathBuf;

use super::{kdialog, paths, zenity};
use crate::file_dialog::FileDialog;

#[test]
fn zenity_arguments_follow_the_dialog() {
    let open = FileDialog::open_files()
        .title("选择")
        .directory("/home/a")
        .filter("图片", &["png", "jpg"]);
    assert_eq!(
        zenity(&open),
        [
            "--file-selection",
            "--multiple",
            "--separator=\n",
            "--title=选择",
            "--filename=/home/a/",
            "--file-filter=图片 | *.png *.jpg",
        ]
    );
    let save = FileDialog::save_file().directory("/tmp/").file_name("a.txt");
    assert_eq!(
        zenity(&save),
        [
            "--file-selection",
            "--save",
            "--confirm-overwrite",
            "--filename=/tmp/a.txt"
        ]
    );
    let named = FileDialog::save_file().file_name("a.txt");
    assert_eq!(
        zenity(&named).last().and_then(|a| a.to_str()),
        Some("--filename=a.txt")
    );
    assert_eq!(
        zenity(&FileDialog::open_folder()),
        ["--file-selection", "--directory"]
    );
}

#[test]
fn kdialog_arguments_follow_the_dialog() {
    let open = FileDialog::open_files()
        .filter("图片", &["png", "jpg"])
        .filter("文本", &["txt"]);
    assert_eq!(
        kdialog(&open),
        [
            "--multiple",
            "--separate-output",
            "--getopenfilename",
            ".",
            "*.png *.jpg|图片\n*.txt|文本",
        ]
    );
    let folder = FileDialog::open_folder().title("位置").directory("/srv");
    assert_eq!(
        kdialog(&folder),
        ["--title", "位置", "--getexistingdirectory", "/srv/"]
    );
    let save = FileDialog::save_file().file_name("a.txt");
    assert_eq!(kdialog(&save), ["--getsavefilename", "a.txt"]);
}

#[test]
fn output_lines_become_paths() {
    assert_eq!(
        paths(b"/a/b.txt\n/a/c d.txt\n\n"),
        [PathBuf::from("/a/b.txt"), PathBuf::from("/a/c d.txt")]
    );
    assert!(paths(b"").is_empty());
}

#[test]
fn a_leading_dash_is_not_taken_as_an_option() {
    let save = FileDialog::save_file().file_name("-draft.txt");
    assert_eq!(kdialog(&save), ["--getsavefilename", "./-draft.txt"]);
    let folder = FileDialog::open_folder().directory("-x");
    assert_eq!(kdialog(&folder), ["--getexistingdirectory", "./-x/"]);
    // zenity values follow `=`, so they never read as options.
    assert_eq!(
        zenity(&save).last().and_then(|a| a.to_str()),
        Some("--filename=-draft.txt")
    );
}

#[test]
fn file_names_that_are_not_utf8_keep_their_bytes() {
    use std::os::unix::ffi::OsStrExt;
    let name = std::ffi::OsStr::from_bytes(b"caf\xe9.txt");
    let output = [b"/home/a/".as_slice(), name.as_bytes(), b"\n"].concat();
    assert_eq!(paths(&output), [PathBuf::from("/home/a").join(name)]);
    let dir = std::ffi::OsStr::from_bytes(b"/srv/\xff");
    let folder = FileDialog::open_folder().directory(dir);
    let mut expected = dir.to_owned();
    expected.push("/");
    assert_eq!(kdialog(&folder).last(), Some(&expected));
}
