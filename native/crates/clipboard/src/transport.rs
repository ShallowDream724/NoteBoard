use std::io;

pub(super) struct Selection<'a> {
    pub fragment: &'a str,
    pub source_url: Option<&'a str>,
    pub marked: bool,
}

pub(super) fn selection(bytes: &[u8]) -> io::Result<Selection<'_>> {
    if bytes.len() > 16 * 1024 * 1024 {
        return Err(io::Error::other("剪贴板 HTML 过大。"));
    }
    let raw =
        std::str::from_utf8(bytes).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    let raw = raw.trim_end_matches('\0');
    let head_end = raw.find('<').unwrap_or(0);
    let head = raw
        .get(..head_end)
        .filter(|s| s.len() <= 16_384)
        .unwrap_or("");
    let field = |key: &str| {
        head.lines()
            .filter_map(|line| line.split_once(':'))
            .find(|(k, _)| k.eq_ignore_ascii_case(key))
            .map(|(_, v)| v.trim())
    };
    if field("StartHTML").is_none() && field("StartFragment").is_none() {
        return Ok(Selection {
            fragment: raw,
            source_url: None,
            marked: false,
        });
    }
    let range = |start: &str, end: &str| {
        let a = field(start)?.parse::<usize>().ok()?;
        let b = field(end)?.parse::<usize>().ok()?;
        if a < head_end || a > b {
            return None;
        }
        raw.get(a..b)
    };
    // Offsets in the Windows interchange format count bytes, including the header.
    let html = range("StartHTML", "EndHTML").unwrap_or(&raw[head_end..]);
    if let Some((_, rest)) = html.split_once("<!--StartFragment-->")
        && rest.contains("<!--EndFragment-->")
    {
        return Ok(Selection {
            fragment: html,
            source_url: field("SourceURL"),
            marked: true,
        });
    }
    let fragment = range("StartFragment", "EndFragment")
        .or_else(|| {
            let (_, after) = html.split_once("<!--StartFragment-->")?;
            Some(after.split_once("<!--EndFragment-->")?.0)
        })
        .unwrap_or(html);
    Ok(Selection {
        fragment,
        source_url: field("SourceURL"),
        marked: false,
    })
}
