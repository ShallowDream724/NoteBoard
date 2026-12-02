//! Import external HTML as NoteBoard document nodes, without starting a browser.
mod html;
mod markdown;
mod transport;

use serde_json::Value;
use std::io;

pub fn import_html(bytes: &[u8]) -> io::Result<Vec<Value>> {
    let selection = transport::selection(bytes)?;
    html::convert(
        selection.fragment,
        selection.source_url,
        selection.marked,
        None,
    )
}

pub fn read_for_paste(plain: &str) -> io::Result<Option<Vec<Value>>> {
    #[cfg(windows)]
    let html = noteboard_workspace::win_clipboard::read_html_bytes()?;
    #[cfg(not(windows))]
    let html: Option<Vec<u8>> = None;
    import_flavors(plain, html.as_deref())
}

pub fn import_flavors(plain: &str, html: Option<&[u8]>) -> io::Result<Option<Vec<Value>>> {
    if let Some(raw) = html {
        let result = transport::selection(raw)
            .and_then(|s| html::convert(s.fragment, s.source_url, s.marked, Some(plain)));
        match result {
            Ok(nodes) if !nodes.is_empty() => return Ok(Some(nodes)),
            Err(e) if plain.is_empty() => return Err(e),
            _ => {}
        }
    }
    Ok(markdown::infer(plain))
}
