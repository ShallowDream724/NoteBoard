use crate::{
    file_preview::FilePreview,
    format::{FileFormat, FileKind},
    office::DelimitedPreview,
    rich::RichView,
    session::{SavedTab, View},
    source::{LineEnding, SourceEditor},
};
use noteboard_document::Document;
use noteboard_workspace::TextFile;
use std::{ops::Range, path::PathBuf};

pub(crate) type TabId = u64;

pub(crate) struct Tab {
    pub id: TabId,
    pub path: Option<PathBuf>,
    pub restored_draft: Option<RestoredDraft>,
    pub title: String,
    pub format: FileFormat,
    pub view: View,
    pub caret: usize,
    legacy_utf16: Option<usize>,
    pub content: TabContent,
    pub preview: Option<FilePreview>,
    pub delimited: Option<DelimitedPreview>,
    pub parked: bool,
}

pub(crate) struct RestoredDraft {
    pub identity: PathBuf,
    pub source: PathBuf,
}

pub(crate) enum TabContent {
    Dormant,
    Loading,
    Failed(String),
    Ready(Box<LoadedTab>),
}

pub(crate) struct LoadedTab {
    pub file: Option<TextFile>,
    pub source: SourceEditor,
    pub note: Option<Note>,
    pub block: Option<BlockDraft>,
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
    #[cfg(windows)]
    pub fn print_preview(id: TabId, title: &str) -> Self {
        Self::specialty_tab(id, format!("打印预览 · {title}"))
    }

    #[cfg(windows)]
    pub(crate) fn image_editor(id: TabId, title: &str) -> Self {
        Self::specialty_tab(id, format!("编辑图片 · {title}"))
    }

    #[cfg(windows)]
    fn specialty_tab(id: TabId, title: String) -> Self {
        Self {
            id,
            path: None,
            restored_draft: None,
            title,
            format: FileFormat::draft(FileKind::Specialty),
            view: View::Source,
            caret: 0,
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
            legacy_utf16: None,
            content: TabContent::Ready(Box::new(LoadedTab {
                file: None,
                source,
                note,
                block: None,
            })),
            preview: None,
            delimited: format.delimiter.map(DelimitedPreview::new),
            parked: false,
        }
    }

    pub fn finish_open(&mut self, file: TextFile, text: String) {
        self.delimited = self.format.delimiter.map(DelimitedPreview::new);
        let document = self
            .format
            .kind
            .note()
            .map(|format| Document::open(format, &text));
        let mut source =
            SourceEditor::new(document.as_ref().map_or(text.as_str(), Document::source));
        source.initial_line_ending(LineEnding::detect(&text));
        source.set_language(self.format.source_language());
        let editing_source = document.as_ref().map_or(text.as_str(), Document::source);
        let mut caret = self
            .legacy_utf16
            .take()
            .map_or(self.caret, |offset| {
                crate::session_legacy::byte_from_utf16(editing_source, offset)
            })
            .min(editing_source.len());
        while !editing_source.is_char_boundary(caret) {
            caret -= 1;
        }
        source.select_range(caret..caret);
        self.caret = caret;
        let note = document.map(|document| Note {
            document,
            view: RichView::new(),
            revision: source.revision(),
        });
        self.content = TabContent::Ready(Box::new(LoadedTab {
            file: self.restored_draft.is_none().then_some(file),
            source,
            note,
            block: None,
        }));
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
            loaded.source.set_language(next.source_language());
            if previous != next.kind {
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
            loaded.source.set_language(format.source_language());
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
                || !loaded.source.is_saved()
                || loaded
                    .block
                    .as_ref()
                    .is_some_and(|block| !block.source.is_saved())
        })
    }

    pub fn session_path(&self) -> Option<PathBuf> {
        self.path.clone().or_else(|| {
            self.restored_draft
                .as_ref()
                .map(|draft| draft.identity.clone())
        })
    }

    pub fn saved_tab(&self) -> Option<SavedTab> {
        if self.parked {
            return None;
        }
        Some(SavedTab {
            path: self.session_path()?,
            view: self.view,
            caret: self
                .ready()
                .map_or(self.caret, |loaded| loaded.source.caret()),
            restored_draft: self
                .restored_draft
                .as_ref()
                .map(|draft| draft.source.clone()),
            legacy_utf16: self.legacy_utf16,
        })
    }
}

impl LoadedTab {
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
        self.apply_block();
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
