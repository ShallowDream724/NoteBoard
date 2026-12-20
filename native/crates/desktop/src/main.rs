#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod app;
mod caret;
mod words;
#[cfg(windows)]
mod cursors;
mod diagram_editor;
mod diagram_templates;
mod file_actions;
mod favorites;
mod glyphs;
mod file_icons;
mod file_preview;
mod format;
mod history;
mod image_io;
mod image_sources;
mod instance;
mod linked_save;
mod navigation;
mod office;
mod palette;
mod platform;
mod preferences;
mod recovery;
mod reference;
mod release;
mod rich;
mod session;
mod session_legacy;
mod shell;
mod source;
#[cfg(windows)]
mod specialty;
mod tab;
#[cfg(test)]
mod test_support;
mod text_diff;
mod tree;
mod ui_size;

use cpui::{Bitmap, Locale, Options};
use palette::Palette;

const TITLE: &str = "NoteBoard";

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let (paths, restore) = command_line()?;
    #[cfg(windows)]
    let activation = if restore {
        match instance::start(&paths) {
            Ok(instance::Startup::Primary(activation)) => Some(activation),
            Ok(instance::Startup::Forwarded) => return Ok(()),
            Err(error) => {
                instance::show_error(&error);
                return Err(error.into());
            }
        }
    } else {
        None
    };
    #[cfg(windows)]
    let inbox = activation.as_ref().map(|activation| activation.inbox());
    #[cfg(not(windows))]
    let inbox = None;
    let desktop = app::Desktop::new(paths, restore);
    let exit_signal = desktop.preferences.exit_signal();
    let mut options = Options::new(TITLE)
        .size(1200, 790)
        .min_size(740, 520)
        .locale(Locale::zh_cn())
        .fonts(desktop.preferences.fonts())
        .appearance(desktop.theme.appearance())
        .theme(desktop.theme.theme());
    if let Ok(icon) = Bitmap::from_png(include_bytes!("../../../../src-tauri/icons/32x32.png")) {
        options = options.icon(icon);
    }
    let windows = app::windows::Windows::new(desktop, options.clone(), inbox);
    cpui::run(options, windows)?;
    let requested_exit = exit_signal.load(std::sync::atomic::Ordering::Acquire);
    if requested_exit != 0 {
        std::process::exit(requested_exit);
    }
    Ok(())
}

fn command_line() -> std::io::Result<(Vec<std::path::PathBuf>, bool)> {
    let mut paths = Vec::new();
    let mut restore = true;
    let mut positional = false;
    for arg in std::env::args_os().skip(1) {
        if !positional && arg == "--" {
            positional = true;
        } else if !positional && arg == "--no-session" {
            restore = false;
        } else {
            paths.push(std::path::absolute(arg)?);
        }
    }
    Ok((paths, restore))
}
