//! Byte layouts independent of OLE ownership and window state.

use crate::{ClipboardImage, HtmlFragment};

pub(super) const MAX_ITEMS: usize = 256;
pub(in crate::platform::windows) const MAX_ITEM: usize = 32 << 20;
pub(super) const MAX_TOTAL: usize = 64 << 20;

#[derive(Debug, PartialEq)]
pub(super) struct Descriptor {
    pub index: i32,
    pub name: String,
    pub size: Option<u64>,
}

fn word(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
}

pub(super) fn wide(bytes: &[u8]) -> Option<String> {
    let units = bytes
        .chunks_exact(2)
        .map(|u| u16::from_le_bytes([u[0], u[1]]));
    let text: String = char::decode_utf16(units.take_while(|&u| u != 0))
        .map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER))
        .collect();
    (!text.is_empty()).then_some(text)
}

/// FILEGROUPDESCRIPTORW packs a count and FILEDESCRIPTORW records with 260 UTF-16 units.
/// Keep the original zero-based lindex even when a directory or unnamed record is skipped.
pub(super) fn descriptors(bytes: &[u8]) -> Option<Vec<Descriptor>> {
    const RECORD: usize = 72 + 260 * 2;
    const FD_ATTRIBUTES: u32 = 4;
    const FD_FILESIZE: u32 = 0x40;
    const DIRECTORY: u32 = 0x10;
    let count = word(bytes, 0)? as usize;
    if count > MAX_ITEMS {
        return None;
    }
    let records = bytes.get(4..4 + count * RECORD)?;
    let mut files = Vec::with_capacity(count);
    for (index, record) in records.chunks_exact(RECORD).enumerate() {
        let flags = word(record, 0)?;
        if flags & FD_ATTRIBUTES != 0 && word(record, 36)? & DIRECTORY != 0 {
            continue;
        }
        let Some(name) = wide(&record[72..]) else {
            continue;
        };
        let size = if flags & FD_FILESIZE != 0 {
            Some(u64::from(word(record, 64)?) << 32 | u64::from(word(record, 68)?))
        } else {
            None
        };
        files.push(Descriptor {
            index: index as i32,
            name,
            size,
        });
    }
    Some(files)
}

/// CF_HTML offsets are byte positions in the original UTF-8 buffer, including its CRLFs.
/// Some producers give -1 offsets and only delimit the selection with comments.
pub(super) fn html(bytes: &[u8]) -> Option<HtmlFragment> {
    let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
    let raw = std::str::from_utf8(&bytes[..end]).ok()?;
    let mut start = None;
    let mut end = None;
    let mut source = None;
    let mut header = 0;
    for line in raw.split_inclusive(['\r', '\n']) {
        if header > 64 << 10 || start.is_some_and(|offset| header >= offset && offset > 0) {
            break;
        }
        if line == "\n" {
            header += 1;
            continue;
        }
        let Some((key, value)) = line.trim().split_once(':') else {
            break;
        };
        let key = key.trim_start_matches('\u{feff}');
        if key.len() > 16 {
            break;
        }
        let value = value.trim();
        match key.to_ascii_lowercase().as_str() {
            "startfragment" => start = value.parse::<usize>().ok(),
            "endfragment" => end = value.parse::<usize>().ok(),
            "sourceurl" => source = (!value.is_empty()).then_some(value),
            "version" | "starthtml" | "endhtml" | "startselection" | "endselection" => {}
            _ => break,
        }
        header += line.len();
        if header > 64 << 10 {
            return None;
        }
    }
    let fragment = start
        .zip(end)
        .filter(|&(a, b)| a >= header && a < b)
        .and_then(|(a, b)| raw.get(a..b))
        .or_else(|| {
            let (_, tail) = raw.get(header..)?.split_once("<!--StartFragment-->")?;
            Some(tail.split_once("<!--EndFragment-->")?.0)
        })?;
    (!fragment.is_empty()).then(|| HtmlFragment {
        fragment: fragment.to_owned(),
        source_url: source.map(str::to_owned),
    })
}

/// Bound both the decoded raster and the row buffers used while encoding it.
pub(super) fn dib(bytes: &[u8]) -> Option<ClipboardImage> {
    let (width, height) = if word(bytes, 0)? == 12 {
        let size = word(bytes, 4)?;
        (size & 0xffff, size >> 16)
    } else {
        (word(bytes, 4)?, (word(bytes, 8)? as i32).unsigned_abs())
    };
    if width > 32768
        || height > 32768
        || u64::from(width) * u64::from(height) > (MAX_ITEM / 4) as u64
    {
        return None;
    }
    let (w, h, rgba) = crate::clipboard::dib_rgba(bytes)?;
    ClipboardImage::from_rgba(w, h, rgba).filter(|img| img.png().len() <= MAX_ITEM)
}
