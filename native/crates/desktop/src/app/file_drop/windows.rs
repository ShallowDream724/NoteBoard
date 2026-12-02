use std::{
    cell::{Cell, RefCell},
    ffi::OsString,
    os::windows::ffi::OsStringExt,
    path::PathBuf,
    rc::Rc,
};

use cpui::Waker;
use windows::{
    Win32::{
        Foundation::{HWND, POINT, POINTL},
        Graphics::Gdi::ScreenToClient,
        System::{
            Com::{DVASPECT_CONTENT, FORMATETC, IDataObject, STGMEDIUM, TYMED_HGLOBAL},
            Ole::{
                CF_HDROP, DROPEFFECT, DROPEFFECT_COPY, DROPEFFECT_NONE, IDropTarget,
                IDropTarget_Impl, RegisterDragDrop, ReleaseStgMedium, RevokeDragDrop,
            },
            SystemServices::MODIFIERKEYS_FLAGS,
        },
        UI::{
            HiDpi::GetDpiForWindow,
            Shell::{DragQueryFileW, HDROP},
            WindowsAndMessaging::IsWindow,
        },
    },
    core::{Result, implement},
};

use super::{Destination, Event, Layout, MAX_PATHS, Point};

struct State {
    hwnd: HWND,
    layout: RefCell<Layout>,
    inbox: RefCell<Vec<Event>>,
    hover: Cell<Option<Point>>,
    wake: Waker,
}

pub(super) struct Registration {
    state: Rc<State>,
    _target: IDropTarget,
}

impl Registration {
    pub fn open(hwnd: isize, wake: Waker) -> Result<Self> {
        let hwnd = HWND(hwnd as *mut _);
        let state = Rc::new(State {
            hwnd,
            layout: RefCell::new(Layout::default()),
            inbox: RefCell::new(Vec::new()),
            hover: Cell::new(None),
            wake,
        });
        let target: IDropTarget = Target {
            state: state.clone(),
            has_files: Cell::new(false),
        }
        .into();
        unsafe {
            // The CPUI event omits the OLE drop point, so this window supplies its own target.
            let _ = RevokeDragDrop(hwnd);
            RegisterDragDrop(hwnd, &target)?;
        }
        Ok(Self {
            state,
            _target: target,
        })
    }

    pub fn set_layout(&self, layout: Layout) {
        *self.state.layout.borrow_mut() = layout;
    }

    pub fn take(&self) -> Vec<Event> {
        std::mem::take(&mut *self.state.inbox.borrow_mut())
    }

    pub fn folder_hover(&self) -> Option<PathBuf> {
        let at = self.state.hover.get()?;
        match self.state.layout.borrow().destination(at) {
            Destination::Folder { directory, .. } => Some(directory),
            _ => None,
        }
    }

    pub fn hover_point(&self) -> Option<Point> {
        self.state.hover.get()
    }
}

impl Drop for Registration {
    fn drop(&mut self) {
        if unsafe { IsWindow(self.state.hwnd) }.as_bool() {
            let _ = unsafe { RevokeDragDrop(self.state.hwnd) };
        }
    }
}

#[implement(IDropTarget)]
struct Target {
    state: Rc<State>,
    has_files: Cell<bool>,
}

impl IDropTarget_Impl for Target_Impl {
    fn DragEnter(
        &self,
        object: Option<&IDataObject>,
        _: MODIFIERKEYS_FLAGS,
        point: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> Result<()> {
        self.has_files
            .set(object.is_some_and(|object| unsafe { object.QueryGetData(&format()).is_ok() }));
        self.update_hover(point, effect);
        Ok(())
    }

    fn DragOver(
        &self,
        _: MODIFIERKEYS_FLAGS,
        point: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> Result<()> {
        self.update_hover(point, effect);
        Ok(())
    }

    fn DragLeave(&self) -> Result<()> {
        self.finish_hover();
        Ok(())
    }

    fn Drop(
        &self,
        object: Option<&IDataObject>,
        _: MODIFIERKEYS_FLAGS,
        point: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> Result<()> {
        self.finish_hover();
        let Some(at) = client_point(self.state.hwnd, point) else {
            set_copy_effect(effect, false);
            return Ok(());
        };
        let destination = self.state.layout.borrow().destination(at);
        let accepted = !matches!(destination, Destination::Unavailable) && accepts_copy(effect);
        let paths = if accepted {
            object.map(read_paths).transpose()?.unwrap_or_default()
        } else {
            Vec::new()
        };
        set_copy_effect(effect, !paths.is_empty());
        if !paths.is_empty() {
            self.state.inbox.borrow_mut().push(Event {
                at,
                paths,
                destination,
            });
        }
        self.state.wake.wake();
        Ok(())
    }
}

impl Target_Impl {
    fn update_hover(&self, screen: &POINTL, effect: *mut DROPEFFECT) {
        let point = client_point(self.state.hwnd, screen)
            .filter(|_| self.has_files.get() && accepts_copy(effect));
        let allowed = point.is_some_and(|at| {
            !matches!(
                self.state.layout.borrow().destination(at),
                Destination::Unavailable
            )
        });
        set_copy_effect(effect, allowed);
        if self.state.hover.replace(point) != point {
            self.state.wake.wake();
        }
    }

    fn finish_hover(&self) {
        self.has_files.set(false);
        self.state.hover.set(None);
        self.state.wake.wake();
    }
}

fn accepts_copy(effect: *mut DROPEFFECT) -> bool {
    !effect.is_null() && (unsafe { *effect }.0 & DROPEFFECT_COPY.0) != 0
}

fn set_copy_effect(effect: *mut DROPEFFECT, allowed: bool) {
    if !effect.is_null() {
        unsafe {
            *effect = if allowed {
                DROPEFFECT_COPY
            } else {
                DROPEFFECT_NONE
            }
        };
    }
}

fn client_point(hwnd: HWND, screen: &POINTL) -> Option<Point> {
    let dpi = unsafe { GetDpiForWindow(hwnd) };
    let mut point = POINT {
        x: screen.x,
        y: screen.y,
    };
    if dpi == 0 || !unsafe { ScreenToClient(hwnd, &mut point) }.as_bool() {
        return None;
    }
    let scale = 96.0 / dpi as f32;
    Some((point.x as f32 * scale, point.y as f32 * scale))
}

fn format() -> FORMATETC {
    FORMATETC {
        cfFormat: CF_HDROP.0,
        dwAspect: DVASPECT_CONTENT.0,
        lindex: -1,
        tymed: TYMED_HGLOBAL.0 as u32,
        ..Default::default()
    }
}

struct Medium(STGMEDIUM);

impl Drop for Medium {
    fn drop(&mut self) {
        unsafe { ReleaseStgMedium(&mut self.0) };
    }
}

fn read_paths(object: &IDataObject) -> Result<Vec<PathBuf>> {
    let medium = Medium(unsafe { object.GetData(&format())? });
    if medium.0.tymed != TYMED_HGLOBAL.0 as u32 {
        return Ok(Vec::new());
    }
    let handle = HDROP(unsafe { medium.0.u.hGlobal }.0);
    let count = unsafe { DragQueryFileW(handle, u32::MAX, None) }.min(MAX_PATHS as u32 + 1);
    let paths = (0..count)
        .filter_map(|index| {
            let length = unsafe { DragQueryFileW(handle, index, None) } as usize;
            if !(1..=32_767).contains(&length) {
                return None;
            }
            let mut buffer = vec![0; length + 1];
            let read = unsafe { DragQueryFileW(handle, index, Some(&mut buffer)) } as usize;
            (read == length).then(|| PathBuf::from(OsString::from_wide(&buffer[..read])))
        })
        .collect();
    Ok(paths)
}

#[cfg(test)]
mod tests {
    use super::super::{Explorer, Row};
    use super::*;
    use cpui::Rect;
    use std::path::Path;
    use windows::{
        Win32::{
            Graphics::Gdi::ClientToScreen,
            System::Ole::{OleInitialize, OleUninitialize},
            UI::{
                HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetThreadDpiAwarenessContext},
                Shell::{
                    Common::ITEMIDLIST, ILCreateFromPathW, ILFindLastID, ILFree, SHCreateDataObject,
                },
                WindowsAndMessaging::{CreateWindowExW, DestroyWindow, WS_OVERLAPPEDWINDOW},
            },
        },
        core::{PCWSTR, w},
    };

    struct Pidl(*mut ITEMIDLIST);

    impl Pidl {
        fn new(path: &Path) -> Self {
            use std::os::windows::ffi::OsStrExt;
            let wide: Vec<_> = path.as_os_str().encode_wide().chain([0]).collect();
            let item = unsafe { ILCreateFromPathW(PCWSTR(wide.as_ptr())) };
            assert!(!item.is_null());
            Self(item)
        }
    }

    impl Drop for Pidl {
        fn drop(&mut self) {
            unsafe { ILFree(Some(self.0)) }
        }
    }

    struct HiddenWindow(HWND);

    impl Drop for HiddenWindow {
        fn drop(&mut self) {
            let _ = unsafe { DestroyWindow(self.0) };
        }
    }

    #[test]
    fn ole_data_object_routes_a_real_unicode_file_using_native_client_coordinates() {
        unsafe { OleInitialize(None) }.unwrap();
        let dpi_context =
            unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("拖放原稿.txt");
        std::fs::write(&path, "actual shell drop payload").unwrap();
        let destination = root.path().join("归档");
        std::fs::create_dir(&destination).unwrap();
        {
            let hwnd = HiddenWindow(
                unsafe {
                    CreateWindowExW(
                        Default::default(),
                        w!("STATIC"),
                        w!("NoteBoard native drop test"),
                        WS_OVERLAPPEDWINDOW,
                        80,
                        120,
                        480,
                        380,
                        None,
                        None,
                        None,
                        None,
                    )
                }
                .unwrap(),
            );
            let registration = Registration::open(hwnd.0.0 as isize, Waker::new(|| {})).unwrap();
            registration.set_layout(Layout {
                titlebar: Some(Rect::new(0.0, 0.0, 200.0, 36.0)),
                explorer: Some(Explorer {
                    root: root.path().to_owned(),
                    rect: Rect::new(0.0, 36.0, 150.0, 180.0),
                    rows: vec![Row {
                        path: destination.clone(),
                        folder: true,
                        rect: Rect::new(0.0, 64.0, 150.0, 24.0),
                    }],
                    scrollbar: None,
                }),
                ..Default::default()
            });
            let parent = Pidl::new(root.path());
            let file = Pidl::new(&path);
            let child = unsafe { ILFindLastID(file.0) };
            let data: IDataObject =
                unsafe { SHCreateDataObject(Some(parent.0), Some(&[child]), None::<&IDataObject>) }
                    .unwrap();
            let dpi = unsafe { GetDpiForWindow(hwnd.0) } as i32;
            let mut screen = POINT {
                x: 40 * dpi / 96,
                y: 76 * dpi / 96,
            };
            assert!(unsafe { ClientToScreen(hwnd.0, &mut screen) }.as_bool());
            let point = POINTL {
                x: screen.x,
                y: screen.y,
            };
            let mut effect = DROPEFFECT_COPY;
            unsafe {
                registration
                    ._target
                    .DragEnter(&data, Default::default(), point, &mut effect)
                    .unwrap();
            }
            assert_eq!(registration.folder_hover().as_ref(), Some(&destination));
            unsafe {
                registration
                    ._target
                    .Drop(&data, Default::default(), point, &mut effect)
                    .unwrap();
            }
            let events = registration.take();
            assert_eq!(events.len(), 1);
            assert_eq!(events[0].paths, [path]);
            assert!(
                matches!(&events[0].destination, Destination::Folder { directory, .. } if directory == &destination)
            );
            assert!((events[0].at.1 - 76.).abs() < 1.0);
            assert!(registration.folder_hover().is_none());

            registration.state.layout.borrow_mut().blocked = true;
            effect = DROPEFFECT_COPY;
            unsafe {
                registration
                    ._target
                    .Drop(&data, Default::default(), point, &mut effect)
                    .unwrap();
            }
            assert_eq!(effect, DROPEFFECT_NONE);
            assert!(registration.take().is_empty());
        }
        unsafe {
            if !dpi_context.0.is_null() {
                SetThreadDpiAwarenessContext(dpi_context);
            }
            OleUninitialize();
        }
    }
}
