//! Shared source buffer and v1 persistence for native editor surfaces.
//! Source and block positions are UTF-8 byte offsets.
mod annotations;
mod containers;
mod directives;
mod inline;
mod linked_merge;
mod markdown;
mod native;
mod numbering;
mod portable;
mod positions;
mod references;
mod rich_edit;
mod table;
pub use annotations::valid_id as valid_annotation_id;
pub use directives::color as normalize_color;
pub use containers::{
    CalloutColor, CalloutKind, ContainerEdit, ContainerKind, needs_container_tail,
    valid_icon as valid_callout_icon,
};
pub use linked_merge::{LinkedMerge, LinkedMergeConflict, LinkedMergeReason, LinkedTextPatch};
pub use numbering::{NumberingContext, NumberingEdit, NumberingPreview, NumberingStyle, list_item_body_start};
pub use positions::SemanticAnchor;
pub use references::{document_directory, has_relative_references, rebase_references};
pub use rich_edit::{BlockEdit, RichBlockMove, RichBlockMoveResult, RichFormat, TextAlignment, TextMark};
pub use rich_edit::{Arrange, OnFilled, PlaceSource, PlaceTarget};
pub use rich_edit::{WritingFocus, WritingOutcome, WritingText};
pub use table::{TableArea, TableAxisMoves, TableEdit, TableScope, TableStyle, TableVerticalAlignment};

use serde_json::Value;
use std::{cell::OnceCell, fmt, ops::Range};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    Markdown,
    NoteBoard,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BlockKind {
    Paragraph,
    Heading(u8),
    Quote,
    List,
    Table,
    Code(String),
    Math,
    Diagram(String),
    Image,
    Rule,
    Native(String),
    Error,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Block {
    pub kind: BlockKind,
    /// Authored source without surrounding blank lines or trailing line ending.
    pub range: Range<usize>,
    pub text: String,
    /// Public NB-style tree, including marks, children and resource attributes.
    pub node: Option<Value>,
    pub(crate) spans: Vec<positions::Span>,
    pub(crate) annotation_ranges: Vec<(usize, Range<usize>)>,
    pub(crate) extension_end: Option<usize>,
}

impl Block {
    fn edit_range(&self) -> Range<usize> {
        self.range.start..self.extension_end.unwrap_or(self.range.end)
    }
}

/// Position within a displayed block in the same revision. Includes authored
/// markup. Preserve the original source offset separately for blank separators.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BlockAnchor {
    pub block_index: usize,
    pub byte_in_source: usize,
}

/// Serialize a semantic edit using an ordinary authored form when it represents
/// the entire node. Otherwise use the public v1 native preservation syntax.
pub fn authored_block(node: &Value) -> String {
    markdown::project(node)
}

/// A standalone thematic break, as recognized by the document parser.
pub fn is_markdown_rule(line: &str) -> bool {
    let body = line.trim_start_matches(' ');
    let Some(&marker @ (b'*' | b'-' | b'_')) = body.as_bytes().first() else {
        return false;
    };
    if line.len() - body.len() > 3 {
        return false;
    }
    let mut count = 0;
    for byte in body.bytes() {
        if byte == marker {
            count += 1;
        } else if !matches!(byte, b' ' | b'\t') {
            return false;
        }
    }
    count >= 3
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EditError(pub String);
impl fmt::Display for EditError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for EditError {}

#[derive(Debug)]
struct Patch {
    start: usize,
    removed: String,
    inserted: String,
    before: u64,
    after: u64,
}

#[derive(Debug)]
struct SourceEdit {
    before: u64,
    range: Range<usize>,
    inserted: usize,
}

#[derive(Debug)]
pub struct Document {
    source: String,
    view: OnceCell<Vec<Block>>,
    native: Option<native::NativeFile>,
    undo: Vec<Patch>,
    redo: Vec<Patch>,
    source_edit: Option<SourceEdit>,
    revision: u64,
    next_revision: u64,
    saved: u64,
}

impl Document {
    pub fn format(&self) -> Format {
        if self.native.is_some() {
            Format::NoteBoard
        } else {
            Format::Markdown
        }
    }

    fn project_block(&self, node: &Value) -> String {
        if let Some(file) = &self.native {
            markdown::preservation_source(&markdown::project_native(node), &file.preserved, true)
        } else {
            markdown::project(node)
        }
    }

    fn preserved_block(&self, node: &Value) -> String {
        if let Some(file) = &self.native {
            format!("::: preserved id={}\n:::", file.preserved.insert(node))
        } else {
            markdown::reserve(node)
        }
    }

    fn parse_source(&self, source: &str) -> Vec<Block> {
        markdown::parse_with(source, self.native.as_ref().map(|file| &file.preserved))
    }

    /// Stage semantic edits against an editor snapshot in the same source format.
    pub fn fork_for_edit(&self, source: String) -> Self {
        Self::from_source(source, self.native.clone())
    }

    pub fn empty(format: Format) -> Self {
        Self::open(
            format,
            if format == Format::NoteBoard {
                "#!noteboard 1\n"
            } else {
                ""
            },
        )
    }

    pub fn open(format: Format, disk: &str) -> Self {
        match format {
            Format::Markdown => Self::from_markdown_source(disk.to_owned()),
            Format::NoteBoard => {
                let (file, source) = native::NativeFile::open(disk);
                Self::from_source(source, Some(file))
            }
        }
    }

    pub fn from_markdown_source(source: String) -> Self {
        Self::from_source(source, None)
    }

    /// Restore a draft together with its native frame and pending preserved records.
    pub fn restore_native_snapshot(disk: &str, draft: &str) -> Result<Self, EditError> {
        let (file, source) = native::NativeFile::open_with(disk, None, true);
        let mut document = Self::from_source(source, Some(file));
        document.sync_source(draft)?;
        Ok(document)
    }

    fn from_source(source: String, native: Option<native::NativeFile>) -> Self {
        Self {
            source,
            native,
            view: OnceCell::new(),
            undo: vec![],
            redo: vec![],
            revision: 0,
            source_edit: None,
            next_revision: 1,
            saved: 0,
        }
    }

    pub fn source(&self) -> &str {
        &self.source
    }

    /// Obtain display blocks at a preview/switch barrier, independent of undo.
    pub fn blocks(&self) -> Vec<Block> {
        self.view
            .get()
            .cloned()
            .unwrap_or_else(|| self.parse_source(&self.source))
    }

    /// Repeated preview reads borrow the same block trees until the next edit.
    pub fn block_slice(&self) -> &[Block] {
        self.view.get_or_init(|| self.parse_source(&self.source))
    }

    /// At a separator, choose the following block. At EOF choose the final one.
    pub fn block_at(&self, byte: usize) -> Option<Block> {
        let blocks = self.block_slice();
        let i = blocks.partition_point(|b| b.range.end < byte || b.range.end == byte && !b.is_blank_line());
        blocks.get(i).or_else(|| blocks.last()).cloned()
    }

    pub fn anchor_at(&self, byte: usize) -> Option<BlockAnchor> {
        if !self.source.is_char_boundary(byte) {
            return None;
        }
        let blocks = self.block_slice();
        let index = blocks
            .partition_point(|b| b.range.end < byte || b.range.end == byte && !b.is_blank_line())
            .min(blocks.len().checked_sub(1)?);
        let range = &blocks[index].range;
        Some(BlockAnchor {
            block_index: index,
            byte_in_source: byte.clamp(range.start, range.end) - range.start,
        })
    }

    pub fn resolve_anchor(&self, anchor: BlockAnchor) -> Option<usize> {
        let blocks = self.block_slice();
        let range = &blocks.get(anchor.block_index)?.range;
        let byte = range.start.checked_add(anchor.byte_in_source)?;
        (byte <= range.end && self.source.is_char_boundary(byte)).then_some(byte)
    }

    /// Track an unchanged source byte through the latest edit. Insertions at
    /// the byte move it to the right, following the previous text.
    pub fn rebase_source_byte(&self, revision: u64, byte: usize) -> Option<usize> {
        if self.revision == revision {
            return Some(byte);
        }
        let edit = self
            .source_edit
            .as_ref()
            .filter(|edit| edit.before == revision)?;
        if byte < edit.range.start {
            Some(byte)
        } else if byte >= edit.range.end {
            (byte - edit.range.len()).checked_add(edit.inserted)
        } else {
            None
        }
    }

    /// Local edit. History stores only removed and inserted bytes. No frame parsing.
    pub fn replace(&mut self, range: Range<usize>, text: &str) -> Result<(), EditError> {
        let removed = self
            .source
            .get(range.clone())
            .ok_or_else(|| EditError("编辑范围超出正文或截断 UTF-8 字符。".into()))?;
        if removed == text {
            return Ok(());
        }
        let patch = Patch {
            start: range.start,
            removed: removed.to_owned(),
            inserted: text.to_owned(),
            before: self.revision,
            after: self.next_revision,
        };
        self.source_edit = Some(SourceEdit {
            before: self.revision,
            range: range.clone(),
            inserted: text.len(),
        });
        self.source.replace_range(range, text);
        self.view.take();
        self.revision = self.next_revision;
        self.next_revision += 1;
        self.undo.push(patch);
        self.redo.clear();
        Ok(())
    }

    /// Commit another editor's completed edit as one change.
    pub fn set_source(&mut self, source: &str) -> Result<(), EditError> {
        let (a, b) = changed_ranges(&self.source, source);
        self.replace(a, &source[b])
    }

    /// Transfer an edit projected off the UI thread without rebuilding its display blocks.
    /// The caller supplies the revision that the worker captured from this document.
    pub fn adopt_projected_edit(&mut self, revision: u64, prepared: Self) -> Result<(), EditError> {
        if self.revision != revision {
            return Err(EditError("文档已变化，请在目标位置重新粘贴。".into()));
        }
        if let (Some(file), Some(prepared_file)) = (&self.native, &prepared.native) {
            file.preserved.extend(&prepared_file.preserved);
        }
        self.set_source(&prepared.source)?;
        if let Some(blocks) = prepared.view.into_inner() {
            let _ = self.view.set(blocks);
        }
        Ok(())
    }

    /// Synchronization barrier for a view that owns its own undo history.
    pub fn sync_source(&mut self, source: &str) -> Result<(), EditError> {
        let (a, b) = changed_ranges(&self.source, source);
        if a.is_empty() && b.is_empty() {
            return Ok(());
        }
        self.source_edit = Some(SourceEdit {
            before: self.revision,
            range: a.clone(),
            inserted: b.len(),
        });
        self.source.replace_range(a, &source[b]);
        self.view.take();
        self.undo.clear();
        self.redo.clear();
        self.revision = self.next_revision;
        self.next_revision += 1;
        Ok(())
    }

    pub fn undo(&mut self) -> bool {
        let Some(patch) = self.undo.pop() else {
            return false;
        };
        self.source_edit = Some(SourceEdit {
            before: self.revision,
            range: patch.start..patch.start + patch.inserted.len(),
            inserted: patch.removed.len(),
        });
        self.source.replace_range(
            patch.start..patch.start + patch.inserted.len(),
            &patch.removed,
        );
        self.view.take();
        self.revision = patch.before;
        self.redo.push(patch);
        true
    }

    pub fn redo(&mut self) -> bool {
        let Some(patch) = self.redo.pop() else {
            return false;
        };
        self.source_edit = Some(SourceEdit {
            before: self.revision,
            range: patch.start..patch.start + patch.removed.len(),
            inserted: patch.inserted.len(),
        });
        self.source.replace_range(
            patch.start..patch.start + patch.removed.len(),
            &patch.inserted,
        );
        self.view.take();
        self.revision = patch.after;
        self.undo.push(patch);
        true
    }

    pub fn is_dirty(&self) -> bool {
        self.saved != self.revision
    }

    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// Transfer one completed model edit to an editor that owns its own history.
    pub fn take_latest_edit(&mut self, previous_revision: u64) -> Option<(Range<usize>, String)> {
        let patch = self.undo.last()?;
        if patch.before != previous_revision || self.revision != patch.after {
            return None;
        }
        let patch = self.undo.pop().unwrap();
        self.undo.clear();
        self.redo.clear();
        Some((
            patch.start..patch.start + patch.removed.len(),
            patch.inserted,
        ))
    }

    pub fn mark_saved(&mut self) {
        self.saved = self.revision;
    }

    /// Refresh native frame origins after a filesystem transaction updates
    /// metadata. The source buffer, cursor coordinates and undo stay intact.
    pub fn adopt_saved_disk(&mut self, disk: &str) {
        if let Some(file) = &self.native {
            self.native = Some(native::NativeFile::open_with(disk, Some(&file.preserved), false).0);
        }
        self.mark_saved();
    }

    /// Materialize disk bytes. Invalid edited preservation fences return diagnostics.
    pub fn try_serialize(&self) -> Result<String, EditError> {
        self.serialize_source(&self.source)
    }

    /// Serialize a current editor snapshot with this document's on-disk framing.
    pub fn serialize_source(&self, source: &str) -> Result<String, EditError> {
        match &self.native {
            Some(file) => file.serialize(source),
            None => Ok(source.to_owned()),
        }
    }

    /// The durable recovery seed preserves the original NB frame and metadata
    /// independently of the editable source, which may be midway through a change.
    pub fn recovery_origin(&self) -> Option<std::sync::Arc<str>> {
        self.native.as_ref().map(native::NativeFile::recovery_origin)
    }

    /// For callers that already validated the source. User-facing save uses try_serialize.
    pub fn serialize(&self) -> String {
        self.try_serialize().expect("validated NoteBoard document")
    }
}

/// Smallest single UTF-8 replacement spanning the differences in two strings.
pub fn changed_ranges(a: &str, b: &str) -> (Range<usize>, Range<usize>) {
    let prefix = a
        .chars()
        .zip(b.chars())
        .take_while(|(a, b)| a == b)
        .map(|(c, _)| c.len_utf8())
        .sum::<usize>();
    let suffix = a[prefix..]
        .chars()
        .rev()
        .zip(b[prefix..].chars().rev())
        .take_while(|(a, b)| a == b)
        .map(|(c, _)| c.len_utf8())
        .sum::<usize>();
    (prefix..a.len() - suffix, prefix..b.len() - suffix)
}

fn ty(n: &Value) -> &str {
    n["type"].as_str().unwrap_or("")
}
fn children(n: &Value) -> &[Value] {
    n["content"].as_array().map_or(&[], Vec::as_slice)
}
fn node_at<'a>(mut n: &'a Value, path: &[usize]) -> Option<&'a Value> {
    for &index in path {
        n = children(n).get(index)?;
    }
    Some(n)
}
fn node_at_mut<'a>(mut n: &'a mut Value, path: &[usize]) -> Option<&'a mut Value> {
    for &index in path {
        n = n.get_mut("content")?.as_array_mut()?.get_mut(index)?;
    }
    Some(n)
}
fn set_children(n: &mut Value, content: Vec<Value>) {
    if content.is_empty() {
        n.as_object_mut().unwrap().remove("content");
    } else {
        n["content"] = Value::Array(content);
    }
}
fn attr<'a>(n: &'a Value, key: &str) -> &'a str {
    n["attrs"][key].as_str().unwrap_or("")
}

fn visible(n: &Value, out: &mut String) {
    match ty(n) {
        "text" => out.push_str(n["text"].as_str().unwrap_or("")),
        "hardBreak" => out.push('\n'),
        "mathInline" | "mathBlock" => out.push_str(attr(n, "latex")),
        "mermaidBlock" | "plantumlBlock" | "infographicBlock" => out.push_str(attr(n, "code")),
        "image" => out.push_str(attr(n, "alt")),
        "nativeError" => out.push_str(attr(n, "message")),
        _ => {
            for (i, c) in children(n).iter().enumerate() {
                if i > 0 && !matches!(ty(n), "paragraph" | "heading" | "codeBlock") {
                    out.push(if ty(n) == "tableRow" { '\t' } else { '\n' });
                }
                visible(c, out);
            }
        }
    }
}

fn display(range: Range<usize>, n: Value) -> Block {
    use BlockKind::*;
    let kind = match ty(&n) {
        "paragraph" => Paragraph,
        "heading" => Heading(n["attrs"]["level"].as_u64().unwrap_or(1).clamp(1, 6) as u8),
        "blockquote" | "githubAlert" => Quote,
        "bulletList" | "orderedList" | "taskList" => List,
        "table" => Table,
        "codeBlock" => Code(attr(&n, "language").to_owned()),
        "mathBlock" => Math,
        "mermaidBlock" | "plantumlBlock" | "infographicBlock" => {
            Diagram(ty(&n).trim_end_matches("Block").to_owned())
        }
        "image" => Image,
        "horizontalRule" => Rule,
        "nativeError" => Error,
        name => Native(name.to_owned()),
    };
    let mut text = String::new();
    visible(&n, &mut text);
    Block {
        kind,
        range,
        text,
        node: Some(n),
        spans: Vec::new(),
        annotation_ranges: Vec::new(),
        extension_end: None,
    }
}
pub mod image_assets;
