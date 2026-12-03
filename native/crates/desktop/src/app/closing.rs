use super::{CloseTarget, Desktop};
use crate::{
    recovery::Revision,
    tab::{Tab, TabId},
};
use cpui::Ui;
use std::collections::HashMap;

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub(crate) struct DirtyDocument {
    pub id: TabId,
    revision: Revision,
}

pub(crate) struct CloseReview {
    pub target: CloseTarget,
    pub documents: Vec<DirtyDocument>,
    pub updated: bool,
}

impl CloseReview {
    pub(crate) fn annotation_tab(&self) -> Option<TabId> {
        self.documents
            .iter()
            .find(|document| document.revision.annotation.is_some())
            .map(|document| document.id)
    }
}

pub(super) struct ClosingSave {
    review: CloseReview,
    id: TabId,
}

pub(super) struct StagingClose {
    review: CloseReview,
    pending: HashMap<TabId, u64>,
}

impl Desktop {
    pub fn review_close_request(&mut self, target: CloseTarget) -> bool {
        if matches!(target, CloseTarget::Window) && self.update_prevents_ordinary_close() {
            return false;
        }
        if self.staging_close.is_some() {
            return false;
        }
        #[cfg(windows)]
        if matches!(target, CloseTarget::Window) && self.specialties.closing_window {
            return false;
        }
        if self.close_blocked(target) {
            return false;
        }
        if self
            .pending_close
            .as_ref()
            .is_some_and(|review| review.target == target)
        {
            return false;
        }
        let edited = match target { CloseTarget::Tab(id) => Some(id), CloseTarget::Window => self.active };
        if let Some(id) = edited && !self.commit_numbering_input(id) { return false; }
        let documents = self.dirty_documents(target);
        if documents.is_empty() {
            if matches!(target, CloseTarget::Window) {
                self.window_review.clear();
            }
            return true;
        }
        self.pending_close = Some(CloseReview {
            target,
            documents,
            updated: false,
        });
        false
    }

    pub fn request_close(&mut self, target: CloseTarget, ui: &Ui<'_>) {
        if self.review_close_request(target) {
            self.close_approved(
                CloseReview {
                    target,
                    documents: Vec::new(),
                    updated: false,
                },
                ui,
            );
        }
    }

    fn close_blocked(&mut self, target: CloseTarget) -> bool {
        let saving = match target {
            CloseTarget::Tab(id) => self.saving.contains(&id) || self.save_dialog == Some(id),
            CloseTarget::Window => !self.saving.is_empty() || self.save_dialog.is_some(),
        };
        if self.files.busy {
            self.report("正在处理文件操作。", false);
        } else if saving {
            self.report("正在保存文件。", false);
        }
        self.files.busy || saving
    }

    pub(super) fn dirty_documents(&self, target: CloseTarget) -> Vec<DirtyDocument> {
        self.tabs
            .iter()
            .filter(|tab| {
                matches!(target, CloseTarget::Window)
                    || matches!(target, CloseTarget::Tab(id) if id == tab.id)
            })
            .filter(|tab| tab.dirty())
            .filter_map(|tab| {
                Revision::of(tab).map(|revision| DirtyDocument {
                    id: tab.id,
                    revision,
                })
            })
            .collect()
    }

    fn validate_close(
        &mut self,
        target: CloseTarget,
        approved: &[DirtyDocument],
        ui: &Ui<'_>,
    ) -> bool {
        if self.close_blocked(target) {
            return false;
        }
        let documents = self.dirty_documents(target);
        if documents.is_empty() || documents == approved {
            return true;
        }
        self.pending_close = Some(CloseReview {
            target,
            documents,
            updated: true,
        });
        ui.waker().wake();
        false
    }

    pub fn close_approved(&mut self, review: CloseReview, ui: &Ui<'_>) {
        if !self.validate_close(review.target, &review.documents, ui) {
            return;
        }
        if matches!(review.target, CloseTarget::Window) {
            self.window_review = review.documents;
            if self.approved_update_close(ui) {
                return;
            }
        }
        self.close_unchecked(review.target, ui);
    }

    pub fn save_and_close(&mut self, review: CloseReview, ui: &mut Ui<'_>) {
        if !self.validate_close(review.target, &review.documents, ui) {
            return;
        }
        if let Some(id) = review.annotation_tab() {
            self.activate(id, ui);
            self.preferences.cancel_update_close();
            self.report("请先保存或取消说明草稿。", false);
            return;
        }
        let pending = review
            .documents
            .iter()
            .find(|document| self.tab(document.id).is_some_and(Tab::dirty));
        if let Some(document) = pending {
            let id = document.id;
            self.activate(id, ui);
            self.closing_after_save = Some(ClosingSave { review, id });
            if !self.save(id, None, ui) {
                self.cancel_close_save();
            }
        } else {
            self.close_approved(review, ui);
        }
    }

    pub fn stage_and_close(&mut self, review: CloseReview, ui: &mut Ui<'_>) {
        if !self.validate_close(review.target, &review.documents, ui) {
            return;
        }
        let mut pending = HashMap::new();
        for document in &review.documents {
            let Some(tab) = self
                .tabs
                .iter()
                .find(|tab| tab.id == document.id && tab.dirty())
            else {
                continue;
            };
            match self.recovery.checkpoint(tab, ui) {
                Ok(ticket) => {
                    pending.insert(tab.id, ticket);
                }
                Err(error) => {
                    self.report(format!("无法暂存后关闭：{error}"), true);
                    self.pending_close = Some(review);
                    self.preferences.cancel_update_close();
                    return;
                }
            }
        }
        if pending.is_empty() {
            self.close_approved(review, ui);
        } else {
            self.staging_close = Some(StagingClose { review, pending });
            self.report("正在暂存未保存的修改…", false);
        }
    }

    pub(super) fn finish_recovery_write(
        &mut self,
        work: crate::recovery::Completion,
        ui: &mut Ui<'_>,
    ) {
        if self
            .staging_close
            .as_ref()
            .and_then(|step| step.pending.get(&work.id))
            != Some(&work.ticket)
        {
            if let Err(error) = work.result
                && error.kind() != std::io::ErrorKind::Interrupted
            {
                self.report(format!("无法暂存未保存的修改：{error}"), true);
            }
            return;
        }
        let mut staging = self.staging_close.take().expect("matching close staging");
        if let Err(error) = work.result {
            self.report(format!("无法暂存后关闭：{error}"), true);
            self.pending_close = Some(staging.review);
            self.preferences.cancel_update_close();
            return;
        }
        staging.pending.remove(&work.id);
        if !staging.pending.is_empty() {
            self.staging_close = Some(staging);
            return;
        }
        let review = staging.review;
        if self.validate_close(review.target, &review.documents, ui) {
            for doc in &review.documents {
                if self.tab(doc.id).is_some_and(Tab::dirty) {
                    self.recovery.retain(doc.id);
                }
            }
            self.report("未保存的修改已暂存。", false);
            self.close_approved(review, ui);
        } else {
            self.preferences.cancel_update_close();
        }
    }

    pub(super) fn resume_close_save(&mut self, id: TabId, ui: &mut Ui<'_>) -> bool {
        if self
            .closing_after_save
            .as_ref()
            .is_none_or(|step| step.id != id)
        {
            return false;
        }
        if let Some(mut step) = self.closing_after_save.take() {
            step.review.documents.retain(|document| document.id != id);
            self.save_and_close(step.review, ui);
        }
        true
    }

    pub(super) fn cancel_close_save(&mut self) {
        if self.closing_after_save.take().is_some() {
            self.preferences.cancel_update_close();
        }
    }

    pub fn confirm_window_exit(&mut self, ui: &Ui<'_>) -> bool {
        let reviewed = self.window_review.clone();
        if self.validate_close(CloseTarget::Window, &reviewed, ui) {
            return true;
        }
        self.quitting = false;
        self.recovery.reset_retention();
        self.window_review.clear();
        self.preferences.cancel_update_close();
        #[cfg(windows)]
        {
            self.specialties.closing_window = false;
            self.specialties.waiting_for = None;
        }
        false
    }
}
