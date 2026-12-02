//! File dialogs on Linux and other Unix desktops through `zenity` or `kdialog`, waited for on a
//! separate thread. KDE tries `kdialog` first. With neither installed there is no result.

use std::ffi::{OsStr, OsString};
use std::os::unix::ffi::OsStrExt;
use std::path::PathBuf;
use std::process::Command;

use crate::file_dialog::{FileDialog, FileDialogKind};
use crate::platform::Done;

#[cfg(test)]
mod tests;

pub(crate) fn show(dialog: FileDialog, done: Done) {
    std::thread::spawn(move || done(run(&dialog)));
}

/// Tries each program in turn. Cancel (exit code 1) ends; a missing or failing one is skipped.
fn run(dialog: &FileDialog) -> Option<Vec<PathBuf>> {
    let kde = std::env::var("XDG_CURRENT_DESKTOP").is_ok_and(|desktop| desktop.contains("KDE"));
    let mut programs = [("zenity", zenity(dialog)), ("kdialog", kdialog(dialog))];
    if kde {
        programs.reverse();
    }
    for (program, args) in programs {
        match Command::new(program).args(args).output() {
            Ok(output) if output.status.success() => return Some(paths(&output.stdout)),
            Ok(output) if output.status.code() == Some(1) => return None,
            _ => {}
        }
    }
    None
}

/// Start location: folders end with `/`; saving appends the file name. Raw bytes keep non-UTF-8
/// names intact.
fn start(dialog: &FileDialog) -> Option<OsString> {
    let mut start = dialog.directory.as_ref()?.as_os_str().to_owned();
    if !start.as_bytes().ends_with(b"/") {
        start.push("/");
    }
    if dialog.kind == FileDialogKind::SaveFile
        && let Some(name) = &dialog.file_name
    {
        start.push(name);
    }
    Some(start)
}

fn option(name: &str, value: impl AsRef<OsStr>) -> OsString {
    let mut arg = OsString::from(name);
    arg.push("=");
    arg.push(value);
    arg
}

/// Prefixes `./` to a path starting with `-`, which would read as an option.
fn positional(path: OsString) -> OsString {
    if path.as_bytes().starts_with(b"-") {
        let mut safe = OsString::from("./");
        safe.push(path);
        safe
    } else {
        path
    }
}

/// `--option=value` keeps values starting with `-` from reading as options.
fn zenity(dialog: &FileDialog) -> Vec<OsString> {
    let mut args: Vec<OsString> = vec!["--file-selection".into()];
    match dialog.kind {
        FileDialogKind::OpenFiles => args.extend(["--multiple".into(), "--separator=\n".into()]),
        FileDialogKind::OpenFolder => args.push("--directory".into()),
        FileDialogKind::SaveFile => args.extend(["--save".into(), "--confirm-overwrite".into()]),
        _ => {}
    }
    if let Some(title) = &dialog.title {
        args.push(option("--title", title));
    }
    match (start(dialog), &dialog.file_name) {
        (Some(start), _) => args.push(option("--filename", start)),
        (None, Some(name)) if dialog.kind == FileDialogKind::SaveFile => {
            args.push(option("--filename", name));
        }
        _ => {}
    }
    for filter in &dialog.filters {
        let patterns: Vec<String> = filter.extensions.iter().map(|e| format!("*.{e}")).collect();
        let value = format!("{} | {}", filter.name, patterns.join(" "));
        args.push(option("--file-filter", value));
    }
    args
}

fn kdialog(dialog: &FileDialog) -> Vec<OsString> {
    let mut args: Vec<OsString> = Vec::new();
    if let Some(title) = &dialog.title {
        args.extend(["--title".into(), title.into()]);
    }
    let command = match dialog.kind {
        FileDialogKind::OpenFiles => {
            args.extend(["--multiple".into(), "--separate-output".into()]);
            "--getopenfilename"
        }
        FileDialogKind::OpenFolder => "--getexistingdirectory",
        FileDialogKind::SaveFile => "--getsavefilename",
        _ => "--getopenfilename",
    };
    args.push(command.into());
    let fallback = match dialog.kind {
        FileDialogKind::SaveFile => dialog.file_name.as_ref().map(OsString::from),
        _ => None,
    };
    let start = start(dialog).or(fallback).unwrap_or_else(|| ".".into());
    args.push(positional(start));
    if dialog.kind != FileDialogKind::OpenFolder && !dialog.filters.is_empty() {
        let lines: Vec<String> = (dialog.filters.iter())
            .map(|f| {
                let patterns: Vec<String> = f.extensions.iter().map(|e| format!("*.{e}")).collect();
                format!("{}|{}", patterns.join(" "), f.name)
            })
            .collect();
        args.push(lines.join("\n").into());
    }
    args
}

/// One path per line, from raw bytes so non-UTF-8 names work.
fn paths(output: &[u8]) -> Vec<PathBuf> {
    (output.split(|&byte| byte == b'\n'))
        .filter(|line| !line.is_empty())
        .map(|line| PathBuf::from(OsStr::from_bytes(line)))
        .collect()
}
