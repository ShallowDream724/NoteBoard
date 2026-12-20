use crate::{
    file_preview::FilePreview,
    format::{FileFormat, FileKind},
    office::DelimitedPreview,
    rich::RichView,
    session::{SavedTab, View},
    source::{LineEnding, SourceEditor},
};
use noteboard_document::{Document, Format};
use noteboard_workspace::{
    Encoding, TextFile, open_text_bounded, open_text_rope, read::FileReadError,
};
use ropey::Rope;
use std::{
    ops::Range,
    path::{Path, PathBuf},
};

pub(crate) type TabId = u64;

pub(crate) struct Tab {
    pub id: TabId,
    pub path: Option<PathBuf>,
    pub restored_draft: Option<RestoredDraft>,
    pub title: String,
    pub format: FileFormat,
    pub view: View,
    pub caret: usize,
    pub preferred_encoding: Option<Encoding>,
    legacy_utf16: Option<usize>,
    pub content: TabContent,
    pub preview: Option<FilePreview>,
    pub delimited: Option<DelimitedPreview>,
    pub parked: bool,
}

pub(crate) struct RestoredDraft {
    pub identity: PathBuf,
    pub source: PathBuf,
    pub original: Option<PathBuf>,
}

pub(crate) enum TabContent {
    Dormant,
    Loading,
    LargeFile {
        size: u64,
        encoding: Option<Encoding>,
    },
    Failed(String),
    Ready(Box<LoadedTab>),
    Comparison(Box<crate::text_diff::Comparison>),
    Release(Box<crate::release::Page>),
}

pub(crate) struct LoadedTab {
    pub file: Option<TextFile>,
    pub linked_path: Option<PathBuf>,
    pub source: SourceEditor,
    pub note: Option<Note>,
    pub block: Option<BlockDraft>,
    pub statistics: crate::shell::text_stats::Cache,
    pub diagram: Option<Box<crate::diagram_editor::DiagramEditor>>,
    pub save_error: Option<String>,
    deferred_markdown: bool,
    requested_markdown: Option<u64>,
}

pub(crate) struct OpenedTab {
    file: TextFile,
    linked_path: Option<PathBuf>,
    source: Rope,
    original_ending: LineEnding,
    document: Option<Document>,
    deferred_markdown: bool,
    annotation: Option<crate::recovery::RecoveredAnnotation>,
}

pub(crate) struct Note {
    pub document: Document,
    pub view: RichView,
    revision: u64,
}

pub(crate) struct BlockDraft {
    pub range: Range<usize>,
    pub source: SourceEditor,
    pub focus: bool,
}

impl Tab {
    pub(crate) fn release(id: TabId, page: crate::release::Page) -> Self {
        let mut tab = Self::draft(id, FileFormat::draft(FileKind::Source));
        tab.title = "NoteBoard 1.1.0".into();
        tab.content = TabContent::Release(Box::new(page));
        tab
    }

    pub(crate) fn is_release(&self) -> bool {
        matches!(self.content, TabContent::Release(_))
    }

    pub(crate) fn comparison(id: TabId, title: String, comparison: crate::text_diff::Comparison) -> Self {
        let mut tab = Self::draft(id, FileFormat::draft(FileKind::Source));
        tab.title = title;
        tab.content = TabContent::Comparison(Box::new(comparison));
        tab
    }

    pub(crate) fn restore_reading_state(&mut self, saved: &SavedTab) {
        self.view = saved.view;
        self.caret = saved.caret;
        self.preferred_encoding = saved.encoding;
        self.legacy_utf16 = saved.legacy_utf16;
    }

    #[cfg(windows)]
    pub(crate) fn image_editor(id: TabId, title: &str) -> Self {
        Self::specialty_tab(id, format!("编辑图片 · {title}"))
    }

    #[cfg(windows)]
    pub(crate) fn specialty_tab(id: TabId, title: String) -> Self {
        Self {
            id,
            path: None,
            restored_draft: None,
            title,
            format: FileFormat::draft(FileKind::Specialty),
            view: View::Source,
            caret: 0,
            preferred_encoding: None,
            legacy_utf16: None,
            content: TabContent::Dormant,
            preview: None,
            delimited: None,
            parked: false,
        }
    }

    pub fn named(id: TabId, saved: SavedTab) -> Self {
        let format = FileFormat::for_path(&saved.path);
        let title = saved
            .path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        let view = match (format.kind, saved.view) {
            (FileKind::Markdown | FileKind::NoteBoard, View::Note) => View::Note,
            (FileKind::Html, View::Html) if cfg!(windows) => View::Html,
            (FileKind::Delimited, View::Delimited) => View::Delimited,
            _ => View::Source,
        };
        let restored_draft = saved.restored_draft.map(|source| RestoredDraft {
            identity: saved.path.clone(),
            source,
            original: None,
        });
        let delimited = format.delimiter.map(DelimitedPreview::new);
        Self {
            id,
            path: restored_draft.is_none().then_some(saved.path),
            restored_draft,
            title,
            format,
            view,
            caret: saved.caret,
            preferred_encoding: saved.encoding,
            legacy_utf16: saved.legacy_utf16,
            content: TabContent::Dormant,
            preview: None,
            delimited,
            parked: false,
        }
    }

    pub fn draft(id: TabId, format: FileFormat) -> Self {
        let mut source = SourceEditor::new("");
        source.set_language(format.source_language());
        let note = format
            .kind
            .note()
            .map(Document::empty)
            .map(|document| Note {
                document,
                view: RichView::new(),
                revision: source.revision(),
            });
        Self {
            id,
            path: None,
            restored_draft: None,
            title: format!("未命名.{}", format.kind.extension()),
            format,
            view: default_view(format.kind),
            caret: 0,
            preferred_encoding: None,
            legacy_utf16: None,
            content: TabContent::Ready(Box::new(LoadedTab {
                file: None,
                linked_path: None,
                source,
                note,
                block: None,
                statistics: Default::default(),
                diagram: format.diagram().map(|_| Box::default()),
                save_error: None,
                deferred_markdown: false,
                requested_markdown: None,
            })),
            preview: None,
            delimited: format.delimiter.map(DelimitedPreview::new),
            parked: false,
        }
    }

    pub fn finish_open(&mut self, file: TextFile, text: String) {
        let opened = OpenedTab::from_text(file, text, self.format.kind.note(), false);
        self.install(opened);
    }

    pub fn install(&mut self, opened: OpenedTab) {
        let previous = self.ready().map(|loaded| loaded.source.revision());
        let diagram = self.format.diagram().map(|_| self.ready_mut()
            .and_then(|loaded| loaded.diagram.take()).unwrap_or_default());
        self.delimited = self.format.delimiter.map(DelimitedPreview::new);
        let OpenedTab {
            file,
            linked_path,
            source,
            original_ending,
            document,
            deferred_markdown,
            annotation,
        } = opened;
        if deferred_markdown {
            self.view = View::Source;
        }
        let caret = self
            .legacy_utf16
            .take()
            .map_or(self.caret, |offset| {
                source.char_to_byte(source.utf16_cu_to_char(offset.min(source.len_utf16_cu())))
            })
            .min(source.len_bytes());
        let caret = source.char_to_byte(source.byte_to_char(caret));
        let mut source = SourceEditor::from_rope(source, original_ending);
        if let Some(previous) = previous {
            source.advance_revision_after(previous);
        }
        source.set_language(self.format.source_language());
        source.select_range(caret..caret);
        self.caret = caret;
        let mut note = document.map(|document| Note {
            document,
            view: RichView::new(),
            revision: source.revision(),
        });
        let mut restore_error = None;
        if let (Some(annotation), Some(note)) = (annotation, &mut note) {
            self.view = View::Note;
            restore_error = note.view.restore_annotation(annotation).err();
        }
        self.content = TabContent::Ready(Box::new(LoadedTab {
            file: self.restored_draft.is_none().then_some(file),
            linked_path,
            source,
            note,
            block: None,
            statistics: Default::default(),
            diagram,
            save_error: restore_error,
            deferred_markdown,
            requested_markdown: None,
        }));
    }

    pub(crate) fn install_external(&mut self, opened: OpenedTab, wrap: bool) {
        let Some(loaded) = self.ready() else { return };
        let position = loaded.source.pane_position();
        self.caret = loaded.source.caret();
        let old_note = self.ready_mut().and_then(|loaded| loaded.note.take());
        self.install(opened);
        if let Some(loaded) = self.ready_mut() {
            loaded.source.set_soft_wrap(wrap);
            loaded.source.restore_pane_position(&position);
            if let (Some(old), Some(new)) = (old_note, &mut loaded.note) {
                new.view.inherit_reading(&old.view, &old.document, &new.document);
            }
        }
    }

    pub fn rename_from_save(&mut self, path: PathBuf, file: TextFile) {
        let next = FileFormat::for_path(&path);
        let previous = self.format.kind;
        self.title = path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        self.format = next;
        self.delimited = next.delimiter.map(DelimitedPreview::new);
        self.path = Some(path);
        self.restored_draft = None;
        if previous != next.kind {
            self.view = View::Source;
        }
        if let Some(loaded) = self.ready_mut() {
            loaded.file = Some(file);
            loaded.adapt_diagram(next);
            loaded.source.set_language(next.source_language());
            if previous != next.kind {
                loaded.deferred_markdown = false;
                loaded.requested_markdown = None;
                loaded.note = next.kind.note().map(|format| Note {
                    document: Document::open(format, &loaded.source.text()),
                    view: RichView::new(),
                    revision: loaded.source.revision(),
                });
            }
        }
    }

    pub fn relocate(&mut self, path: PathBuf) {
        let format = FileFormat::for_path(&path);
        let format_changed = self.format.kind != format.kind;
        let parent_changed = path.parent() != self.path.as_deref().and_then(Path::parent);
        self.title = path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        self.path = Some(path.clone());
        self.format = format;
        self.preview = None;
        self.delimited = format.delimiter.map(DelimitedPreview::new);
        if format_changed {
            self.view = default_view(format.kind);
            self.content = TabContent::Dormant;
        } else if let Some(loaded) = self.ready_mut() {
            loaded.adapt_diagram(format);
            loaded.source.set_language(format.source_language());
            if parent_changed && format.kind == FileKind::NoteBoard {
                loaded.linked_path = loaded.note.as_ref()
                    .and_then(|note| note.document.recovery_origin())
                    .and_then(|native| crate::linked_save::linked_path(&path, &native).ok().flatten());
            }
            if let Some(file) = &mut loaded.file {
                file.path = path;
            }
        }
    }

    pub fn ready(&self) -> Option<&LoadedTab> {
        if let TabContent::Ready(loaded) = &self.content {
            Some(loaded)
        } else {
            None
        }
    }

    pub fn ready_mut(&mut self) -> Option<&mut LoadedTab> {
        if let TabContent::Ready(loaded) = &mut self.content {
            Some(loaded)
        } else {
            None
        }
    }

    pub fn dirty(&self) -> bool {
        self.ready().is_some_and(|loaded| {
            self.restored_draft.is_some()
                || loaded.edited()
                || self.pending_annotation()
        })
    }

    pub(crate) fn pending_annotation(&self) -> bool {
        self.ready().and_then(|loaded| loaded.note.as_ref())
            .and_then(|note| note.view.annotation_revision()).is_some()
    }

    pub fn session_path(&self) -> Option<PathBuf> {
        self.path.clone().or_else(|| {
            self.restored_draft
                .as_ref()
                .map(|draft| draft.identity.clone())
        })
    }

    pub fn resource_path(&self) -> Option<&Path> {
        self.path.as_deref().or_else(|| self.restored_draft.as_ref()?.original.as_deref())
    }

    pub fn saved_tab(&self) -> Option<SavedTab> {
        if self.parked || self.restored_draft.as_ref().is_some_and(|draft| {
            crate::recovery::managed(&draft.identity)
        }) {
            return None;
        }
        Some(SavedTab {
            path: self.session_path()?,
            view: self.view,
            caret: self
                .ready()
                .map_or(self.caret, |loaded| loaded.source.caret()),
            encoding: self.preferred_encoding,
            restored_draft: self
                .restored_draft
                .as_ref()
                .map(|draft| draft.source.clone()),
            legacy_utf16: self.legacy_utf16,
        })
    }
}

pub(crate) struct ExternalPositions<'a> {
    old: &'a Rope,
    new: &'a Rope,
    prefix: usize,
    suffix: usize,
}

impl<'a> ExternalPositions<'a> {
    pub(crate) fn new(old: &'a Rope, new: &'a Rope) -> Self {
        let prefix = old
            .bytes()
            .zip(new.bytes())
            .take_while(|(a, b)| a == b)
            .count();
        let remaining = old.len_bytes().min(new.len_bytes()) - prefix;
        let suffix = old.chars_at(old.len_chars()).reversed()
            .zip(new.chars_at(new.len_chars()).reversed())
            .take_while(|(a, b)| a == b)
            .scan(0_usize, |used, (ch, _)| {
                *used += ch.len_utf8();
                (*used <= remaining).then_some(ch.len_utf8())
            })
            .sum();
        Self { old, new, prefix, suffix }
    }

    pub(crate) fn exact(&self, byte: usize) -> Option<usize> {
        let byte = byte.min(self.old.len_bytes());
        if byte < self.prefix || byte == self.prefix && byte == self.old.len_bytes() {
            return Some(byte);
        }
        if self.suffix > 0 && byte >= self.old.len_bytes() - self.suffix {
            return Some(self.new.len_bytes() - (self.old.len_bytes() - byte));
        }
        let line = self.old.byte_to_line(byte);
        let column = byte - self.old.line_to_byte(line);
        let expected = line.min(self.new.len_lines() - 1);
        let anchor = self.old.line(line);
        (0..=120)
            .flat_map(|distance| [expected.checked_sub(distance), expected.checked_add(distance)])
            .flatten()
            .filter(|line| *line < self.new.len_lines())
            .find(|line| self.new.line(*line) == anchor)
            .map(|matched| self.new.line_to_byte(matched) + column)
    }

    pub(crate) fn map(&self, byte: usize) -> usize {
        self.exact(byte).unwrap_or_else(|| {
            let line = self.old.byte_to_line(byte.min(self.old.len_bytes()));
            for distance in 1..=8 {
                for neighbor in [line.checked_sub(distance), line.checked_add(distance)].into_iter().flatten() {
                    if neighbor < self.old.len_lines()
                        && let Some(anchor) = self.exact(self.old.line_to_byte(neighbor))
                    {
                        return anchor;
                    }
                }
            }
            self.new.line_to_byte(line.min(self.new.len_lines() - 1))
        })
    }
}

impl OpenedTab {
    pub fn file_version(&self) -> &TextFile {
        &self.file
    }

    pub(crate) fn source_snapshot(&self) -> &Rope {
        &self.source
    }

    pub fn read_recovery(
        reopen: &crate::recovery::Reopen,
        kind: FileKind,
        threshold: u64,
        maximum: u64,
    ) -> Result<Self, FileReadError> {
        let annotation = reopen.annotation.as_ref().map(|draft| {
            let (_, source) = open_text_bounded(&draft.body, Some(Encoding::Utf8Bom), Some(maximum))?;
            Ok(crate::recovery::RecoveredAnnotation { target: draft.target.clone(), source, caret: draft.caret })
        }).transpose()?;
        let Some(seed) = &reopen.native else {
            let threshold = if annotation.is_some() { u64::MAX } else { threshold };
            let mut opened = Self::read(&reopen.body, kind, Some(Encoding::Utf8Bom), threshold, Some(maximum), |_, _| {})?;
            opened.annotation = annotation;
            return Ok(opened);
        };
        let (file, text) = open_text_bounded(&reopen.body, Some(Encoding::Utf8Bom), Some(maximum))?;
        let (_, disk) = open_text_bounded(seed, Some(Encoding::Utf8Bom), Some(maximum))?;
        let mut document = Document::open(Format::NoteBoard, &disk);
        document.sync_source(&text).map_err(|error| FileReadError::Io(error.to_string()))?;
        let original_ending = LineEnding::detect(&text);
        Ok(Self {
            file,
            linked_path: None,
            source: Rope::from_str(&text),
            original_ending,
            document: Some(document),
            deferred_markdown: false,
            annotation,
        })
    }

    pub fn read(
        path: &Path,
        kind: FileKind,
        encoding: Option<Encoding>,
        threshold: u64,
        limit: Option<u64>,
        inspect_native: impl FnOnce(&TextFile, &str),
    ) -> Result<Self, FileReadError> {
        let large_markdown = kind == FileKind::Markdown
            && limit.is_none_or(|limit| limit > threshold)
            && path.metadata().is_ok_and(|meta| meta.len() > threshold);
        if let Some(format) = kind.note()
            && !large_markdown
        {
            let (file, text) = open_text_bounded(path, encoding, limit)?;
            if format == Format::NoteBoard {
                inspect_native(&file, &text);
            }
            let deferred = format == Format::Markdown && file.raw_len() > threshold;
            return Ok(Self::from_text(
                file,
                text,
                (!deferred).then_some(format),
                deferred,
            ));
        }
        let (file, text) = open_text_rope(path, encoding, limit)?;
        let deferred = kind == FileKind::Markdown && file.raw_len() > threshold;
        if kind == FileKind::Markdown && !deferred {
            return Ok(Self::from_text(
                file,
                text.to_string(),
                Some(Format::Markdown),
                false,
            ));
        }
        let original_ending = LineEnding::detect_rope(&text);
        Ok(Self {
            file,
            linked_path: None,
            source: text,
            original_ending,
            document: None,
            deferred_markdown: deferred,
            annotation: None,
        })
    }

    fn from_text(
        file: TextFile,
        text: String,
        format: Option<Format>,
        deferred_markdown: bool,
    ) -> Self {
        let original_ending = LineEnding::detect(&text);
        let linked_path = (format == Some(Format::NoteBoard))
            .then(|| crate::linked_save::linked_path(&file.path, &text).ok().flatten())
            .flatten();
        let document = format.map(|format| Document::open(format, &text));
        let source = Rope::from_str(document.as_ref().map_or(text.as_str(), Document::source));
        Self {
            file,
            linked_path,
            source,
            original_ending,
            document,
            deferred_markdown,
            annotation: None,
        }
    }
}

impl LoadedTab {
    fn adapt_diagram(&mut self, format: FileFormat) {
        if format.diagram().is_some() {
            self.diagram.get_or_insert_with(Box::default);
        } else {
            self.diagram = None;
        }
    }

    pub(crate) fn edited(&self) -> bool {
        !self.source.is_saved()
            || self.block.as_ref().is_some_and(|block| !block.source.is_saved())
            || self.pending_source_edit()
    }

    pub fn awaiting_markdown(&self) -> bool {
        self.deferred_markdown && self.note.is_none()
    }

    pub fn request_markdown_layout(&mut self) -> Option<(u64, Rope)> {
        let revision = self.source.revision();
        if self.awaiting_markdown() && self.requested_markdown != Some(revision) {
            self.requested_markdown = Some(revision);
            return Some((revision, self.source.text_rope().clone()));
        }
        None
    }

    pub fn finish_markdown_layout(&mut self, revision: u64, document: Document) {
        if self.requested_markdown == Some(revision) {
            self.requested_markdown = None;
            if self.awaiting_markdown() && self.source.revision() == revision {
                self.note = Some(Note {
                    document,
                    view: RichView::new(),
                    revision,
                });
            }
        }
    }
    pub fn sync_note(&mut self) -> Result<(), String> {
        if let Some(note) = &mut self.note {
            let revision = self.source.revision();
            if revision != note.revision {
                note.document
                    .sync_source(&self.source.text())
                    .map_err(|error| error.to_string())?;
                note.revision = revision;
            }
        }
        Ok(())
    }

    pub fn save_text(&mut self) -> Result<String, String> {
        if self.block.is_some() || self.pending_source_edit() {
            self.finish_block_edit()?;
        }
        self.sync_note()?;
        let text = if let Some(note) = &self.note {
            note.document
                .try_serialize()
                .map_err(|error| error.to_string())?
        } else {
            self.source.text()
        };
        Ok(match self.source.output_line_ending() {
            Some(ending) => ending.normalize(&text),
            None => text,
        })
    }

    pub fn open_block(&mut self, range: Range<usize>, text: &str, language: &str) {
        let mut source = SourceEditor::new(text);
        source.set_language(language);
        source.set_soft_wrap(self.source.soft_wrap());
        self.block = Some(BlockDraft {
            range,
            source,
            focus: true,
        });
    }

    pub fn apply_block(&mut self) -> Option<(Range<usize>, usize)> {
        let block = self.block.take().filter(|block| !block.source.is_saved())?;
        let text = block.source.text();
        self.source
            .replace(block.range.clone(), &text)
            .then_some((block.range, text.len()))
    }

    pub fn mark_saved(&mut self) {
        self.source.mark_saved();
        if let Some(note) = &mut self.note {
            note.document.mark_saved();
        }
    }
}

pub(crate) fn default_view(kind: FileKind) -> View {
    match kind {
        FileKind::Markdown | FileKind::NoteBoard => View::Note,
        FileKind::Html if cfg!(windows) => View::Html,
        FileKind::Delimited => View::Delimited,
        _ => View::Source,
    }
}
