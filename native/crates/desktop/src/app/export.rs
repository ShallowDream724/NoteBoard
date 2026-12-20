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
        let id = self.next_tab_id();
        let title = format!("{} · {}", intent.title(), request.title);
        self.tabs.push(Tab::specialty_tab(id, title));
        self.specialties.prints.insert(id, request);
        self.activate(id, ui);
    }

    pub(super) fn finish_export(&mut self, export: ExportResult, open: bool, ui: &Ui<'_>) {
        let path = export.path;
        let opened = open
            && self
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
    use crate::{
        app::{
            CloseTarget,
            panes::{DragTab, Side},
        },
        format::FileFormat,
        session::View,
    };
    use cpui::{App, Context, Offscreen, Theme};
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

    #[test]
    fn closing_print_preview_returns_to_its_source_without_switching_another_pane() {
        struct Workspace(Option<Desktop>);

        impl App for Workspace {
            fn ui(&mut self, ui: &mut Ui<'_>) {
                // CPUI can repeat a layout pass in the same frame.
                let Some(mut desktop) = self.0.take() else { return };
                let mut add_tab = |kind| {
                    let id = desktop.next_tab_id();
                    let mut tab = Tab::draft(id, FileFormat::draft(kind));
                    tab.view = View::Source;
                    let source = &mut tab.ready_mut().unwrap().source;
                    source.replace(0..0, "synthetic document");
                    source.select_range(2..7);
                    desktop.tabs.push(tab);
                    id
                };
                let origin = add_tab(FileKind::Markdown);
                let neighbor = add_tab(FileKind::Source);
                let other = add_tab(FileKind::Source);
                desktop.activate(origin, ui);
                let origin_group = desktop.panes.active;
                desktop.split_tab(
                    DragTab(origin_group, other),
                    origin_group,
                    Side::Right,
                    false,
                    ui,
                );
                let other_group = desktop.activation_group(other);
                assert_ne!(origin_group, other_group);

                desktop.export_document(ExportIntent::Print, ui);
                let preview = desktop.active.unwrap();
                assert!(desktop.panes.tabs(origin_group).ends_with(&[origin, neighbor, preview]));
                desktop.request_close(CloseTarget::Tab(preview), ui);
                assert_eq!(desktop.active, Some(origin));
                assert_eq!(desktop.panes.active, origin_group);
                assert!(desktop.focus_editor);
                let source = &desktop.tab(origin).unwrap().ready().unwrap().source;
                assert_eq!(source.selection(), 2..7);

                desktop.export_document(ExportIntent::Print, ui);
                let preview = desktop.active.unwrap();
                desktop.activate(other, ui);
                desktop.request_close(CloseTarget::Tab(preview), ui);
                assert_eq!(desktop.active, Some(other));
                assert_eq!(desktop.panes.active, other_group);
                assert!(desktop.tab(preview).is_none());
            }
        }

        let mut context = Context::new(Theme::light());
        let mut target = Offscreen::new(320., 240., 1.).unwrap();
        context.frame(&mut target, &mut Workspace(Some(Desktop::new(Vec::new(), false))));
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
        origin: tab.id,
        title: tab.title.clone(),
        path: tab.resource_path().map(Path::to_owned),
        kind,
        source,
    })
}
