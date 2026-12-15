use std::{collections::HashSet, io, path::PathBuf};

use cpui::Ui;
use noteboard_workspace::{Encoding, TextFile};

use super::{Desktop, Work};
use crate::{format::FileKind, session::View, tab::TabId};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum EncodingAction {
    Reopen,
    Save,
}

#[derive(Default)]
pub(crate) struct SourceFormats {
    pub choice: Option<(TabId, EncodingAction)>,
    pub confirm_reopen: Option<DecodeRequest>,
    reading: HashSet<TabId>,
}

pub(crate) struct DecodeRequest {
    pub id: TabId,
    pub path: PathBuf,
    pub encoding: Encoding,
    revision: u64,
}

impl SourceFormats {
    pub(super) fn is_reading(&self, id: TabId) -> bool {
        self.reading.contains(&id)
            || self.choice.is_some_and(|(tab, _)| tab == id)
            || self.confirm_reopen.as_ref().is_some_and(|request| request.id == id)
    }
}

impl Desktop {
    pub(crate) fn can_edit_source_format(&mut self, id: TabId, require_write: bool) -> bool {
        if self.files.busy
            || self.saving.contains(&id)
            || self.save_dialog.is_some()
            || self.quitting
        {
            return false;
        }
        let Some(tab) = self.tab(id).filter(|tab| !tab.parked) else {
            return false;
        };
        let Some(loaded) = tab.ready() else {
            return false;
        };
        if loaded.source.is_composing()
            || loaded.block.as_ref().is_some_and(|block| block.source.is_composing())
        {
            return false;
        }
        if require_write
            && tab.path.as_ref().is_some_and(|path| {
                path.metadata()
                    .is_ok_and(|metadata| metadata.permissions().readonly())
            })
        {
            self.report("文件是只读的。", true);
            return false;
        }
        self.commit_editor_input(id)
    }

    pub(crate) fn choose_encoding(
        &mut self,
        id: TabId,
        action: EncodingAction,
        encoding: Encoding,
        ui: &mut Ui<'_>,
    ) {
        if !self.can_edit_source_format(id, action == EncodingAction::Save) {
            return;
        }
        if action == EncodingAction::Save {
            self.save_text_with_encoding(id, None, Some(encoding), ui);
            return;
        }
        let Some(tab) = self.tab(id) else { return };
        let Some(path) = tab.path.clone() else { return };
        if self.source_formats.reading.contains(&id) {
            return;
        }
        let Some(loaded) = tab.ready() else { return };
        let request = DecodeRequest {
            id,
            path,
            encoding,
            revision: loaded.source.revision(),
        };
        if tab.dirty() {
            self.source_formats.confirm_reopen = Some(request);
        } else {
            self.reopen_encoded(request, ui);
        }
    }

    fn valid_decode_request(&self, request: &DecodeRequest) -> bool {
        !self.saving.contains(&request.id)
            && self.tab(request.id).is_some_and(|tab| {
                !tab.parked
                    && tab.path.as_ref() == Some(&request.path)
                    && tab.ready().is_some_and(|loaded| {
                        loaded.block.is_none()
                            && !loaded.source.is_composing()
                            && loaded.source.revision() == request.revision
                    })
            })
    }

    pub(crate) fn reopen_encoded(&mut self, request: DecodeRequest, ui: &Ui<'_>) {
        if !self.valid_decode_request(&request) || self.files.busy {
            self.report("文档已变化，请再次选择编码重新打开。", false);
            return;
        }
        if self.source_formats.reading.insert(request.id) {
            self.queue(Work::Redecode(request), ui);
        }
    }

    pub(super) fn finish_redecode(
        &mut self,
        request: DecodeRequest,
        result: io::Result<(TextFile, String)>,
    ) {
        self.source_formats.reading.remove(&request.id);
        if !self.valid_decode_request(&request) {
            if self.tab(request.id).is_some() {
                self.report("文档已变化，请再次选择编码重新打开。", false);
            }
            return;
        }
        let (file, text) = match result {
            Ok(opened) => opened,
            Err(error) => {
                self.report(format!("重新打开失败：{error}"), true);
                return;
            }
        };
        let tab = self.tab_mut(request.id).expect("validated open tab");
        if tab.format.kind == FileKind::NoteBoard
            && text
                .lines()
                .next()
                .map(|line| line.trim_start_matches('\u{feff}'))
                != Some("#!noteboard 1")
        {
            self.report("所选编码读出的内容缺少有效的 NoteBoard 文档头。", true);
            return;
        }
        let source = &tab.ready().expect("validated loaded tab").source;
        let (language, indentation, wrap) = (
            source.language().to_owned(),
            source.indentation(),
            source.soft_wrap(),
        );
        tab.caret = source.caret();
        let label = file.encoding_label();
        tab.preferred_encoding = Some(file.encoding());
        tab.finish_open(file, text);
        if let Some(loaded) = tab.ready_mut() {
            loaded.source.set_language(&language);
            loaded.source.set_indentation(indentation);
            loaded.source.set_soft_wrap(wrap);
        }
        self.report(format!("已使用 {label} 重新打开"), false);
        if self.active == Some(request.id)
            && self
                .active_tab()
                .is_some_and(|tab| tab.view == View::Source)
        {
            self.focus_editor = true;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{format::FileFormat, source::LineEnding, tab::Tab};
    use noteboard_workspace::open_text_with_encoding;

    #[test]
    fn encoding_save_preserves_conflicting_files_and_rejects_lossy_output() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("encoded.txt");
        let mut file = TextFile::create_new_as_encoding(&path, "中文", Encoding::Utf16Le).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"\xff\xfe\x2d\x4e\x87\x65");
        let (_, source) = open_text_with_encoding(&path, Encoding::Utf16Le).unwrap();
        assert_eq!(source, "中文");

        let invalid = dir.path().join("lossy.txt");
        assert!(TextFile::create_new_as_encoding(&invalid, "中文", Encoding::Windows1252).is_err());
        assert!(!invalid.exists());
        assert!(
            file.save_as_encoding("中文", Encoding::Windows1252)
                .is_err()
        );
        assert_eq!(file.encoding(), Encoding::Utf16Le);
        std::fs::write(&path, "外部修改").unwrap();
        assert!(file.save_as_encoding("新正文", Encoding::Utf8).is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "外部修改");
    }

    #[test]
    fn failed_or_stale_redecode_keeps_the_open_document() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("draft.txt");
        let file = TextFile::create_new(&path, "磁盘").unwrap();
        let path = file.path.clone();
        let mut tab = Tab::draft(1, FileFormat::draft(FileKind::Source));
        tab.path = Some(path.clone());
        tab.finish_open(file, "磁盘".into());
        let mut desktop = Desktop::new(Vec::new(), false);
        desktop.active = Some(1);
        desktop.tabs.push(tab);
        let request = |revision| DecodeRequest {
            id: 1,
            path: path.clone(),
            encoding: Encoding::Utf8,
            revision,
        };

        desktop.finish_redecode(request(0), Err(io::Error::other("解码失败")));
        let editor = &mut desktop.tab_mut(1).unwrap().ready_mut().unwrap().source;
        assert_eq!(editor.text(), "磁盘");
        assert!(editor.replace(0..0, "未保存"));
        let result = open_text_with_encoding(&path, Encoding::Utf8);
        desktop.finish_redecode(request(0), result);
        assert_eq!(
            desktop.tab(1).unwrap().ready().unwrap().source.text(),
            "未保存磁盘"
        );
        assert!(desktop.tab(1).unwrap().dirty());
    }

    #[test]
    fn native_line_ending_change_reaches_the_serialized_container() {
        let mut tab = Tab::draft(1, FileFormat::draft(FileKind::NoteBoard));
        let loaded = tab.ready_mut().unwrap();
        assert_eq!(loaded.source.language(), "noteboard");
        assert!(loaded.source.convert_line_ending(LineEnding::Crlf));
        assert_eq!(loaded.save_text().unwrap(), "#!noteboard 1\r\n");
        assert!(loaded.source.undo());
        assert_eq!(loaded.save_text().unwrap(), "#!noteboard 1\n");
    }
}
