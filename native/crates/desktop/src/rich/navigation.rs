use super::{RichView, children, kind, text_of};
use crate::Palette;
use crate::navigation::{Destination, DestinationKind, JUMP_HISTORY_LIMIT, preview};
use cpui::{IconName, Ui};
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
    bookmarks: Bookmarks,
    query: String,
    focus_query: bool,
    outline_for: Option<u64>,
    outline: Vec<Entry>,
    matches_for: Option<(u64, String)>,
    matches: Vec<Entry>,
    selected_match: usize,
    selected_bookmark: Option<usize>,
    focus_bookmark: bool,
    marker_revision: Option<u64>,
    markers: BTreeMap<usize, Vec<BookmarkMarker>>,
    quick_for: Option<u64>,
    quick_destinations: Vec<Destination>,
    quick_history: VecDeque<(u64, usize, usize)>,
    error: Option<String>,
}

pub(super) struct BookmarkMarker {
    pub index: usize,
    pub endpoint: Option<SemanticAnchor>,
    pub range: Option<Range<usize>>,
}

struct Entry {
    label: String,
    range: Range<usize>,
    depth: usize,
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
}

impl RichView {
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
            history.push_back((version, anchor, head));
        }
        self.scroll_to_source(range.start);
        self.target_end = Some(range.end);
    }

    pub(crate) fn quick_return(&mut self, version: u64) {
        if self.quick_return_available(version)
            && let Some((_, anchor, head)) = self.navigation.quick_history.pop_back()
        {
            self.scroll_to_source(anchor);
            self.target_end = Some(head);
        }
    }
}

impl Navigation {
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
            self.outline_for = Some(version);
        }
    }

    pub(super) fn visible(&self) -> bool {
        self.panel.is_some()
    }

    pub(super) fn open_find(&mut self) {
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
                self.panel = (self.panel != Some(Panel::Outline)).then_some(Panel::Outline);
            }
            NavigationAction::Find => self.open_find(),
            NavigationAction::Bookmark => {
                self.panel = Some(Panel::Bookmarks);
                self.marker_revision = None;
                self.quick_for = None;
                if let Some(range) = selection
                    && let Err(error) = self.bookmarks.add(document, range)
                {
                    self.error = Some(error.to_string());
                }
            }
            NavigationAction::OpenBookmark(index) => {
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
                        endpoint,
                        range: bookmark.explicit_range.then_some(range),
                    });
            }
            self.marker_revision = Some(revision);
        }
        &self.markers
    }

    pub(super) fn show(
        &mut self,
        ui: &mut Ui<'_>,
        document: &Document,
        version: u64,
        height: f32,
        palette: Palette,
    ) -> Option<Range<usize>> {
        let panel = self.panel?;
        let width = (ui.window_size().0 * 0.25).clamp(157.0, 268.0);
        let mut jump = None;
        ui.column()
            .w(width)
            .h(height)
            .bg(palette.sidebar)
            .border(1, palette.border)
            .children(|ui| {
                ui.row()
                    .w_fill()
                    .h(38)
                    .px(8)
                    .items_center()
                    .gap(3)
                    .children(|ui| {
                        for (item, label) in [
                            (Panel::Outline, "大纲"),
                            (Panel::Bookmarks, "书签"),
                            (Panel::Find, "查找"),
                        ] {
                            let button = ui.button(label).small();
                            if (if panel == item {
                                button.outline()
                            } else {
                                button.ghost()
                            })
                            .clicked()
                            {
                                self.panel = Some(item);
                                self.focus_query = item == Panel::Find;
                            }
                        }
                        ui.spacer();
                        if ui
                            .button("关闭导航")
                            .icon(IconName::Close)
                            .icon_only()
                            .tooltip("关闭导航")
                            .small()
                            .ghost()
                            .clicked()
                        {
                            self.panel = None;
                        }
                    });
                if let Some(error) = &self.error {
                    ui.text(error).w_fill().text_sm().text_color(palette.muted);
                }
                let search_height = if panel == Panel::Find {
                    ui.row()
                        .w_fill()
                        .px(8)
                        .gap(3)
                        .items_center()
                        .children(|ui| {
                            let input = ui
                                .text_input(&mut self.query)
                                .small()
                                .w_fill()
                                .placeholder("查找正文")
                                .response();
                            if std::mem::take(&mut self.focus_query) {
                                ui.focus(&input);
                            }
                            let previous = ui
                                .button("上一个")
                                .icon(IconName::ChevronUp)
                                .icon_only()
                                .tooltip("上一个")
                                .small()
                                .ghost()
                                .clicked();
                            let next = ui
                                .button("下一个")
                                .icon(IconName::ChevronDown)
                                .icon_only()
                                .tooltip("下一个")
                                .small()
                                .ghost()
                                .clicked()
                                || input.submitted();
                            if self.matches_for.as_ref().is_none_or(|(revision, query)| {
                                *revision != version || query != &self.query
                            }) {
                                self.matches = matches(document, self.query.trim());
                                self.matches_for = Some((version, self.query.clone()));
                                self.selected_match = self.matches.len().saturating_sub(1);
                            }
                            let count = self.matches.len();
                            if count > 0 && (previous || next) {
                                let step = if previous { count - 1 } else { 1 };
                                self.selected_match = (self.selected_match + step) % count;
                                jump = Some(self.matches[self.selected_match].range.clone());
                            }
                        });
                    36.0
                } else {
                    0.0
                };
                ui.scroll()
                    .w_fill()
                    .h((height - 40.0 - search_height).max(1.0))
                    .children(|ui| {
                        ui.column().w_fill().p(8).gap(3).children(|ui| match panel {
                            Panel::Outline => {
                                self.update_outline(document, version);
                                if self.outline.is_empty() {
                                    ui.text("当前正文没有标题")
                                        .text_sm()
                                        .text_color(palette.muted);
                                }
                                for (index, entry) in self.outline.iter().enumerate() {
                                    ui.key(index, |ui| {
                                        ui.row().w_fill().pl((entry.depth * 10) as f32).children(
                                            |ui| {
                                                if ui
                                                    .button(&entry.label)
                                                    .ghost()
                                                    .small()
                                                    .w_fill()
                                                    .clicked()
                                                {
                                                    jump = Some(entry.range.clone());
                                                }
                                            },
                                        );
                                    });
                                }
                            }
                            Panel::Bookmarks => {
                                if self.bookmarks.entries.is_empty() {
                                    ui.text("当前正文没有书签")
                                        .text_sm()
                                        .text_color(palette.muted);
                                }
                                let mut remove = None;
                                for (index, bookmark) in self.bookmarks.entries.iter().enumerate() {
                                    let target = bookmark.resolve(document.source());
                                    ui.key(index, |ui| {
                                        ui.row().w_fill().gap(3).children(|ui| {
                                            let button = ui
                                                .button(&bookmark.label)
                                                .small()
                                                .w_fill()
                                                .disabled(target.is_none());
                                            let selected = self.selected_bookmark == Some(index);
                                            let response = if selected {
                                                button.outline()
                                            } else {
                                                button.ghost()
                                            }
                                            .response();
                                            if selected && std::mem::take(&mut self.focus_bookmark)
                                            {
                                                ui.focus(&response);
                                            }
                                            if response.clicked() {
                                                jump = target;
                                            }
                                            if ui
                                                .button("移除书签")
                                                .icon(IconName::Close)
                                                .icon_only()
                                                .tooltip("移除书签")
                                                .ghost()
                                                .small()
                                                .clicked()
                                            {
                                                remove = Some(index);
                                            }
                                        });
                                    });
                                }
                                if let Some(index) = remove {
                                    self.bookmarks.entries.remove(index);
                                    self.marker_revision = None;
                                    self.quick_for = None;
                                    self.selected_bookmark = None;
                                    self.error =
                                        self.bookmarks.save().err().map(|error| error.to_string());
                                    ui.request_repaint();
                                }
                            }
                            Panel::Find => {
                                if self.matches.is_empty() && !self.query.trim().is_empty() {
                                    ui.text("正文没有匹配项")
                                        .text_sm()
                                        .text_color(palette.muted);
                                }
                                for (index, entry) in self.matches.iter().enumerate() {
                                    ui.key(index, |ui| {
                                        if ui
                                            .button(&entry.label)
                                            .small()
                                            .ghost()
                                            .w_fill()
                                            .clicked()
                                        {
                                            self.selected_match = index;
                                            jump = Some(entry.range.clone());
                                        }
                                    });
                                }
                            }
                        });
                    });
            });
        jump
    }
}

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
        let range = if range.is_empty() {
            let Some(block) = document.block_at(range.start) else {
                return Ok(());
            };
            block.range
        } else {
            range
        };
        let Some(source) = document
            .source()
            .get(range.clone())
            .filter(|source| !source.trim().is_empty())
        else {
            return Ok(());
        };
        let bookmark = Bookmark {
            offset: range.start,
            source: source.to_owned(),
            label: source
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
                .chars()
                .take(44)
                .collect(),
            explicit_range,
        };
        if self
            .entries
            .iter()
            .any(|entry| entry.resolve(document.source()) == Some(range.clone()))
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
        let label: String = text_of(node).chars().take(40).collect();
        if !label.is_empty() {
            entries.push(Entry {
                label,
                range: position..position,
                depth,
            });
        }
    }
    for (index, child) in children(node).iter().enumerate() {
        path.push(index);
        headings(document, fallback, block, child, path, entries);
        path.pop();
    }
}

fn matches(document: &Document, query: &str) -> Vec<Entry> {
    let mut entries = Vec::new();
    if query.is_empty() {
        return entries;
    }
    for (index, block) in document.block_slice().iter().enumerate() {
        let Some(node) = &block.node else { continue };
        search_node(document, query, index, node, &mut Vec::new(), &mut entries);
        if entries.len() >= 250 {
            break;
        }
    }
    entries
}

fn search_node(
    document: &Document,
    query: &str,
    block: usize,
    node: &Value,
    path: &mut Vec<usize>,
    entries: &mut Vec<Entry>,
) {
    if kind(node) == "annotationStore" || entries.len() >= 250 {
        return;
    }
    if let Some(text) = node["text"].as_str() {
        for (offset, _) in text.match_indices(query).take(250 - entries.len()) {
            let anchor = |byte| SemanticAnchor {
                block_index: block,
                path: path.clone(),
                byte_in_value: byte,
            };
            if let Some((start, end)) = document
                .source_byte_at(&anchor(offset))
                .zip(document.source_byte_at(&anchor(offset + query.len())))
            {
                let label: String = text.trim().chars().take(44).collect();
                entries.push(Entry {
                    label,
                    range: start..end,
                    depth: 0,
                });
            }
        }
    }
    for (index, child) in children(node).iter().enumerate() {
        path.push(index);
        search_node(document, query, block, child, path, entries);
    }
}
