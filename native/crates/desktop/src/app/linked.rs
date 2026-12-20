use super::{Desktop, LinkedIssue, LinkedUpdate, Tab, TabId};
use crate::linked_save::LinkState;
use cpui::Ui;
use std::io;

const LINKED_DIALOG: &str = "linked-markdown-conflict";

enum Action {
    Review,
    Unlink,
    Close,
}

impl Desktop {
    pub(super) fn linked_peer_busy(&self, id: TabId, path: &std::path::Path) -> bool {
        self.tabs.iter().any(|tab| {
            tab.id != id && tab.path.as_deref().is_some_and(|peer| super::external::same_path(path, peer))
                && (tab.dirty() || self.saving.contains(&tab.id) || tab.ready().is_some_and(|loaded| {
                    loaded.source.is_composing() || loaded.note.as_ref().is_some_and(|note| note.view.external_input_pending())
                }))
        })
    }

    pub(super) fn finish_linked_open(
        &mut self,
        id: TabId,
        update: io::Result<Option<LinkedUpdate>>,
    ) -> bool {
        match update {
            Ok(Some(update)) => {
                if let Some(path) = update.path().filter(|path| self.linked_peer_busy(id, path)) {
                    self.linked_issues.insert(id, LinkedIssue {
                        path: path.to_owned(),
                        message: "请先处理关联 Markdown 标签中未保存的修改。".into(),
                    });
                    self.external.recheck(id);
                    return false;
                }
                let Some(loaded) = self.tab_mut(id).and_then(Tab::ready_mut) else {
                    return false;
                };
                let position = loaded.source.pane_position();
                let state = update.state.clone();
                loaded.source.apply_linked_update(update);
                loaded.source.restore_pane_position(&position);
                if let Err(error) = loaded.sync_note() {
                    loaded.save_error = Some(error);
                    return false;
                }
                loaded.mark_saved();
                self.observed_link_update.insert(id, state);
                true
            }
            Ok(None) => true,
            Err(error) => {
                self.observe_link_error(id, &error);
                false
            }
        }
    }

    pub(super) fn observe_link_error(&mut self, id: TabId, error: &io::Error) {
        let Some(issue) = error
            .get_ref()
            .and_then(|err| err.downcast_ref::<LinkedIssue>())
        else {
            return;
        };
        self.linked_issues.insert(id, issue.clone());
    }

    pub(super) fn clear_link_issue(&mut self, id: TabId) {
        self.linked_issues.remove(&id);
        if self.linked_prompt == Some(id) {
            self.linked_prompt = None;
        }
    }

    pub(crate) fn linked_dialog(&mut self, ui: &mut Ui<'_>) -> bool {
        let Some(id) = self.linked_prompt else {
            return false;
        };
        let Some(issue) = self.linked_issues.get(&id) else {
            self.linked_prompt = None;
            ui.close_dialog(LINKED_DIALOG);
            return false;
        };
        if !ui.is_dialog_open(LINKED_DIALOG) {
            ui.open_dialog(LINKED_DIALOG);
        }
        let mut action = None;
        ui.dialog(LINKED_DIALOG)
            .title("处理关联 Markdown")
            .children(|ui| {
                ui.text(&issue.message).w_fill();
                ui.text(issue.path.to_string_lossy()).muted().w_fill();
                ui.row().gap(8.).children(|ui| {
                    if ui.button("查看 Markdown").outline().clicked() {
                        action = Some(Action::Review);
                    }
                    if ui.button("继续编辑").ghost().clicked() {
                        action = Some(Action::Close);
                    }
                });
                ui.row().gap(8.).children(|ui| {
                    if ui.button("解除关联").outline().clicked() {
                        action = Some(Action::Unlink);
                    }
                });
            });
        if action.is_none() && ui.is_dialog_open(LINKED_DIALOG) {
            return true;
        }
        let issue = issue.clone();
        self.linked_prompt = None;
        ui.close_dialog(LINKED_DIALOG);
        match action.unwrap_or(Action::Close) {
            Action::Review => self.open_file(&issue.path, ui),
            Action::Unlink => {
                self.apply_link_choice(id, LinkState::Unlinked);
                self.clear_link_issue(id);
                self.report("已解除关联，保存后仅更新 NB 文件。", false);
            }
            Action::Close => {}
        }
        true
    }

    fn apply_link_choice(&mut self, id: TabId, state: LinkState) {
        if let Some(loaded) = self.tab_mut(id).and_then(Tab::ready_mut) {
            loaded.source.apply_linked_update(LinkedUpdate {
                patch: None,
                state,
                changed_blocks: 0,
            });
        }
    }

    pub(super) fn confirm_linked_overwrite(&mut self, id: TabId, version: noteboard_workspace::TextFile, source: &ropey::Rope) {
        self.apply_link_choice(id, LinkState::confirm_overwrite(version, &source.to_string()));
    }
}
