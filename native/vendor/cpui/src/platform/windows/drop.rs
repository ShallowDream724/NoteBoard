//! What other programs drag over a window: files, text and links, through a drop target of the
//! window's own, which also reports where the pointer is.
//!
//! The window is made without winit's drop target, which reports files alone and not where.

mod data;
mod parse;
mod storage;

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;

use windows::Win32::Foundation::{HWND as ComWindow, POINTL};
use windows::Win32::System::Com::IDataObject;
use windows::Win32::System::Ole::{
    DROPEFFECT, DROPEFFECT_COPY, DROPEFFECT_LINK, DROPEFFECT_MOVE, DROPEFFECT_NONE, IDropTarget,
    IDropTarget_Impl, MK_ALT, OleGetClipboard, OleInitialize, RegisterDragDrop, RevokeDragDrop,
};
use windows::Win32::System::SystemServices::{
    MK_CONTROL, MK_RBUTTON, MK_SHIFT, MODIFIERKEYS_FLAGS,
};
use windows::core::{Ref, implement};
use windows_sys::Win32::Foundation::{HWND, POINT};
use windows_sys::Win32::Graphics::Gdi::ScreenToClient;
use winit::window::Window;

use super::hwnd;
use crate::platform::drops::{DropState, Drops, Hover, Kinds};
use crate::transfer::DragFeedback;
use crate::{DropEffect, TransferData};
use data::Offer;
pub(super) use data::format;
#[cfg(test)]
pub(super) use data::{files_of, kinds_of, text_of};
pub(super) use parse::MAX_ITEM;

pub(crate) fn clipboard_data() -> Option<TransferData> {
    if !init_ole() {
        return None;
    }
    // SAFETY: OLE is initialized on this thread. Do not hold OpenClipboard across GetData.
    let data = unsafe { OleGetClipboard() }.ok()?;
    Offer::new(&data).read(&data)
}

/// Starts OLE on this thread, once: dragging needs it, and it is not started for a window whose
/// drag and drop is off. `false` if the thread is set up for something that excludes it.
pub(super) fn init_ole() -> bool {
    thread_local! {
        static STARTED: Cell<Option<bool>> = const { Cell::new(None) };
    }
    STARTED.with(|started| {
        let ok = started.get().unwrap_or_else(|| {
            // SAFETY: the call has no preconditions beyond being made on the thread it is for.
            unsafe { OleInitialize(None) }.is_ok()
        });
        started.set(Some(ok));
        ok
    })
}

struct Shared {
    handle: HWND,
    /// The window's scale, which turns the pixels of the screen into logical ones.
    scale: Box<dyn Fn() -> f32>,
    /// Asks the window for a frame.
    redraw: Box<dyn Fn()>,
    state: DropState,
    /// What the drag over the window carries, from its entering.
    drag: RefCell<Option<Drag>>,
}

struct Drag {
    offer: Offer,
    feedback: Arc<DragFeedback>,
    right: bool,
}

impl Drag {
    fn info(&mut self, keys: MODIFIERKEYS_FLAGS, at: (f32, f32)) -> Hover {
        self.right |= keys.contains(MK_RBUTTON);
        Hover {
            kinds: self.offer.kinds,
            at,
            ctrl: keys.contains(MK_CONTROL),
            shift: keys.contains(MK_SHIFT),
            alt: keys.0 & MK_ALT != 0,
            right_button: self.right,
        }
    }

    fn effect(&self, allowed: DROPEFFECT) -> DROPEFFECT {
        let selected = match *self.feedback.effect.lock().unwrap() {
            DropEffect::Copy => DROPEFFECT_COPY,
            DropEffect::Move => DROPEFFECT_MOVE,
            DropEffect::Link => DROPEFFECT_LINK,
            DropEffect::None => DROPEFFECT_NONE,
        };
        DROPEFFECT(allowed.0 & selected.0)
    }
}

impl Shared {
    /// Where a point of the screen is in the window, in logical pixels.
    fn at(&self, pt: &POINTL) -> (f32, f32) {
        let mut point = POINT { x: pt.x, y: pt.y };
        // SAFETY: the window is live, and `point` is a valid POINT to convert in place.
        unsafe { ScreenToClient(self.handle, &mut point) };
        let scale = (self.scale)();
        (point.x as f32 / scale, point.y as f32 / scale)
    }
}

#[implement(IDropTarget)]
struct Target(Rc<Shared>);

/// A window's drop target.
pub(crate) struct DropTarget {
    shared: Rc<Shared>,
}

impl DropTarget {
    /// `None` where the window could not take a drop target.
    pub(crate) fn attach(window: &Arc<Window>) -> Option<DropTarget> {
        let handle = hwnd(window)?;
        let (scaled, drawn) = (Arc::clone(window), Arc::clone(window));
        let shared = Rc::new(Shared {
            handle,
            scale: Box::new(move || scaled.scale_factor() as f32),
            redraw: Box::new(move || drawn.request_redraw()),
            state: DropState::default(),
            drag: RefCell::default(),
        });
        let target: IDropTarget = Target(Rc::clone(&shared)).into();
        if !init_ole() {
            return None;
        }
        // SAFETY: on the thread of the window, whose drop target winit was told not to make; the
        // target lives as long as the registration, which `Drop` ends.
        unsafe {
            RegisterDragDrop(ComWindow(handle), &target).ok()?;
        }
        Some(DropTarget { shared })
    }

    /// What was dragged over the window or dropped on it since the last call.
    pub(crate) fn take(&self) -> Option<Drops> {
        let mut drops = self.shared.state.take()?;
        if drops.hover.is_some() {
            drops.feedback = self
                .shared
                .drag
                .borrow()
                .as_ref()
                .map(|drag| drag.feedback.clone());
        }
        Some(drops)
    }
}

impl Drop for DropTarget {
    fn drop(&mut self) {
        // SAFETY: the window's own registration, made by `attach`.
        unsafe {
            let _ = RevokeDragDrop(ComWindow(self.shared.handle));
        }
    }
}

impl IDropTarget_Impl for Target_Impl {
    fn DragEnter(
        &self,
        data: Ref<'_, IDataObject>,
        keys: MODIFIERKEYS_FLAGS,
        pt: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> windows::core::Result<()> {
        let offer = data.as_ref().map(Offer::new).filter(|o| o.kinds.any());
        self.0.drag.replace(offer.map(|offer| Drag {
            feedback: Arc::new(DragFeedback {
                paths: offer.paths.clone(),
                names: offer.names(),
                ..Default::default()
            }),
            offer,
            right: false,
        }));
        self.hover(keys, pt, effect);
        Ok(())
    }

    fn DragOver(
        &self,
        keys: MODIFIERKEYS_FLAGS,
        pt: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> windows::core::Result<()> {
        self.hover(keys, pt, effect);
        Ok(())
    }

    fn DragLeave(&self) -> windows::core::Result<()> {
        self.0.drag.take();
        self.0.state.left();
        (self.0.redraw)();
        Ok(())
    }

    fn Drop(
        &self,
        data: Ref<'_, IDataObject>,
        keys: MODIFIERKEYS_FLAGS,
        pt: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> windows::core::Result<()> {
        // SAFETY: the system passes a valid in/out pointer for the effect.
        let allowed = unsafe { *effect };
        let mut chosen = DROPEFFECT_NONE;
        if let (Some(mut drag), Some(data)) = (self.0.drag.take(), data.as_ref()) {
            let info = drag.info(keys, self.0.at(pt));
            let requested = drag.effect(allowed);
            if requested != DROPEFFECT_NONE
                && let Some(payload) = drag.offer.read(data)
            {
                self.0.state.dropped(info, payload);
                chosen = requested;
            }
        }
        if chosen == DROPEFFECT_NONE {
            self.0.state.left();
        }
        // SAFETY: as above. A failed read must never signal a successful move.
        unsafe { *effect = chosen };
        (self.0.redraw)();
        Ok(())
    }
}

impl Target_Impl {
    fn hover(&self, keys: MODIFIERKEYS_FLAGS, pt: &POINTL, effect: *mut DROPEFFECT) {
        let at = self.0.at(pt);
        // SAFETY: the system passes a valid in/out pointer for the effect.
        let allowed = unsafe { *effect };
        let selected = if let Some(drag) = self.0.drag.borrow_mut().as_mut() {
            // Continue reporting the pointer in a refused zone so it can become valid again.
            self.0.state.over(drag.info(keys, at));
            drag.effect(allowed)
        } else {
            self.0.state.left();
            DROPEFFECT_NONE
        };
        // SAFETY: as above.
        unsafe { *effect = selected };
        (self.0.redraw)();
    }
}

#[cfg(test)]
mod tests;
