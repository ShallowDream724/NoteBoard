//! Interchange document slices, HTML and plain text through the host clipboard.
mod export;
mod html;
mod images;
mod markdown;
mod structured;
mod transport;

use serde_json::Value;
use std::{io, path::Path};

pub struct Snapshot {
    table: Option<Vec<u8>>,
    plain: String,
    html: Option<Vec<u8>>,
    document: Option<Vec<u8>>,
    #[cfg(windows)]
    image: Option<noteboard_workspace::win_clipboard::ClipboardImage>,
}

pub struct DecodedPaste {
    pub plain: String,
    pub nodes: Option<Vec<Value>>,
    /// Require the imported structure when inserting at the target selection.
    pub structured: bool,
}

#[cfg(windows)]
pub struct BitmapPaste(noteboard_workspace::win_clipboard::ClipboardImage);

#[cfg(windows)]
impl BitmapPaste {
    pub fn capture() -> io::Result<Option<Self>> {
        Ok(noteboard_workspace::win_clipboard::read_bitmap()?.map(Self))
    }

    pub fn stage(self) -> io::Result<String> {
        images::stage_bitmap(self.0)
    }
}

impl Snapshot {
    pub fn capture(plain: String) -> io::Result<Self> {
        #[cfg(windows)]
        match noteboard_workspace::win_clipboard::read_rich_text() {
            Ok(snapshot) => {
                let matches = plain.is_empty()
                    || snapshot
                        .text
                        .as_ref()
                        .is_none_or(|current| current == &plain);
                if matches {
                    return Ok(Self {
                        table: snapshot.table_selection,
                        plain: snapshot.text.unwrap_or(plain),
                        html: snapshot.html,
                        document: snapshot.document_slice,
                        image: snapshot.image,
                    });
                }
            }
            Err(error) if plain.is_empty() => return Err(error),
            Err(_) => {}
        }
        Ok(Self {
            table: None,
            plain,
            html: None,
            document: None,
            #[cfg(windows)]
            image: None,
        })
    }

    pub fn is_large(&self) -> bool {
        #[cfg(windows)]
        if self.image.is_some() {
            return true;
        }
        let size = self.plain.len()
            + self.table.as_ref().map_or(0, Vec::len)
            + self.html.as_ref().map_or(0, Vec::len)
            + self.document.as_ref().map_or(0, Vec::len);
        size > 24_000
            || [&self.html, &self.document]
                .into_iter()
                .flatten()
                .any(|bytes| {
                    bytes
                        .windows(11)
                        .any(|slice| slice.eq_ignore_ascii_case(b"data:image/"))
                })
            || self
                .plain
                .as_bytes()
                .windows(11)
                .any(|slice| slice.eq_ignore_ascii_case(b"data:image/"))
    }

    pub fn decode(self, destination: Option<&Path>) -> io::Result<DecodedPaste> {
        self.decode_table(destination).0
    }

    pub fn decode_table(
        self,
        destination: Option<&Path>,
    ) -> (
        io::Result<DecodedPaste>,
        Option<noteboard_document::TableScope>,
    ) {
        if self.plain.len() <= structured::MAX_BYTES
            && let Some((scope, envelope)) = self.table.as_deref().and_then(table_envelope)
            && let Ok(mut nodes) = structured::decode(&envelope, destination)
        {
            let result = images::stage_inline(&mut nodes).map(|_| DecodedPaste {
                plain: self.plain,
                nodes: Some(nodes),
                structured: true,
            });
            return (result, Some(scope));
        }
        (self.decode_document(destination), None)
    }

    fn decode_document(self, destination: Option<&Path>) -> io::Result<DecodedPaste> {
        if self.plain.len() > structured::MAX_BYTES {
            return Err(io::Error::other("剪贴板正文过大，请分段粘贴。"));
        }
        if let Some(document) = &self.document {
            match structured::decode(document, destination) {
                Ok(mut nodes) if !nodes.is_empty() => {
                    images::stage_inline(&mut nodes)?;
                    return Ok(DecodedPaste {
                        plain: self.plain,
                        nodes: Some(nodes),
                        structured: true,
                    });
                }
                Err(error) if self.html.is_none() && self.plain.is_empty() => return Err(error),
                _ => {}
            }
        }
        let result = import_content(&self.plain, self.html.as_deref());
        #[cfg(windows)]
        if matches!(result, Ok((None, _)) | Err(_))
            && let Some(image) = self.image
        {
            let source = images::stage_bitmap(image)?;
            let node = serde_json::json!({"type":"image", "attrs":{"src":source, "alt":"图片"}});
            return Ok(DecodedPaste {
                plain: self.plain,
                nodes: Some(vec![node]),
                structured: true,
            });
        }
        let (mut nodes, structured) = result?;
        if let Some(nodes) = &mut nodes {
            images::stage_inline(nodes)?;
        }
        Ok(DecodedPaste {
            plain: self.plain,
            nodes,
            structured,
        })
    }
}

pub fn write_document_slice(
    owner: usize,
    plain: &str,
    nodes: &[Value],
    document: Option<&Path>,
) -> io::Result<()> {
    write_slice(owner, plain, nodes, document, None)
}

pub fn write_slice(
    owner: usize,
    plain: &str,
    nodes: &[Value],
    document: Option<&Path>,
    scope: Option<noteboard_document::TableScope>,
) -> io::Result<()> {
    if plain.len() > structured::MAX_BYTES {
        return Err(io::Error::other("剪贴板正文过大，请分段复制。"));
    }
    let directory = structured::directory_url(document);
    let payload = structured::encode(nodes, directory.as_ref())?;
    let html = export::html_format(nodes, directory.as_ref())?;
    #[cfg(windows)]
    {
        let table = scope
            .map(|scope| -> io::Result<Vec<u8>> {
                let slice: Value = serde_json::from_slice(&payload[..payload.len() - 1])?;
                let mut bytes = serde_json::to_vec(
                    &serde_json::json!({"version":1,"scope":scope,"slice":slice}),
                )?;
                if bytes.len() >= structured::MAX_BYTES {
                    return Err(io::Error::other("表格选区过大，请分段复制。"));
                }
                bytes.push(0);
                Ok(bytes)
            })
            .transpose()?;
        return noteboard_workspace::win_clipboard::write_rich_table(
            owner,
            plain,
            &html,
            &payload,
            table.as_deref(),
        )
        .map_err(io::Error::other);
    }
    #[cfg(not(windows))]
    {
        let _ = (owner, html, payload, scope);
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "需要 Windows 系统剪贴板。",
        ))
    }
}

fn table_envelope(bytes: &[u8]) -> Option<(noteboard_document::TableScope, Vec<u8>)> {
    if bytes.len() > structured::MAX_BYTES {
        return None;
    }
    let raw: Value = serde_json::from_slice(bytes.strip_suffix(&[0]).unwrap_or(bytes)).ok()?;
    if raw["version"] != 1 {
        return None;
    }
    let scope = serde_json::from_value(raw["scope"].clone()).ok()?;
    let mut slice = raw.get("slice")?.clone();
    let content = slice.get_mut("content")?.as_array_mut()?;
    let mut stores = Vec::new();
    content.retain(|node| {
        if node["type"] == "annotationStore" {
            stores.push(node.clone());
            false
        } else {
            true
        }
    });
    if content.is_empty() {
        return None;
    }
    if content.iter().all(|node| node["type"] == "tableRow") {
        let rows = std::mem::take(content);
        content.push(serde_json::json!({"type":"table","content":rows}));
    }
    if content.len() != 1 || content[0]["type"] != "table" {
        return None;
    }
    content.extend(stores);
    slice["version"] = 1.into();
    Some((scope, serde_json::to_vec(&slice).ok()?))
}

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
    import_content(plain, html).map(|(nodes, _)| nodes)
}

fn import_content(plain: &str, html: Option<&[u8]>) -> io::Result<(Option<Vec<Value>>, bool)> {
    if let Some(raw) = html {
        let result = transport::selection(raw)
            .and_then(|s| html::convert(s.fragment, s.source_url, s.marked, Some(plain)));
        match result {
            Ok(nodes) if !nodes.is_empty() => return Ok((Some(nodes), true)),
            Err(e) if plain.is_empty() => return Err(e),
            _ => {}
        }
    }
    Ok((markdown::infer(plain), false))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn native_slice_prefers_structure_while_external_html_keeps_visual_markup() {
        let nodes = vec![
            json!({"type":"paragraph","content":[{"type":"text","text":"中文 <x>","marks":[{"type":"bold"},{"type":"annotationReference","attrs":{"id":"example"}}]}]}),
            json!({"type":"annotationStore","content":[{"type":"annotationBody","attrs":{"id":"example"},"content":[{"type":"paragraph","content":[{"type":"text","text":"补充内容"}]}]}]}),
        ];
        let html = export::html_format(&nodes, None).unwrap();
        let selection = transport::selection(&html).unwrap();
        assert!(selection.marked);
        assert!(
            selection
                .fragment
                .contains("<strong>中文 &lt;x&gt;</strong>")
        );
        assert!(!selection.fragment.contains("补充内容"));
        let external = Snapshot {
            table: None,
            #[cfg(windows)]
            image: None,
            plain: "中文 <x>".into(),
            html: Some(html.clone()),
            document: None,
        }
        .decode(None)
        .unwrap();
        assert!(external.structured);
        assert_eq!(
            external.nodes.unwrap()[0]["content"][0]["marks"][0]["type"],
            "bold"
        );
        let decoded = Snapshot {
            table: None,
            #[cfg(windows)]
            image: None,
            plain: "中文 <x>".into(),
            html: Some(html),
            document: Some(structured::encode(&nodes, None).unwrap()),
        }
        .decode(None)
        .unwrap();
        assert_eq!(decoded.nodes, Some(nodes));
    }

    #[test]
    fn web_table_rows_decode_with_scope_and_fall_back_to_the_document_flavor() {
        let row = json!({"type":"tableRow","content":[{"type":"tableCell","attrs":{"background":"#bfdbfe"},"content":[{"type":"paragraph","content":[{"type":"text","text":"A"}]}]}]});
        let make = |scope: &str| {
            Snapshot {
            table:Some(serde_json::to_vec(&json!({"version":1,"scope":scope,"slice":{"content":[row.clone()],"openStart":1,"openEnd":1}})).unwrap()),
            plain:"A".into(),html:None,document:Some(structured::encode(&[json!({"type":"paragraph","content":[]})],None).unwrap()),
            #[cfg(windows)] image:None,
        }
        };
        let (data, scope) = make("row").decode_table(None);
        assert_eq!(scope, Some(noteboard_document::TableScope::Row));
        let nodes = data.unwrap().nodes.unwrap();
        assert_eq!(nodes[0]["content"][0], row);
        let (data, scope) = make("invalid").decode_table(None);
        assert_eq!(scope, None);
        assert_eq!(data.unwrap().nodes.unwrap()[0]["type"], "paragraph");
    }

    #[test]
    fn relative_image_references_follow_their_document_between_directories() {
        let root = std::env::temp_dir();
        let source = root.join("origin").join("notes.nb");
        let same_folder = root.join("origin").join("other.nb");
        let target = root.join("elsewhere").join("notes.nb");
        let directory = structured::directory_url(Some(&source)).unwrap();
        let image = json!({"type":"image","attrs":{"src":"figures/chart%201.png","alt":"示例"}});
        let payload = structured::encode(std::slice::from_ref(&image), Some(&directory)).unwrap();
        assert_eq!(
            structured::decode(&payload, Some(&same_folder)).unwrap(),
            vec![image]
        );
        let moved = structured::decode(&payload, Some(&target)).unwrap();
        assert_eq!(
            moved[0]["attrs"]["src"],
            directory.join("figures/chart%201.png").unwrap().as_str()
        );
    }
}
