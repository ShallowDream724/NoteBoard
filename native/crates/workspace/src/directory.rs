use std::cmp::Ordering;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

pub struct DirectoryEntry {
    pub path: PathBuf,
    pub name: String,
    pub is_dir: bool,
}

pub fn list_directory(path: &Path) -> io::Result<Vec<DirectoryEntry>> {
    list_directory_with_hidden(path, false)
}

pub fn list_directory_with_hidden(
    path: &Path,
    show_hidden: bool,
) -> io::Result<Vec<DirectoryEntry>> {
    let mut entries = Vec::new();
    for item in fs::read_dir(path)? {
        let item = item?;
        let name = item.file_name().to_string_lossy().into_owned();
        if !show_hidden && name.starts_with('.') {
            continue;
        }
        #[cfg(windows)]
        if !show_hidden {
            use std::os::windows::fs::MetadataExt;
            if item.metadata()?.file_attributes() & 2 != 0 {
                continue;
            }
        }
        entries.push(DirectoryEntry {
            is_dir: item.file_type()?.is_dir(),
            path: item.path(),
            name,
        });
    }
    entries.sort_by(|a, b| {
        b.is_dir
            .cmp(&a.is_dir)
            .then_with(|| natural_compare(&a.name, &b.name))
    });
    Ok(entries)
}

/// Compare arbitrarily long numeric runs without integer conversion or allocation.
pub fn natural_compare(a: &str, b: &str) -> Ordering {
    let (mut a, mut b) = (a.as_bytes(), b.as_bytes());
    while let (Some(&left), Some(&right)) = (a.first(), b.first()) {
        let order;
        if left.is_ascii_digit() && right.is_ascii_digit() {
            let (a_digits, tail_a) = number(a);
            let (b_digits, tail_b) = number(b);
            order = a_digits
                .len()
                .cmp(&b_digits.len())
                .then_with(|| a_digits.cmp(b_digits));
            (a, b) = (tail_a, tail_b);
        } else {
            order = left.to_ascii_lowercase().cmp(&right.to_ascii_lowercase());
            (a, b) = (&a[1..], &b[1..]);
        }
        if order != Ordering::Equal {
            return order;
        }
    }
    a.len().cmp(&b.len())
}

fn number(bytes: &[u8]) -> (&[u8], &[u8]) {
    let end = bytes
        .iter()
        .position(|b| !b.is_ascii_digit())
        .unwrap_or(bytes.len());
    let (digits, tail) = bytes.split_at(end);
    let significant = digits
        .iter()
        .position(|b| *b != b'0')
        .unwrap_or(digits.len());
    (&digits[significant..], tail)
}
