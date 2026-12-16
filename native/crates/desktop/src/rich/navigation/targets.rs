use super::{Bookmark, Navigation, children, kind};
use crate::rich::{attr, block_handle_view::block_label};
use noteboard_document::{Block, BlockKind, CalloutKind, Document};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::ops::Range;

pub(in crate::rich) fn bookmark_kind(block: &Block) -> &'static str {
    match block.node.as_ref().map(kind) {
        Some("plantumlBlock") => "PlantUML 图表",
        Some("infographicBlock") => "信息图",
        Some(name) => block_label(name),
        None if matches!(block.kind, BlockKind::Code(_)) => "代码块",
        None => "内容块",
    }
}

impl Navigation {
    pub(in crate::rich) fn toggle_block_bookmark(&mut self, doc: &Document, index: usize) {
        if let Some(block) = doc.block_slice().get(index) {
            let at = block.range.start;
            self.change_bookmark(doc, at..at, true);
        }
    }

    pub(in crate::rich) fn toggle_range_bookmark(&mut self, doc: &Document, range: Range<usize>) {
        if !range.is_empty() {
            self.change_bookmark(doc, range, true);
        }
    }

    // Only menu items explicitly labelled “移除” toggle. Repeated Add is idempotent.
    pub(super) fn change_bookmark(&mut self, doc: &Document, range: Range<usize>, toggle: bool) {
        let explicit = !range.is_empty();
        let Some(anchor) = doc.anchor_at(range.start) else {
            self.feedback = Some(Err("请先在正文中选择书签位置".into()));
            return;
        };
        let block = &doc.block_slice()[anchor.block_index];
        let range = if explicit { range } else { block.range.clone() };
        let Some(source) = doc
            .source()
            .get(range.clone())
            .filter(|s| !s.trim().is_empty())
        else {
            self.feedback = Some(Err("请选择有内容的段落或文字".into()));
            return;
        };
        let entries = &mut self.bookmarks.entries;
        if let Some(i) = entries.iter().position(|entry| {
            entry.explicit_range == explicit && entry.resolve(doc.source()).as_ref() == Some(&range)
        }) {
            if toggle {
                self.remove_bookmark(i);
            } else {
                self.selected_bookmark = Some(i);
                self.feedback = Some(Ok("此处已有书签".into()));
            }
            return;
        }
        if entries.len() >= 100 {
            self.feedback = Some(Err("本篇笔记已有 100 个书签".into()));
            return;
        }
        let label = if explicit {
            selection_label(doc, &range, source)
        } else {
            block_summary(block)
        };
        let entry = Bookmark::new(range.start, source, label, explicit);
        let i = entries.partition_point(|e| e.offset <= range.start);
        entries.insert(i, entry);
        self.selected_bookmark = Some(i);
        let target = if explicit {
            "选区"
        } else {
            bookmark_kind(block)
        };
        self.feedback = Some(Ok(format!("已添加{target}书签")));
        self.mark_bookmarks_changed();
    }

    pub(super) fn remove_bookmark(&mut self, i: usize) {
        self.bookmarks.entries.remove(i);
        self.selected_bookmark = None;
        self.feedback = Some(Ok("已移除书签".into()));
        self.mark_bookmarks_changed();
    }

    pub(super) fn mark_bookmarks_changed(&mut self) {
        self.surface.bookmark_menu = None;
        self.focus_bookmark = false;
        self.marker_revision = None;
        self.quick_for = None;
        self.error = self.bookmarks.save().err().map(|e| e.to_string());
        if self.error.is_some() {
            self.feedback = Some(Err("书签仅在本次打开期间生效，写入失败".into()));
        }
    }
}

fn concealed(node: &Value) -> bool {
    node["attrs"]["concealed"].as_bool() == Some(true)
        || node["marks"]
            .as_array()
            .is_some_and(|m| m.iter().any(|v| kind(v) == "conceal"))
}

fn short(text: &str) -> String {
    text.chars()
        .take(44)
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn selection_label(doc: &Document, range: &Range<usize>, source: &str) -> String {
    fn masked(n: &Value) -> bool {
        concealed(n) || children(n).iter().any(masked)
    }
    let blocks = doc.block_slice();
    let first = blocks.partition_point(|b| b.range.end <= range.start);
    if blocks[first..]
        .iter()
        .take_while(|b| b.range.start < range.end)
        .any(|b| b.node.as_ref().is_some_and(masked))
    {
        return "选区 · •••".into();
    }
    if source.len() > 4096 {
        return "文字选区".into();
    }
    doc.semantic_anchor_at(range.start)
        .zip(doc.semantic_anchor_at(range.end))
        .and_then(|(a, b)| doc.rich_selection_text(&a, &b).ok())
        .filter(|s| !s.trim().is_empty())
        .map_or_else(|| short(source), |s| short(&s))
}

fn block_summary(block: &Block) -> String {
    fn excerpt(n: &Value, out: &mut String) {
        if concealed(n) {
            out.push_str("•••");
        } else if let Some(text) = n["text"].as_str() {
            out.extend(text.chars().take(44));
        } else {
            for child in children(n) {
                if out.len() >= 176 {
                    break;
                }
                excerpt(child, out);
            }
            if matches!(kind(n), "paragraph" | "hardBreak" | "heading") {
                out.push(' ');
            }
        }
    }
    let name = bookmark_kind(block);
    let Some(node) = block.node.as_ref() else {
        return name.into();
    };
    let mut text = String::new();
    if concealed(node) {
        return format!("{name} · •••");
    }
    if kind(node) == "githubAlert" {
        let preset = CalloutKind::from_name(attr(node, "kind")).unwrap_or(CalloutKind::Note);
        text.push_str(&short(
            node["attrs"]["title"].as_str().unwrap_or(preset.title()),
        ));
        text.push(' ');
    } else if let Some(title) = ["caption", "alt", "title"]
        .iter()
        .map(|key| attr(node, key))
        .find(|s| !s.trim().is_empty())
    {
        text = short(title);
    }
    if text.is_empty() || kind(node) == "githubAlert" {
        excerpt(node, &mut text);
    }
    let text = short(&text);
    if text.is_empty() {
        name.into()
    } else if matches!(kind(node), "paragraph" | "heading") {
        text
    } else {
        format!("{name} · {text}")
    }
}

impl Bookmark {
    // Keep old small records readable. Never duplicate a whole embedded image
    // into the in-memory index or serialize it on every colour change.
    fn new(offset: usize, source: &str, label: String, explicit_range: bool) -> Self {
        let fingerprint =
            (source.len() > 4096).then(|| (source.len(), Sha256::digest(source).into()));
        let source = if fingerprint.is_some() {
            &source[..source.floor_char_boundary(128)]
        } else {
            source
        };
        Self {
            offset,
            source: source.into(),
            label,
            explicit_range,
            fingerprint,
            color: 0,
        }
    }

    pub(super) fn resolve(&self, input: &str) -> Option<Range<usize>> {
        if self.source.is_empty() {
            return None;
        }
        let len = self.fingerprint.map_or(self.source.len(), |(n, _)| n);
        let candidate = |at: usize| {
            let range = at..at.checked_add(len)?;
            let text = input.get(range.clone())?;
            if !text.starts_with(&self.source) {
                return None;
            }
            if let Some((_, digest)) = self.fingerprint
                && Sha256::digest(text)[..] != digest
            {
                return None;
            }
            Some(range)
        };
        if let Some(hit) = candidate(self.offset) {
            return Some(hit);
        }
        let mut hits = input
            .match_indices(&self.source)
            .filter_map(|(i, _)| candidate(i));
        let first = hits.next()?;
        hits.next().is_none().then_some(first)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use noteboard_document::Format;

    #[test]
    fn bookmark_cell_caret_and_block_menu_share_one_table_target() {
        let doc = Document::open(
            Format::Markdown,
            "前言\n\n| 日期 | 计划 |\n|---|---|\n| 周一 | 整理 |\n\n尾声",
        );
        let mut nav = Navigation::default();
        let at = doc.source().find("周一").unwrap();
        let table = doc.anchor_at(at).unwrap().block_index;
        let start = doc.block_slice()[table].range.start;
        let version = doc.revision();
        for _ in 0..2 {
            nav.change_bookmark(&doc, at..at, false);
        }
        assert!(nav.panel.is_none());
        assert_eq!(nav.bookmarks.entries.len(), 1);
        assert!(
            nav.bookmarks.entries[0]
                .label
                .starts_with("表格 · 日期 计划")
        );
        let range = at..at + "周一".len();
        nav.toggle_range_bookmark(&doc, range.clone());
        let pins = &nav.markers(&doc, version)[&table];
        assert_eq!(pins.len(), 2);
        assert!(pins[0].endpoint.is_none() && pins[0].range.is_none());
        assert!(pins[1].endpoint.is_some());
        assert_eq!(nav.jumps, [Some(start..start), Some(range.clone())]);
        assert_eq!(nav.bookmarks.entries[1].label, "周一");
        nav.toggle_block_bookmark(&doc, table);
        assert_eq!(
            nav.markers(&doc, version)[&table][0].range,
            Some(range.clone())
        );
        nav.toggle_range_bookmark(&doc, range);
        assert!(nav.markers(&doc, version).is_empty());
        assert_eq!(doc.revision(), version);
    }

    #[test]
    fn bookmark_large_media_is_bounded_and_relocates_only_on_a_unique_match() {
        let src = format!("![落日](data:image/png;base64,{})", "a".repeat(100_000));
        let doc = Document::open(Format::Markdown, &src);
        let mut nav = Navigation::default();
        nav.toggle_block_bookmark(&doc, 0);
        let record = serde_json::to_string(&nav.bookmarks.entries[0]).unwrap();
        assert!(record.len() < 600);
        let b: Bookmark = serde_json::from_str(&record).unwrap();
        assert_eq!(b.label, "图片 · 落日");
        assert_eq!(b.resolve(&format!("前\n\n{src}")), Some(5..5 + src.len()));
        assert_eq!(b.resolve(&format!("前\n\n{src}\n\n{src}")), None);
        assert_eq!(b.resolve(&src.replace("a)", "b)")), None);
        let old: Bookmark =
            serde_json::from_str(r#"{"offset":1,"source":"ab","label":"ab"}"#).unwrap();
        assert_eq!(old.resolve("zzab"), Some(2..4));
    }

    #[test]
    fn bookmark_code_selection_keeps_exact_range_and_a_header_badge() {
        let doc = Document::open(Format::Markdown, "```rs\nlet answer = 42;\n```");
        let at = doc.source().find("answer").unwrap();
        let mut nav = Navigation::default();
        nav.toggle_range_bookmark(&doc, at..at + 6);
        let pin = &nav.markers(&doc, doc.revision())[&0][0];
        assert_eq!(pin.range, Some(at..at + 6));
        assert!(pin.endpoint.is_none());
    }
}
