use super::{RichView, children, kind, text_of};
use crate::Palette;
use crate::navigation::{Destination, DestinationKind, JUMP_HISTORY_LIMIT, preview};
use noteboard_document::{Document, SemanticAnchor};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::{BTreeMap, VecDeque},
    collections::hash_map::DefaultHasher,
    fs,
    hash::{Hash, Hasher},
    io,
    ops::Range,
    path::{Path, PathBuf},
};

#[derive(Clone, Copy)]
pub(crate) enum NavigationAction {
    Outline,
    Find,
    Bookmark,
    OpenBookmark(usize),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Panel {
    Outline,
    Bookmarks,
    Find,
}

#[derive(Default)]
pub(super) struct Navigation {
    panel: Option<Panel>,
    surface: panel::Surface,
    bookmarks: Bookmarks,
    query: String,
    focus_query: bool,
    outline_for: Option<u64>,
    outline: Vec<Entry>,
    matches_for: Option<(u64, String)>,
    matches: Vec<FindHit>,
    selected_match: Option<usize>,
    center_match: bool,
    before_find: Option<Panel>,
    selected_bookmark: Option<usize>,
    focus_bookmark: bool,
    marker_revision: Option<u64>,
    markers: BTreeMap<usize, Vec<BookmarkMarker>>,
    quick_for: Option<u64>,
    quick_destinations: Vec<Destination>,
    quick_history: VecDeque<(u64, usize, usize, f32)>,
    pub(super) placement: Placement,
    error: Option<String>,
}

#[derive(Clone, Copy, Default)]
pub(super) enum Placement {
    #[default]
    Center,
    Heading,
    ReadingOffset(f32),
}

pub(super) struct BookmarkMarker {
    pub index: usize,
    pub color: cpui::Color,
    pub endpoint: Option<SemanticAnchor>,
    pub range: Option<Range<usize>>,
}

struct Entry {
    label: String,
    range: Range<usize>,
    depth: usize,
    heading: Option<(usize, Vec<usize>)>,
}

#[derive(Default)]
struct Bookmarks {
    identity: Option<PathBuf>,
    entries: Vec<Bookmark>,
    identity_known: bool,
}

#[derive(Serialize, Deserialize)]
struct SavedBookmarks {
    path: PathBuf,
    entries: Vec<Bookmark>,
}

#[derive(Serialize, Deserialize, PartialEq, Eq)]
struct Bookmark {
    offset: usize,
    source: String,
    label: String,
    #[serde(default)]
    explicit_range: bool,
    #[serde(default)]
    color: u8,
}

impl RichView {
    /// Searching highlights a semantic range without moving the editing
    /// selection or giving the document the search field's keystrokes.
    pub(super) fn update_find_hit(&mut self, version: u64, document: &Document) {
        let nav = &mut self.navigation;
        let center = std::mem::take(&mut nav.center_match);
        if nav.panel != Some(Panel::Find)
            || nav.matches_for.as_ref().is_none_or(|(rev, _)| *rev != version)
            || nav.selected_match.is_none()
        {
            self.editor.find_hit = None;
            return;
        }
        if !center {
            return;
        }
        let Some(hit) = nav.selected_match.and_then(|i| nav.matches.get(i)) else { return };
        let selection = hit.selection.clone();
        let anchor = selection.0.clone();
        nav.placement = Placement::Center;
        self.editor.defer_focus();
        self.editor.find_hit = Some(selection);
        if self.heading_folds.reveal(anchor.block_index) {
            self.refresh_visible_blocks(document.block_slice());
        }
        if let Ok(slot) = self.visible_blocks.binary_search(&anchor.block_index) {
            self.center = Some(super::Center {
                slot,
                anchor: Some(anchor),
                caption_source: None,
                pending_head: None,
                reveal_disclosure: true,
                within: None,
            });
        }
    }

    pub(crate) fn quick_destinations(&mut self, document: &Document, version: u64) -> &[Destination] {
        let navigation = &mut self.navigation;
        if navigation.quick_for != Some(version) {
            navigation.update_outline(document, version);
            let source = document.source();
            navigation.quick_destinations = navigation.outline.iter().map(|entry| Destination {
                kind: DestinationKind::Heading(entry.depth + 1),
                label: entry.label.clone(),
                range: entry.range.clone(),
                line: None,
                preview: source.get(entry.range.start..)
                    .and_then(|text| text.lines().next())
                    .map_or_else(String::new, preview),
            }).chain(navigation.bookmarks.entries.iter().filter_map(|entry| {
                let range = entry.resolve(source)?;
                Some(Destination {
                    kind: DestinationKind::Bookmark,
                    label: entry.label.clone(),
                    preview: source.get(range.clone()).map_or_else(String::new, preview),
                    range,
                    line: None,
                })
            })).collect();
            navigation.quick_for = Some(version);
        }
        &navigation.quick_destinations
    }

    pub(crate) fn quick_return_available(&self, version: u64) -> bool {
        self.navigation.quick_history.back().is_some_and(|origin| origin.0 == version)
    }

    pub(crate) fn quick_jump(
        &mut self,
        document: &Document,
        version: u64,
        fallback: usize,
        range: Range<usize>,
    ) {
        let (anchor, head) = self.editor.selection().and_then(|(anchor, head)| {
            document.source_byte_at(anchor).zip(document.source_byte_at(head))
        }).unwrap_or((fallback, fallback));
        let history = &mut self.navigation.quick_history;
        if history.back().is_some_and(|origin| origin.0 != version) {
            history.clear();
        }
        if anchor != range.start || head != range.end {
            if history.len() == JUMP_HISTORY_LIMIT {
                history.pop_front();
            }
            history.push_back((version, anchor, head, self.scroll.offset));
        }
        self.scroll_to_source(range.start);
        self.target_end = Some(range.end);
    }

    pub(crate) fn quick_return(&mut self, version: u64) {
        if self.quick_return_available(version)
            && let Some((_, anchor, head, offset)) = self.navigation.quick_history.pop_back()
        {
            self.scroll_to_source(anchor);
            self.target_end = Some(head);
            self.navigation.placement = Placement::ReadingOffset(offset);
        }
    }
}

impl Navigation {
    pub(super) fn document() -> Self {
        Self { panel: Some(Panel::Outline), ..Self::default() }
    }
    pub(super) fn toggle_range_bookmark(&mut self, document: &Document, range: Range<usize>) {
        if let Some(index) = self.bookmarks.entries.iter().position(|entry| {
            entry.explicit_range && entry.resolve(document.source()).as_ref() == Some(&range)
        }) {
            self.bookmarks.entries.remove(index);
            self.selected_bookmark = None;
            self.marker_revision = None;
            self.quick_for = None;
            if let Err(error) = self.bookmarks.save() {
                self.error = Some(error.to_string());
            }
        } else {
            self.command(NavigationAction::Bookmark, Some(range), document);
        }
    }

    fn update_outline(&mut self, document: &Document, version: u64) {
        if self.outline_for != Some(version) {
            self.outline = outlines(document);
            self.surface.sync_headings(document, &self.outline);
            self.outline_for = Some(version);
        }
    }

    pub(super) fn pinned(&self) -> bool {
        self.panel.is_some() && !self.surface.peek
    }

    pub(super) fn open_find(&mut self) {
        if self.panel != Some(Panel::Find) {
            self.before_find = self.panel.filter(|_| !self.surface.peek);
            self.selected_match = None;
        }
        self.surface.peek = false;
        self.panel = Some(Panel::Find);
        self.focus_query = true;
    }

    pub(super) fn command(
        &mut self,
        action: NavigationAction,
        selection: Option<Range<usize>>,
        document: &Document,
    ) {
        match action {
            NavigationAction::Outline => {
                self.panel = if self.panel.is_some() && !self.surface.peek {
                    None
                } else {
                    Some(self.surface.tab())
                };
                self.surface.peek = false;
            }
            NavigationAction::Find => self.open_find(),
            NavigationAction::Bookmark => {
                self.surface.select_bookmarks();
                self.panel = Some(Panel::Bookmarks);
                self.marker_revision = None;
                self.quick_for = None;
                if let Some(range) = selection {
                    self.error = self.bookmarks.add(document, range).err().map(|error| error.to_string());
                }
            }
            NavigationAction::OpenBookmark(index) => {
                self.surface.select_bookmarks();
                self.panel = Some(Panel::Bookmarks);
                self.selected_bookmark = Some(index);
                self.focus_bookmark = true;
            }
        }
    }

    pub(super) fn attach(&mut self, path: Option<&Path>) {
        if self.bookmarks.identity.as_deref() != path {
            self.marker_revision = None;
            self.quick_for = None;
        }
        if let Err(error) = self.bookmarks.attach(path) {
            self.error = Some(error.to_string());
        }
    }

    pub(super) fn markers(
        &mut self,
        document: &Document,
        revision: u64,
    ) -> &BTreeMap<usize, Vec<BookmarkMarker>> {
        if self.marker_revision != Some(revision) {
            self.markers.clear();
            for (index, bookmark) in self.bookmarks.entries.iter().enumerate() {
                let Some(range) = bookmark.resolve(document.source()) else {
                    continue;
                };
                let Some(begin) = document.semantic_anchor_at(range.start) else {
                    continue;
                };
                let endpoint = bookmark
                    .explicit_range
                    .then(|| {
                        document.block_slice()[begin.block_index]
                            .semantic_anchor_at(range.end)
                            .map(|(path, byte_in_value)| SemanticAnchor {
                                block_index: begin.block_index,
                                path,
                                byte_in_value,
                            })
                            .or_else(|| document.semantic_anchor_at(range.end))
                    })
                    .flatten();
                let block = endpoint
                    .as_ref()
                    .map_or(begin.block_index, |anchor| anchor.block_index);
                self.markers
                    .entry(block)
                    .or_default()
                    .push(BookmarkMarker {
                        index,
                        color: panel::bookmark_color(bookmark.color),
                        endpoint,
                        range: bookmark.explicit_range.then_some(range),
                    });
            }
            self.marker_revision = Some(revision);
        }
        &self.markers
    }

}

mod panel;

impl Bookmarks {
    fn attach(&mut self, path: Option<&Path>) -> io::Result<()> {
        if self.identity_known && self.identity.as_deref() == path {
            return Ok(());
        }
        let previous = self.identity.take();
        self.identity = path.map(Path::to_owned);
        self.identity_known = true;
        let Some(path) = &self.identity else {
            return Ok(());
        };
        if !self.entries.is_empty() && previous.as_ref() != Some(path) {
            return self.save();
        }
        match fs::read(bookmark_path(path)?) {
            Ok(bytes) => {
                let file: SavedBookmarks =
                    serde_json::from_slice(&bytes).map_err(io::Error::other)?;
                if &file.path == path {
                    self.entries = file.entries.into_iter().take(100).collect();
                }
                Ok(())
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(error),
        }
    }

    fn add(&mut self, document: &Document, range: Range<usize>) -> io::Result<()> {
        let explicit_range = !range.is_empty();
        let mut block_text = None;
        let range = if range.is_empty() {
            let Some(block) = document.block_at(range.start) else {
                return Err(io::Error::other("先在正文中选择一个位置。"));
            };
            block_text = block.node.as_ref().map(text_of).filter(|text| !text.trim().is_empty());
            block.range
        } else {
            range
        };
        let Some(source) = document
            .source()
            .get(range.clone())
            .filter(|source| !source.trim().is_empty())
        else {
            return Err(io::Error::other("先在正文中选择一个位置。"));
        };
        let bookmark = Bookmark {
            offset: range.start,
            source: source.to_owned(),
            label: block_text.as_deref().unwrap_or(source)
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
                .chars()
                .take(44)
                .collect(),
            explicit_range,
            color: 0,
        };
        if self
            .entries
            .iter()
            .any(|entry| entry.explicit_range == explicit_range && entry.resolve(document.source()) == Some(range.clone()))
        {
            return Ok(());
        }
        if self.entries.len() == 100 {
            return Err(io::Error::other("本篇笔记已有 100 个书签"));
        }
        self.entries.push(bookmark);
        self.entries.sort_by_key(|entry| entry.offset);
        self.save()
    }

    fn save(&self) -> io::Result<()> {
        let Some(path) = &self.identity else {
            return Ok(());
        };
        #[derive(Serialize)]
        struct Record<'a> {
            path: &'a Path,
            entries: &'a [Bookmark],
        }
        let data = serde_json::to_vec(&Record {
            path,
            entries: &self.entries,
        })
        .map_err(io::Error::other)?;
        let target = bookmark_path(path)?;
        if let Some(directory) = target.parent() {
            fs::create_dir_all(directory)?;
        }
        noteboard_workspace::write_state(&target, &data)
    }
}

impl Bookmark {
    fn resolve(&self, input: &str) -> Option<Range<usize>> {
        let old = self.offset..self.offset.checked_add(self.source.len())?;
        if input.get(old.clone()) == Some(self.source.as_str()) {
            return Some(old);
        }
        let mut candidates = input.match_indices(&self.source);
        let (index, _) = candidates.next()?;
        candidates
            .next()
            .is_none()
            .then_some(index..index + self.source.len())
    }
}

fn bookmark_path(path: &Path) -> io::Result<PathBuf> {
    let mut key = DefaultHasher::new();
    path.hash(&mut key);
    Ok(noteboard_workspace::state_directory()?
        .join("bookmarks")
        .join(format!("{:016x}.json", key.finish())))
}

fn outlines(document: &Document) -> Vec<Entry> {
    let mut entries = Vec::new();
    for (index, block) in document.block_slice().iter().enumerate() {
        if entries.len() >= 2_000 {
            break;
        }
        let Some(node) = &block.node else { continue };
        headings(
            document,
            block.range.start,
            index,
            node,
            &mut Vec::new(),
            &mut entries,
        );
    }
    entries
}

fn headings(
    document: &Document,
    fallback: usize,
    block: usize,
    node: &Value,
    path: &mut Vec<usize>,
    entries: &mut Vec<Entry>,
) {
    if kind(node) == "annotationStore" || entries.len() >= 2_000 {
        return;
    }
    if kind(node) == "heading" {
        let depth = node["attrs"]["level"].as_u64().unwrap_or(1).clamp(1, 6) as usize - 1;
        let mut at = path.clone();
        if !children(node).is_empty() {
            at.push(0);
        }
        let position = document
            .source_byte_at(&SemanticAnchor {
                block_index: block,
                path: at,
                byte_in_value: 0,
            })
            .unwrap_or(fallback);
        let label = text_of(node);
        if !label.is_empty() {
            entries.push(Entry {
                label,
                range: position..position,
                depth,
                heading: Some((block, path.clone())),
            });
        }
    }
    for (index, child) in children(node).iter().enumerate() {
        path.push(index);
        headings(document, fallback, block, child, path, entries);
        path.pop();
    }
}

struct FindHit {
    label: String,
    selection: (SemanticAnchor, SemanticAnchor),
}

fn matches(document: &Document, query: &str) -> Vec<FindHit> {
    let mut entries = Vec::new();
    if query.is_empty() {
        return entries;
    }
    let Ok(pattern) = regex::RegexBuilder::new(&regex::escape(query)).case_insensitive(true).build() else {
        return entries;
    };
    for (index, block) in document.block_slice().iter().enumerate() {
        let Some(node) = &block.node else { continue };
        search_node(&pattern, index, node, &mut Vec::new(), false, &mut entries);
        if entries.len() >= 250 {
            break;
        }
    }
    entries
}

fn search_node(
    pattern: &regex::Regex,
    block: usize,
    node: &Value,
    path: &mut Vec<usize>,
    concealed: bool,
    entries: &mut Vec<FindHit>,
) {
    if kind(node) == "annotationStore" || entries.len() >= 250 {
        return;
    }
    let concealed = concealed || node["attrs"]["concealed"].as_bool() == Some(true);
    let nodes = children(node);
    let mut i = 0;
    while i < nodes.len() && entries.len() < 250 {
        if kind(&nodes[i]) != "text" {
            path.push(i);
            search_node(pattern, block, &nodes[i], path, concealed, entries);
            path.pop();
            i += 1;
            continue;
        }
        // A phrase can cross adjacent marks but never a cell or paragraph boundary.
        let mut text = std::borrow::Cow::Borrowed("");
        let mut spans = Vec::new();
        let mut masked = false;
        let mut visible_prefix = None;
        while i < nodes.len() && kind(&nodes[i]) == "text" {
            let child = &nodes[i];
            let piece = child["text"].as_str().unwrap_or_default();
            if !piece.is_empty() {
                spans.push((text.len(), i));
                if !masked && (concealed || child["marks"].as_array().is_some_and(|marks|
                    marks.iter().any(|mark| kind(mark) == "conceal"))) {
                    visible_prefix = Some(text.trim().chars().take(28).collect::<String>());
                    masked = true;
                }
                if text.is_empty() {
                    text = std::borrow::Cow::Borrowed(piece);
                } else {
                    text.to_mut().push_str(piece);
                }
            }
            i += 1;
        }
        let anchor = |offset: usize, end: bool| {
            let pos = spans.partition_point(|&(start, _)| start < offset || !end && start == offset);
            let (base, child) = spans[pos - 1];
            let mut path = path.clone();
            path.push(child);
            SemanticAnchor { block_index: block, path, byte_in_value: offset - base }
        };
        for hit in pattern.find_iter(&text).take(250 - entries.len()) {
            let start = hit.start();
            let label = if let Some(prefix) = &visible_prefix {
                if prefix.is_empty() {
                    format!("第 {} 块  ·  •••", block + 1)
                } else {
                    format!("{prefix}  •••")
                }
            } else {
                let prefix = text[..start].char_indices().rev().nth(11).map_or(0, |(n, _)| n);
                text[prefix..].trim_start().chars().take(44).collect()
            };
            entries.push(FindHit {
                label,
                selection: (anchor(start, false), anchor(hit.end(), true)),
            });
        }
    }
}
