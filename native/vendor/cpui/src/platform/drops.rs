//! Native drops, kept until the window reads them once a frame (Windows and macOS).

use std::cell::{Cell, RefCell};

use crate::TransferData;
pub(crate) use crate::{DropInfo as Hover, DropKinds as Kinds};

impl Kinds {
    pub(crate) fn any(self) -> bool {
        self.files || self.images || self.html || self.url || self.text
    }
}

/// Hover is persistent, while the release is consumed once.
#[derive(Debug, Default)]
pub(crate) struct Drops {
    pub(crate) hover: Option<Hover>,
    #[cfg(windows)]
    pub(crate) feedback: Option<std::sync::Arc<crate::transfer::DragFeedback>>,
    pub(crate) event: Option<(Hover, TransferData)>,
}

#[derive(Default)]
pub(crate) struct DropState {
    drops: RefCell<Drops>,
    changed: Cell<bool>,
}

impl DropState {
    pub(crate) fn over(&self, hover: Hover) {
        self.drops.borrow_mut().hover = Some(hover);
        self.changed.set(true);
    }

    pub(crate) fn left(&self) {
        self.drops.borrow_mut().hover = None;
        self.changed.set(true);
    }

    pub(crate) fn dropped(&self, info: Hover, mut data: TransferData) {
        let mut drops = self.drops.borrow_mut();
        drops.hover = None;
        // Preserve the legacy behaviour for files and text received between two frames.
        if let Some((_, mut previous)) = drops.event.take() {
            previous.files.append(&mut data.files);
            data.files = previous.files;
            data.text = data.text.or(previous.text);
        }
        drops.event = Some((info, data));
        self.changed.set(true);
    }

    pub(crate) fn take(&self) -> Option<Drops> {
        self.changed.replace(false).then(|| self.drops.take())
    }
}
