use cpui::IconName;
use noteboard_document::Format;
use noteboard_office::Delimiter;
use serde::Deserialize;
use std::{path::Path, sync::OnceLock};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum FileKind {
    Markdown,
    NoteBoard,
    Html,
    Delimited,
    Source,
    Specialty,
    External,
}

#[derive(Clone, Copy)]
pub(crate) struct FileFormat {
    pub kind: FileKind,
    pub language: &'static str,
    pub delimiter: Option<Delimiter>,
    prose: bool,
}

const PLAIN: FileFormat = FileFormat {
    kind: FileKind::Source,
    language: "plaintext",
    delimiter: None,
    prose: true,
};

#[derive(Deserialize)]
struct CatalogEntry {
    kind: String,
    language: String,
    preview: Option<String>,
    delimiter: Option<String>,
    #[serde(default)]
    extensions: Vec<String>,
    #[serde(default)]
    filenames: Vec<String>,
    #[serde(default)]
    prefixes: Vec<String>,
}

impl FileFormat {
    pub fn diagram(self) -> Option<&'static str> {
        match (self.kind, self.language) {
            (FileKind::Source, kind @ ("mermaid" | "plantuml" | "infographic")) => Some(kind),
            _ => None,
        }
    }

    pub fn is_code(self, language: &str) -> bool {
        match self.kind {
            FileKind::Source => !self.prose || language != "plaintext",
            FileKind::Html | FileKind::Delimited => true,
            _ => false,
        }
    }

    pub fn source_language(self) -> &'static str {
        if self.kind == FileKind::NoteBoard {
            "noteboard"
        } else {
            self.language
        }
    }

    pub fn for_path(path: &Path) -> Self {
        static CATALOG: OnceLock<Vec<CatalogEntry>> = OnceLock::new();
        let catalog = CATALOG.get_or_init(|| {
            serde_json::from_str(include_str!("../../../../src/core/fileFormats.json"))
                .expect("valid shared file format catalog")
        });
        let name = path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .to_lowercase();
        let extension = name
            .rsplit_once('.')
            .map(|(_, suffix)| suffix)
            .unwrap_or("");
        let entry = catalog
            .iter()
            .find(|entry| entry.filenames.contains(&name))
            .or_else(|| {
                catalog
                    .iter()
                    .flat_map(|entry| entry.prefixes.iter().map(move |prefix| (prefix, entry)))
                    .filter(|(prefix, _)| name.starts_with(prefix.as_str()))
                    .max_by_key(|(prefix, _)| prefix.len())
                    .map(|(_, entry)| entry)
            })
            .or_else(|| {
                catalog
                    .iter()
                    .find(|entry| entry.extensions.iter().any(|ext| ext == extension))
            });
        let Some(entry) = entry else { return PLAIN };
        let kind = match (entry.kind.as_str(), entry.preview.as_deref()) {
            ("markdown", _) => FileKind::Markdown,
            ("noteboard", _) => FileKind::NoteBoard,
            ("code", Some("html")) => FileKind::Html,
            ("code", Some("delimited")) => FileKind::Delimited,
            ("code", _) => FileKind::Source,
            ("board" | "drawio" | "mindmap" | "bitable", _) if cfg!(windows) => FileKind::Specialty,
            _ => FileKind::External,
        };
        Self {
            kind,
            language: &entry.language,
            delimiter: entry.delimiter.as_deref().and_then(Delimiter::from_marker),
            prose: entry.language == "plaintext"
                && (matches!(extension, "txt" | "text")
                    || matches!(name.as_str(), "license" | "licence" | "copying" | "authors")),
        }
    }

    pub fn draft(kind: FileKind) -> Self {
        let language = if kind == FileKind::Markdown {
            "markdown"
        } else {
            "plaintext"
        };
        Self {
            kind,
            language,
            delimiter: (kind == FileKind::Delimited).then_some(Delimiter::Comma),
            prose: kind == FileKind::Source,
        }
    }
}

impl FileKind {
    pub fn note(self) -> Option<Format> {
        match self {
            Self::Markdown => Some(Format::Markdown),
            Self::NoteBoard => Some(Format::NoteBoard),
            _ => None,
        }
    }

    pub fn extension(self) -> &'static str {
        match self {
            Self::Markdown => "md",
            Self::NoteBoard => "nb",
            Self::Html => "html",
            Self::Delimited => "csv",
            _ => "txt",
        }
    }

    pub fn icon(self) -> IconName {
        match self {
            Self::NoteBoard => IconName::FileText,
            Self::Markdown => IconName::FileText,
            Self::Source | Self::Html => IconName::Code,
            Self::Delimited => IconName::Table,
            Self::Specialty | Self::External => IconName::File,
        }
    }
}
