use super::{CloseTarget, Desktop};
use crate::tab::{Tab, TabId};
use cpui::Ui;

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub(crate) struct DirtyDocument {
    pub id: TabId,
    source_revision: (u64, Option<u64>),
    block_revision: Option<(u64, Option<u64>)>,
}

pub(crate) struct CloseReview {
    pub target: CloseTarget,
    pub documents: Vec<DirtyDocument>,
    pub updated: bool,
}

pub(super) struct ClosingSave {
    review: CloseReview,
    id: TabId,
}

impl Desktop {
    pub fn review_close_request(&mut self, target: CloseTarget) -> bool {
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

    fn dirty_documents(&self, target: CloseTarget) -> Vec<DirtyDocument> {
        self.tabs
            .iter()
            .filter(|tab| {
                matches!(target, CloseTarget::Window)
                    || matches!(target, CloseTarget::Tab(id) if id == tab.id)
            })
            .filter(|tab| tab.dirty())
            .filter_map(|tab| {
                let loaded = tab.ready()?;
                Some(DirtyDocument {
                    id: tab.id,
                    source_revision: (loaded.source.revision(), loaded.source.last_edit_order()),
                    block_revision: loaded
                        .block
                        .as_ref()
                        .map(|block| (block.source.revision(), block.source.last_edit_order())),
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
        }
        self.close_unchecked(review.target, ui);
    }

    pub fn save_and_close(&mut self, review: CloseReview, ui: &mut Ui<'_>) {
        if !self.validate_close(review.target, &review.documents, ui) {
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
