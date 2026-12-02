use super::{Desktop, LinkedIssue, LinkedUpdate, Tab, TabId};
use crate::linked_save::LinkState;
use cpui::Ui;
use std::io;

const LINKED_DIALOG: &str = "linked-markdown-conflict";

enum Action {
    Review,
    Overwrite,
    Unlink,
    Close,
}

impl Desktop {
    pub(super) fn finish_linked_open(
        &mut self,
        id: TabId,
        update: io::Result<Option<LinkedUpdate>>,
    ) {
        match update {
            Ok(Some(update)) => {
                if update.path().is_some_and(|path| {
                    self.tabs.iter().any(|tab| {
                        tab.path.as_deref() == Some(path)
                            && (tab.dirty()
                                || self.saving.contains(&tab.id)
                                || tab
                                    .ready()
                                    .is_some_and(|loaded| loaded.source.is_composing()))
                    })
                }) {
                    self.report("关联 Markdown 有未保存的修改，请先处理该标签。", true);
                    return;
                }
                let Some(loaded) = self.tab_mut(id).and_then(Tab::ready_mut) else {
                    return;
                };
                let changed = update.changed_blocks;
                let state = update.state.clone();
                loaded.source.apply_linked_update(update);
                self.observed_link_update.insert(id, state);
                if changed > 0 {
                    self.report(
                        format!("已合并关联 Markdown 的 {changed} 处修改，保存后将更新两份文件。"),
                        false,
                    );
                }
            }
            Ok(None) => {}
            Err(error) => {
                self.report(error.to_string(), true);
                self.report_link_error(id, &error);
            }
        }
    }

    pub(super) fn report_link_error(&mut self, id: TabId, error: &io::Error) {
        let Some(issue) = error
            .get_ref()
            .and_then(|err| err.downcast_ref::<LinkedIssue>())
        else {
            return;
        };
        self.linked_issues.insert(id, issue.clone());
        if self.active == Some(id) {
            self.linked_prompt = Some(id);
        }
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
                    if ui
                        .button("保留 NB，更新 Markdown")
                        .primary()
                        .disabled(issue.hash.is_none())
                        .clicked()
                    {
                        action = Some(Action::Overwrite);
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
            Action::Overwrite => {
                if let Some(state) = issue.overwrite() {
                    self.apply_link_choice(id, state);
                    self.save(id, None, ui);
                }
            }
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
}
