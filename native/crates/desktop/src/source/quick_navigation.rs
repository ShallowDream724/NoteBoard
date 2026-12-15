use super::{SourceEditor, buffer::Selection};
use crate::navigation::{
    JUMP_HISTORY_LIMIT,
    symbols::{Index, Language, Symbols},
};
use cpui::Waker;
use std::collections::VecDeque;

#[derive(Default)]
pub(super) struct CodeNavigation {
    index: Index,
    history: VecDeque<Origin>,
}

struct Origin {
    revision: u64,
    destination: usize,
    selection: Selection,
    top: f64,
    left: f32,
}

impl SourceEditor {
    pub(crate) fn supports_symbol_navigation(&self) -> bool {
        Language::from_label(self.language()).is_some()
    }

    pub(crate) fn document_symbols(&mut self, waker: Waker) -> Result<Option<&Symbols>, ()> {
        let Some(language) = Language::from_label(self.language()) else {
            return Ok(None);
        };
        self.quick_navigation.index.update(
            self.buffer.revision(),
            language,
            self.buffer.rope(),
            waker,
        );
        self.quick_navigation.index.read()
    }

    pub(crate) fn symbol_return_available(&self) -> bool {
        self.quick_navigation
            .history
            .back()
            .is_some_and(|origin| origin.revision == self.revision())
    }

    pub(crate) fn jump_to_symbol(&mut self, at: usize) {
        let history = &mut self.quick_navigation.history;
        let revision = self.buffer.revision();
        if history
            .back()
            .is_some_and(|origin| origin.revision != revision)
        {
            history.clear();
        }
        let selection = self.buffer.selection();
        if selection.anchor != at || selection.head != at {
            if history.len() == JUMP_HISTORY_LIMIT {
                history.pop_front();
            }
            history.push_back(Origin {
                revision,
                destination: at,
                selection,
                top: self.view.top,
                left: self.view.left,
            });
        }
        self.buffer.select(at, at);
        self.reveal();
    }

    pub(super) fn at_jump_destination(&self) -> bool {
        self.symbol_return_available() && self.quick_navigation.history.back()
            .is_some_and(|origin| origin.destination == self.caret())
    }

    pub(crate) fn return_from_symbol(&mut self) -> bool {
        if !self.symbol_return_available() {
            return false;
        }
        let origin = self
            .quick_navigation
            .history
            .pop_back()
            .expect("available symbol origin");
        self.buffer
            .select(origin.selection.anchor, origin.selection.head);
        self.view.top = origin.top;
        self.view.left = origin.left;
        self.view.preferred_x = None;
        self.view.reveal = false;
        true
    }
}
