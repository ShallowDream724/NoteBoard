use super::{Block, EditError, attr, children, markdown, ty};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    cell::RefCell,
    collections::{HashMap, VecDeque},
    ops::Range,
    sync::Arc,
};

const HEADER: &str = "#!noteboard 1";
const PRESERVATION: &str = "noteboard-preservation";

#[derive(Clone, Debug, Default)]
pub(super) struct Preserved {
    entries: RefCell<Arc<HashMap<String, Value>>>,
}

impl Preserved {
    pub(super) const ID_PREFIX: &str = "nbp-";
    pub(super) const ID_LEN: usize = Self::ID_PREFIX.len() + 64;

    fn open(recovery: Option<&Value>) -> Self {
        let mut result = Self::default();
        if let Some(entries) = recovery.and_then(|value| value["entries"].as_object()) {
            *result.entries.get_mut() = Arc::new(entries.iter().filter_map(|(id, node)| {
                (has_shape(node) && Self::id(node) == *id)
                    .then(|| (id.clone(), node.clone()))
            }).collect());
        }
        result
    }

    fn id(value: &Value) -> String {
        let mut fields = value.clone();
        fields.sort_all_objects();
        format!("{}{:x}", Self::ID_PREFIX, Sha256::digest(fields.to_string()))
    }

    pub(super) fn insert(&self, value: &Value) -> String {
        let id = Self::id(value);
        let mut entries = self.entries.borrow_mut();
        if !entries.contains_key(&id) {
            Arc::make_mut(&mut entries).insert(id.clone(), value.clone());
        }
        id
    }

    pub(super) fn get(&self, id: &str) -> Option<Value> {
        self.entries.borrow().get(id).cloned()
    }

    pub(super) fn contains(&self, id: &str) -> bool {
        self.entries.borrow().contains_key(id)
    }

    pub(super) fn extend(&self, other: &Self) {
        let other = other.entries.borrow();
        let mut entries = self.entries.borrow_mut();
        if !Arc::ptr_eq(&entries, &other) {
            Arc::make_mut(&mut entries).extend(other.iter().map(|(id, n)| (id.clone(), n.clone())));
        }
    }

}
fn container(t: &str) -> bool {
    matches!(
        t,
        "table" | "bulletList" | "orderedList" | "taskList" | "imageCollection" | "annotationStore"
    )
}

pub(super) fn has_shape(v: &Value) -> bool {
    !ty(v).is_empty()
        && v.get("attrs").is_none_or(Value::is_object)
        && v.get("content")
            .is_none_or(|c| c.as_array().is_some_and(|arr| arr.iter().all(has_shape)))
        && v.get("text").is_none_or(Value::is_string)
        && v.get("marks").is_none_or(|m| {
            m.as_array().is_some_and(|arr| {
                arr.iter()
                    .all(|v| !ty(v).is_empty() && v.get("attrs").is_none_or(Value::is_object))
            })
        })
}

fn supported(v: &Value) -> bool {
    matches!(
        ty(v),
        "paragraph"
            | "heading"
            | "text"
            | "hardBreak"
            | "horizontalRule"
            | "blockquote"
            | "githubAlert"
            | "table"
            | "tableRow"
            | "tableCell"
            | "tableHeader"
            | "bulletList"
            | "orderedList"
            | "taskList"
            | "taskItem"
            | "listItem"
            | "image"
            | "imageCollection"
            | "imageSlot"
            | "mathBlock"
            | "mathInline"
            | "codeBlock"
            | "mermaidBlock"
            | "plantumlBlock"
            | "infographicBlock"
            | "annotationStore"
            | "annotationBody"
            | "disclosure"
            | "documentPresentation"
            | "authoringRaw"
            | "nativeError"
    ) && v.as_object().is_some_and(|o| {
        o.keys()
            .all(|k| matches!(&**k, "type" | "attrs" | "content" | "text" | "marks"))
    }) && children(v).iter().all(supported)
        && v["marks"].as_array().into_iter().flatten().all(|m| {
            matches!(
                ty(m),
                "bold"
                    | "italic"
                    | "underline"
                    | "strike"
                    | "code"
                    | "link"
                    | "textColor"
                    | "highlight"
                    | "annotationReference"
                    | "conceal"
                    | "authoringLiteral"
                    | "subscript"
                    | "superscript"
                    | "textStyle"
                    | "fontSize"
            )
        })
}

// Older writers include default attributes and divide adjacent text into runs.
// Compare semantics before presenting a frame in conventional Markdown syntax.
pub(super) fn equivalent(a: &Value, b: &Value) -> bool {
    if a == b {
        return true;
    }
    canonical(a) == canonical(b)
}

fn canonical(n: &Value) -> Value {
    let mut v = n.clone();
    crate::table::source::normalize(&mut v);
    if matches!(ty(n), "image" | "imageCollection") {
        markdown::media_source::normalize(&mut v);
    }
    if let Some(marks) = v.get_mut("marks").and_then(Value::as_array_mut) {
        marks.sort_by(|a, b| ty(a).cmp(ty(b)));
        if marks.is_empty() {
            v.as_object_mut().unwrap().remove("marks");
        }
    }
    if let Some(attrs) = v.get_mut("attrs").and_then(Value::as_object_mut) {
        // Old v1 writers stored a plain caption without a second rich-text copy.
        // Only collapse an exact unstyled duplicate, never a formatted caption.
        if matches!(ty(n), "image" | "imageSlot" | "imageCollection" | "table")
            && let Some(content) = attrs.get_mut("captionContent")
        {
            if let Some(runs) = content.as_array_mut() {
                let wrapper = markdown::node("paragraph", std::mem::take(runs));
                *content = canonical(&wrapper)
                    .get_mut("content")
                    .map(Value::take)
                    .unwrap_or_default();
            }
            if attrs["captionContent"].is_null()
                || attrs
                    .get("caption")
                    .and_then(Value::as_str)
                    .is_some_and(|caption| {
                        attrs["captionContent"] == json!([{"type":"text","text":caption}])
                    })
            {
                attrs.remove("captionContent");
            }
        }
        attrs.retain(|k, val| {
            !((val.is_null()
                && matches!(
                    &**k,
                    "annotationId"
                        | "textAlign"
                        | "blockBackground"
                        | "language"
                        | "title"
                        | "background"
                        | "align"
                        | "caption"
                ))
                || (k == "concealed" && val == false)
                || (ty(n) == "disclosure" && k == "open" && val == true)
                || (k == "indent" && val == 0)
                || (ty(n) == "mathBlock" && k == "textColor" && val.is_null())
                || (matches!(ty(n), "paragraph" | "heading") && k == "textAlign" && val == "left")
                || (matches!(ty(n), "tableCell" | "tableHeader")
                    && ((matches!(&**k, "rowspan" | "colspan") && val == 1)
                        || (matches!(&**k, "colwidth" | "verticalAlign") && val.is_null())))
                || (ty(n) == "tableRow" && k == "height" && val.is_null())
                || (ty(n) == "table"
                    && matches!(&**k, "captionContent" | "tableAlign")
                    && val.is_null())
                || (k == "delimiter"
                    && ((ty(n) == "mathInline" && val == "$")
                        || (ty(n) == "mathBlock" && val == "$$"))))
        });
        if attrs.is_empty() {
            v.as_object_mut().unwrap().remove("attrs");
        }
    }
    if let Some(c) = v.get_mut("content") {
        let mut result: Vec<Value> = vec![];
        for child in c.as_array().into_iter().flatten().map(canonical) {
            if ty(&child) == "text"
                && let Some(previous) = result.last_mut()
                && ty(previous) == "text"
                && previous["marks"] == child["marks"]
                && previous.as_object().map(|o| o.len()) == child.as_object().map(|o| o.len())
            {
                if let Value::String(s) = &mut previous["text"] {
                    s.push_str(child["text"].as_str().unwrap_or(""));
                }
            } else {
                result.push(child);
            }
        }
        if result.is_empty() {
            v.as_object_mut().unwrap().remove("content");
        } else {
            v["content"] = result.into();
        }
    }
    v
}

#[derive(Clone, Debug)]
struct Origin {
    disk: Range<usize>,
    source: Range<usize>,
    has_annotation: bool,
}

#[derive(Clone, Debug)]
pub(super) struct NativeFile {
    pub(super) disk: Arc<str>,
    pub(super) preserved: Preserved,
    recovery: RefCell<Option<(usize, Arc<str>)>>,
    recovered_seed: bool,
    original: Arc<str>,
    origins: Arc<[Origin]>,
    prefix_end: usize,
    metadata: Option<(Range<usize>, Arc<Value>)>,
    valid_header: bool,
    eol: &'static str,
}

impl super::Document {
    /// Locate an on-disk change in an immutable, freshly opened document.
    /// NB group origins include the child records of multi-line containers.
    pub fn blocks_for_file_range(&self, range: Range<usize>) -> Option<Range<usize>> {
        if self.is_dirty() { return None; }
        let blocks = self.block_slice();
        let (start, end) = if let Some(file) = &self.native {
            if file.origins.len() != blocks.len() || range.end <= file.prefix_end {
                return None;
            }
            (file.origins.partition_point(|r| r.disk.end <= range.start),
             file.origins.partition_point(|r| r.disk.start < range.end))
        } else {
            (blocks.partition_point(|b| b.range.end <= range.start),
             blocks.partition_point(|b| b.range.start < range.end))
        };
        Some(start..if range.is_empty() { start } else { end.max(start) })
    }
}

fn payload(line: &str, prefix: &str) -> Option<Value> {
    serde_json::from_str(line.strip_prefix(prefix)?)
        .ok()
        .filter(has_shape)
}

fn child_type(parent: &str) -> &'static str {
    match parent {
        "table" => "tableRow",
        "taskList" => "taskItem",
        "bulletList" | "orderedList" => "listItem",
        "imageCollection" => "imageSlot",
        "annotationStore" => "annotationBody",
        _ => "",
    }
}

fn bad_child(parent: &str, raw: &str) -> Value {
    let e = markdown::error(raw, "无法读取此子记录，原文已保留。");
    match parent {
        "table" => markdown::node("tableRow", vec![markdown::node("tableCell", vec![e])]),
        "taskList" | "bulletList" | "orderedList" => markdown::node(
            child_type(parent),
            vec![markdown::node("paragraph", vec![]), e],
        ),
        _ => e,
    }
}

fn decode_child(parent: &str, raw: &str) -> Value {
    payload(raw, "@child ")
        .filter(|v| ty(v) == child_type(parent) && supported(v))
        .unwrap_or_else(|| bad_child(parent, raw))
}

fn decode_group(group: &str) -> Value {
    let mut lines = group.lines().filter(|l| !l.trim().is_empty());
    let first = lines.next().unwrap_or("");
    let Some(mut root) = payload(first, "@block ") else {
        return markdown::error(
            group.trim_end_matches(['\r', '\n']),
            "无法读取此记录，原文已保留。",
        );
    };
    if !supported(&root) || (container(ty(&root)) && !children(&root).is_empty()) {
        return markdown::error(
            group.trim_end_matches(['\r', '\n']),
            "当前版本无法解释此原生块，原文已保留。",
        );
    }
    if container(ty(&root)) {
        let parent = ty(&root);
        let c: Vec<_> = lines
            .map(|raw| decode_child(parent, raw))
            .collect();
        if !c.is_empty() {
            root["content"] = c.into();
        }
    }
    root
}

fn metadata(line: &str) -> Option<Value> {
    let v: Value = serde_json::from_str(line.strip_prefix("@meta ")?).ok()?;
    let fields = v.as_object()?;
    if !fields.iter().all(|(k, v)| {
        v.is_object()
            && k.bytes().next().is_some_and(|c| c.is_ascii_alphabetic())
            && k.bytes()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'-'))
    }) {
        return None;
    }
    if let Some(md) = fields.get("markdown")
        && !(md["path"].as_str().is_some_and(|s| !s.trim().is_empty())
            && md["baselineHash"].is_string()
            && md["projectionVersion"].as_u64().is_some_and(|n| n > 0))
    {
        return None;
    }
    Some(v)
}

fn preservation_metadata(metadata: &Value) -> Option<&Value> {
    let value = &metadata[PRESERVATION];
    (value["version"] == 1 && value["entries"].is_object())
        .then_some(value)
}

impl NativeFile {
    pub(super) fn open(disk: &str) -> (Self, String) {
        Self::open_with(disk, None, false)
    }

    pub(super) fn open_with(disk: &str, current: Option<&Preserved>, recover: bool) -> (Self, String) {
        let first = disk.lines().next().unwrap_or("");
        let valid_header = first.trim_start_matches('\u{feff}') == HEADER;
        let first_end = disk.find('\n').map_or(disk.len(), |n| n + 1);
        let eol = if disk[..first_end].ends_with("\r\n") {
            "\r\n"
        } else {
            "\n"
        };
        let mut offset = if valid_header { first_end } else { 0 };
        let mut prefix_end = offset;
        let mut groups: Vec<Range<usize>> = vec![];
        let mut active_container = false;
        let mut meta = None;
        for full in disk[offset..].split_inclusive('\n') {
            let start = offset;
            offset += full.len();
            let line = full.trim_end_matches(['\r', '\n']);
            if line.trim().is_empty() {
                if let Some(g) = groups.last_mut() {
                    g.end = offset;
                } else {
                    prefix_end = offset;
                }
            } else if valid_header
                && groups.is_empty()
                && meta.is_none()
                && let Some(v) = metadata(line)
            {
                meta = Some((start..start + line.len(), v));
                prefix_end = offset;
            } else if active_container && line.starts_with("@child ") {
                groups.last_mut().unwrap().end = offset;
            } else {
                active_container = line.starts_with("@block ")
                    && payload(line, "@block ").is_some_and(|n| container(ty(&n)));
                groups.push(start..offset);
            }
        }
        let mut source = String::new();
        let mut origins = vec![];
        let recovery = recover.then(|| meta.as_ref().and_then(|(_, m)| preservation_metadata(m))).flatten();
        let preserved = current.cloned().unwrap_or_else(|| Preserved::open(recovery));
        let mut nodes: Vec<_> = groups
            .iter()
            .map(|g| decode_group(&disk[g.clone()]))
            .collect();
        // A readable reference only round-trips when a real definition exists.
        // Read all stores first: legacy files can put them after their owners.
        let definitions: std::collections::HashSet<_> = nodes
            .iter()
            .filter(|n| ty(n) == "annotationStore")
            .flat_map(children)
            .map(|body| attr(body, "id"))
            .collect();
        for (group, n) in groups.into_iter().zip(&nodes) {
            if !origins.is_empty() {
                source.push_str("\n\n");
            }
            let start = source.len();
            let mut ids = std::collections::BTreeSet::new();
            crate::annotations::references(n, &mut ids);
            let projected = if ids.iter().all(|id| definitions.contains(id)) {
                markdown::project_native(n)
            } else {
                markdown::reserve(n)
            };
            source.push_str(&markdown::preservation_source(&projected, &preserved, true));
            origins.push(Origin {
                disk: group,
                source: start..source.len(),
                has_annotation: !ids.is_empty() || ty(n) == "annotationStore",
            });
        }
        if !valid_header && nodes.is_empty() {
            let n = markdown::error(disk, "缺少 NB v1 文档头，原文已保留。");
            source = markdown::preservation_source(&markdown::reserve(&n), &preserved, true);
            origins.push(Origin {
                disk: 0..disk.len(),
                source: 0..source.len(),
                has_annotation: false,
            });
            nodes.push(n);
        }
        if let Some((_, m)) = &meta
            && m["authoring"]["version"] == 1
            && let Some(stored) = m["authoring"]["source"].as_str()
        {
            let parsed = markdown::parse_with(stored, Some(&preserved));
            let tail = m["authoring"]["syntheticTail"] == true
                && nodes.len() == parsed.len() + 1
                && nodes
                    .last()
                    .is_some_and(|n| equivalent(n, &json!({"type":"paragraph"})));
            if (nodes.len() == parsed.len() || tail)
                && parsed
                    .iter()
                    .zip(&nodes)
                    .all(|(b, n)| b.node.as_ref().is_some_and(|v| equivalent(v, n)))
            {
                source = markdown::upgrade_source(stored, &preserved, &parsed);
                let mut upgraded = markdown::parse_with(&source, Some(&preserved));
                if upgraded.len() != parsed.len() || !upgraded.iter().zip(&nodes)
                    .all(|(b, n)| b.node.as_ref().is_some_and(|v| equivalent(v, n))) {
                    source = markdown::preservation_source(stored, &preserved, true);
                    upgraded = markdown::parse_with(&source, Some(&preserved));
                }
                for (origin, b) in origins.iter_mut().zip(upgraded) {
                    origin.source = b.edit_range();
                }
                if tail {
                    origins.last_mut().unwrap().source = source.len()..source.len();
                }
            }
        }
        let original = source.clone();
        let disk: Arc<str> = disk.into();
        let recovery_cache = recovery.map(|_| (preserved.entries.borrow().len(), disk.clone()));
        (
            Self {
                disk,
                preserved,
                recovery: RefCell::new(recovery_cache),
                recovered_seed: recovery.is_some(),
                original: original.into(),
                origins: origins.into(),
                prefix_end,
                metadata: meta.map(|(range, value)| (range, Arc::new(value))),
                valid_header,
                eol,
            },
            source,
        )
    }

    pub(super) fn recovery_origin(&self) -> Arc<str> {
        let entries = self.preserved.entries.borrow();
        if entries.is_empty() || !self.valid_header {
            return self.disk.clone();
        }
        let mut cache = self.recovery.borrow_mut();
        if let Some((count, disk)) = &*cache && *count == entries.len() {
            return disk.clone();
        }
        let mut m = self.metadata.as_ref().map_or_else(|| json!({}), |(_, v)| v.as_ref().clone());
        m[PRESERVATION] = json!({
            "version": 1,
            "entries": entries.as_ref(),
        });
        let mut disk = String::new();
        let (before, after) = self.metadata.as_ref().map_or_else(
            || (&self.disk[..self.prefix_end], &self.disk[self.prefix_end..]),
            |(range, _)| (&self.disk[..range.start], &self.disk[range.end..]),
        );
        disk.push_str(before);
        end_line(&mut disk, self.eol);
        disk.push_str("@meta ");
        disk.push_str(&m.to_string());
        if self.metadata.is_none() {
            disk.push_str(self.eol);
        }
        disk.push_str(after);
        let disk: Arc<str> = disk.into();
        *cache = Some((entries.len(), disk.clone()));
        disk
    }

    pub(super) fn serialize(&self, source: &str) -> Result<String, EditError> {
        if source == self.original.as_ref() && !self.recovered_seed {
            return Ok(self.disk.to_string());
        }
        if !self.valid_header {
            return Err(EditError(
                "原文件的 NB v1 文档头无效，无法写回编辑。".into(),
            ));
        }
        let blocks = markdown::parse_for_native_save(source, &self.preserved)?;
        for block in &blocks {
            block.node.as_ref().ok_or_else(|| invalid_block(block))?;
        }
        let mut output = String::new();
        let mut prefix = &self.disk[..self.prefix_end];
        // Refresh an existing authoring snapshot or preserve a writer's spelling
        // whenever a canonical frame projection would change authored source.
        let matches_projection = blocks.iter().enumerate().all(|(i, b)| {
            let previous = if i == 0 {
                0
            } else {
                blocks[i - 1].edit_range().end
            };
            source[previous..b.range.start] == *if i == 0 { "" } else { "\n\n" }
                && b.node
                    .as_ref()
                    .is_some_and(|n| markdown::preservation_source(&markdown::project_native(n), &self.preserved, true) == source[b.edit_range()])
        }) && blocks
            .last()
            .map_or(source.is_empty(), |b| b.edit_range().end == source.len());
        if !matches_projection || self.recovered_seed
            || self
                .metadata
                .as_ref()
                .is_some_and(|(_, m)| m.get("authoring").is_some())
        {
            let mut m = self
                .metadata
                .as_ref()
                .map_or_else(|| json!({}), |(_, v)| v.as_ref().clone());
            if !m["authoring"].is_object() {
                m["authoring"] = json!({});
            }
            if self.recovered_seed {
                m.as_object_mut().unwrap().remove(PRESERVATION);
            }
            let author = m["authoring"].as_object_mut().unwrap();
            author.insert("version".into(), 1.into());
            author.insert("source".into(), markdown::preservation_source(source, &self.preserved, false).into());
            author.remove("syntheticTail");
            let (before, after) = if let Some((range, _)) = &self.metadata {
                (&prefix[..range.start], &prefix[range.end..])
            } else {
                (prefix, "")
            };
            output.push_str(before);
            end_line(&mut output, self.eol);
            // Preserve other namespaces ahead of the potentially large authoring
            // source for bounded metadata readers.
            let author = m.as_object_mut().unwrap().remove("authoring").unwrap();
            let mut head = m.to_string();
            head.pop();
            if head.len() > 1 {
                head.push(',');
            }
            output.push_str("@meta ");
            output.push_str(&head);
            output.push_str("\"authoring\":");
            output.push_str(&author.to_string());
            output.push('}');
            output.push_str(after);
            prefix = "";
        }
        output.push_str(prefix);
        let mut candidates: HashMap<&str, VecDeque<usize>> = HashMap::new();
        for (i, origin) in self.origins.iter().enumerate() {
            candidates
                .entry(&self.original[origin.source.clone()])
                .or_default()
                .push_back(i);
        }
        // Preserve the provenance of duplicate blocks in the unchanged prefix and
        // suffix as well as reusing unchanged records between independent edits.
        let (old, new) = super::changed_ranges(&self.original, source);
        let indices: HashMap<usize, usize> = self
            .origins
            .iter()
            .enumerate()
            .map(|(i, o)| (o.source.start, i))
            .collect();
        let mut claimed = vec![false; self.origins.len()];
        let anchored: Vec<Option<usize>> = blocks
            .iter()
            .map(|b| {
                let start = if b.edit_range().end <= new.start {
                    Some(b.range.start)
                } else if b.range.start >= new.end {
                    Some(old.end + (b.range.start - new.end))
                } else {
                    None
                }?;
                let &i = indices.get(&start)?;
                if self.original[self.origins[i].source.clone()] == source[b.edit_range()] {
                    claimed[i] = true;
                    Some(i)
                } else {
                    None
                }
            })
            .collect();
        for (index, (block, anchor)) in blocks.iter().zip(anchored).enumerate() {
            let s = &source[block.edit_range()];
            let reuse = anchor.or_else(|| {
                let q = candidates.get_mut(s)?;
                while let Some(i) = q.pop_front() {
                    if !claimed[i] {
                        claimed[i] = true;
                        return Some(i);
                    }
                }
                None
            });
            end_line(&mut output, self.eol);
            let reuse = reuse.filter(|&i| {
                !block.node.as_ref().is_some_and(|n| {
                    // Removing an explanation leaves the owner's text unchanged.
                    (self.origins[i].has_annotation || has_annotation(n))
                        && !equivalent(n, &decode_group(&self.disk[self.origins[i].disk.clone()]))
                })
            });
            if let Some(i) = reuse {
                output.push_str(&self.disk[self.origins[i].disk.clone()]);
            } else {
                let n = block.node.as_ref().ok_or_else(|| invalid_block(block))?;
                let previous = (blocks.len() == self.origins.len() && !claimed[index])
                    .then(|| &self.disk[self.origins[index].disk.clone()]);
                if !previous.is_some_and(|raw| encode_changed_group(&mut output, n, raw, self.eol))
                {
                    encode(&mut output, n, self.eol);
                }
            }
        }
        Ok(output)
    }
}

fn has_annotation(n: &Value) -> bool {
    ty(n) == "annotationStore"
        || n["attrs"]["annotationId"].is_string()
        || n["marks"]
            .as_array()
            .into_iter()
            .flatten()
            .any(|m| ty(m) == "annotationReference")
        || children(n).iter().any(has_annotation)
}

fn invalid_block(b: &Block) -> EditError {
    EditError(format!("源码字节 {}：{}", b.range.start, b.text))
}
fn end_line(s: &mut String, eol: &str) {
    if !s.is_empty() && !s.ends_with('\n') {
        s.push_str(eol);
    }
}
// Keep row-level formatting and malformed children when the user edits a table
// or list in place. Index from both ends so inserting a row preserves its suffix.
fn encode_changed_group(out: &mut String, n: &Value, old: &str, eol: &str) -> bool {
    if !container(ty(n)) {
        return false;
    }
    let mut lines: Vec<(&str, usize)> = vec![];
    let mut start = 0;
    for line in old.split_inclusive('\n') {
        if !line.trim().is_empty() {
            lines.push((line.trim_end_matches(['\r', '\n']), start));
        }
        start += line.len();
    }
    let Some((first, _)) = lines.first() else {
        return false;
    };
    let Some(head) = payload(first, "@block ") else {
        return false;
    };
    if ty(&head) != ty(n) {
        return false;
    }
    let mut skeleton = n.as_object().unwrap().clone();
    skeleton.remove("content");
    let skeleton = Value::Object(skeleton);
    let slice = |i: usize| &old[lines[i].1..lines.get(i + 1).map_or(old.len(), |entry| entry.1)];
    if equivalent(&head, &skeleton) {
        out.push_str(slice(0));
    } else {
        out.push_str("@block ");
        out.push_str(&skeleton.to_string());
        out.push_str(eol);
    }
    let old_nodes: Vec<_> = lines[1..]
        .iter()
        .map(|(line, _)| decode_child(ty(n), line))
        .collect();
    let new = children(n);
    let prefix = old_nodes
        .iter()
        .zip(new)
        .take_while(|(a, b)| equivalent(a, b))
        .count();
    let suffix = old_nodes[prefix..]
        .iter()
        .rev()
        .zip(new[prefix..].iter().rev())
        .take_while(|(a, b)| equivalent(a, b))
        .count();
    for (i, child) in new.iter().enumerate() {
        end_line(out, eol);
        let old_i = if i < prefix {
            Some(i)
        } else if i >= new.len() - suffix {
            Some(old_nodes.len() - (new.len() - i))
        } else if old_nodes.len() == new.len() && equivalent(child, &old_nodes[i]) {
            Some(i)
        } else {
            None
        };
        if let Some(original) = old_i {
            out.push_str(slice(original + 1));
        } else if let Some(raw) = error_raw(child) {
            out.push_str(raw);
            out.push_str(eol);
        } else {
            out.push_str("@child ");
            out.push_str(&child.to_string());
            out.push_str(eol);
        }
    }
    true
}
fn error_raw(v: &Value) -> Option<&str> {
    if ty(v) == "nativeError" {
        return v["attrs"]["raw"].as_str();
    }
    let c = children(v);
    let child = match ty(v) {
        "tableRow" if c.len() == 1 && children(&c[0]).len() == 1 => &children(&c[0])[0],
        "listItem" | "taskItem"
            if c.len() == 2 && ty(&c[0]) == "paragraph" && children(&c[0]).is_empty() =>
        {
            &c[1]
        }
        _ => return None,
    };
    (ty(child) == "nativeError" && attr(child, "raw").starts_with("@child "))
        .then(|| attr(child, "raw"))
}

fn encode(out: &mut String, n: &Value, eol: &str) {
    if let Some(raw) = error_raw(n) {
        out.push_str(raw);
        out.push_str(eol);
        return;
    }
    out.push_str("@block ");
    if container(ty(n)) {
        let mut head = n.as_object().cloned().unwrap_or_default();
        let children = head.remove("content");
        out.push_str(&Value::Object(head).to_string());
        out.push_str(eol);
        for child in children
            .as_ref()
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            if let Some(raw) = error_raw(child) {
                out.push_str(raw);
            } else {
                out.push_str("@child ");
                out.push_str(&child.to_string());
            }
            out.push_str(eol);
        }
    } else {
        out.push_str(&n.to_string());
        out.push_str(eol);
    }
}
