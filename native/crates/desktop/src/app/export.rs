use std::path::Path;

use cpui::Ui;
use noteboard_web_surface::{ExportResult, PrintKind};

use super::Desktop;
use crate::{format::FileKind, specialty::PrintRequest, tab::Tab};

#[derive(Clone, Copy)]
pub(crate) enum ExportIntent {
    Document,
    Print,
}

impl ExportIntent {
    fn title(self) -> &'static str {
        match self {
            Self::Document => "导出文档",
            Self::Print => "打印预览",
        }
    }
}

impl Desktop {
    pub(crate) fn can_export_document(&self) -> bool {
        self.active_tab().is_some_and(|tab| {
            tab.format.kind.note().is_some()
                && tab.ready().is_some()
                && !self.saving.contains(&tab.id)
        })
    }

    pub(crate) fn export_document(&mut self, intent: ExportIntent, ui: &Ui<'_>) {
        let Some(tab) = self.active_tab().filter(|_| self.can_export_document()) else {
            return;
        };
        let request = match snapshot(tab) {
            Ok(snapshot) => snapshot,
            Err(error) => {
                self.report(format!("无法打开{}：{error}", intent.title()), true);
                return;
            }
        };
        let id = self.next_id;
        self.next_id += 1;
        let title = format!("{} · {}", intent.title(), request.title);
        self.tabs.push(Tab::specialty_tab(id, title));
        self.specialties.prints.insert(id, request);
        self.activate(id, ui);
    }

    pub(super) fn finish_export(&mut self, export: ExportResult, ui: &Ui<'_>) {
        let path = export.path;
        let opened = self
            .register_file(&path)
            .map(|id| self.activate(id, ui))
            .is_some();
        self.refresh_tree(ui);
        let name = path
            .file_name()
            .unwrap_or(path.as_os_str())
            .to_string_lossy();
        let mut message = format!("已导出 {name}");
        if !opened {
            message.push_str(" · 可在保存位置打开");
        }
        if let Some(warnings) = export.warnings {
            message.push_str(" · ");
            message.push_str(&warnings);
        }
        self.report(message, false);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::format::FileFormat;
    use noteboard_document::{Document, Format};

    #[test]
    fn native_export_includes_uncommitted_code_without_editing_the_note() {
        let mut tab = Tab::draft(1, FileFormat::draft(FileKind::NoteBoard));
        let loaded = tab.ready_mut().unwrap();
        let source = "```text\nbefore\n```\n\nOutsideSelection";
        assert!(loaded.source.replace(0..0, source));
        let start = source.find("before").unwrap();
        loaded.open_block(start..start + 6, "before", "text");
        let block = loaded.block.as_mut().unwrap();
        assert!(block.source.replace(0..6, "UnsavedCodeDraft"));

        let captured = snapshot(&tab).unwrap();
        assert_eq!(captured.kind, PrintKind::Noteboard);
        let materialized = Document::open(Format::NoteBoard, &captured.source);
        assert!(
            materialized
                .source()
                .contains("```text\nUnsavedCodeDraft\n```")
        );
        assert!(materialized.source().contains("OutsideSelection"));
        let loaded = tab.ready().unwrap();
        assert_eq!(loaded.source.text(), source);
        assert_eq!(
            loaded.block.as_ref().unwrap().source.text(),
            "UnsavedCodeDraft"
        );
    }
}

fn snapshot(tab: &Tab) -> Result<PrintRequest, String> {
    let loaded = tab.ready().ok_or("当前笔记仍在加载")?;
    let mut source = loaded.source.text();
    if let Some(block) = loaded
        .block
        .as_ref()
        .filter(|block| !block.source.is_saved())
    {
        source
            .get(block.range.clone())
            .ok_or("无法读取当前代码块")?;
        source.replace_range(block.range.clone(), &block.source.text());
    }
    let kind = match tab.format.kind {
        FileKind::Markdown => PrintKind::Markdown,
        FileKind::NoteBoard => {
            let note = loaded.note.as_ref().ok_or("当前笔记无法读取")?;
            source = note
                .document
                .serialize_source(&source)
                .map_err(|error| error.to_string())?;
            PrintKind::Noteboard
        }
        _ => return Err("当前文件不支持导出".into()),
    };
    Ok(PrintRequest {
        title: tab.title.clone(),
        path: tab.resource_path().map(Path::to_owned),
        kind,
        source,
    })
}
