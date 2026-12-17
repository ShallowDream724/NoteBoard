//! Keep the Shell's exact Recycle Bin identifier, even for repeated deletions
//! of the same path. No global Explorer undo or enumeration of unrelated items.
use super::identity;
use std::{
    cell::RefCell,
    ffi::{OsStr, OsString},
    os::windows::ffi::{OsStrExt, OsStringExt},
    path::{Path, PathBuf},
};
use windows::{
    Win32::{
        Foundation::E_ABORT,
        System::Com::{
            CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
            CoTaskMemFree, CoUninitialize,
        },
        UI::Shell::{
            FOF_NO_CONNECTED_ELEMENTS, FOF_NO_UI, FOF_RENAMEONCOLLISION, FOF_WANTNUKEWARNING,
            FOFX_EARLYFAILURE, FOFX_RECYCLEONDELETE, FOLDERID_RecycleBinFolder, FileOperation,
            IFileOperation, IFileOperationProgressSink, IFileOperationProgressSink_Impl,
            IShellItem, KF_FLAG_DEFAULT, SHCreateItemFromParsingName, SHCreateItemFromRelativeName,
            SHGetKnownFolderItem, SIGDN, SIGDN_DESKTOPABSOLUTEPARSING, SIGDN_FILESYSPATH,
            TSF_DELETE_RECYCLE_IF_POSSIBLE,
        },
    },
    core::{ComObject, HRESULT, PCWSTR, Result as WinResult, implement},
};

struct Apartment;

impl Apartment {
    fn open() -> WinResult<Self> {
        unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()? };
        Ok(Self)
    }
}

impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe { CoUninitialize() };
    }
}

fn wide(value: &OsStr) -> Vec<u16> {
    value.encode_wide().chain([0]).collect()
}

fn shell_item(name: &OsStr) -> WinResult<IShellItem> {
    let name = wide(name);
    unsafe { SHCreateItemFromParsingName(PCWSTR(name.as_ptr()), None) }
}

fn display_name(item: &IShellItem, form: SIGDN) -> WinResult<OsString> {
    // GetDisplayName transfers a null-terminated, CoTaskMem-allocated string.
    unsafe {
        let name = item.GetDisplayName(form)?;
        let result = OsString::from_wide(name.as_wide());
        CoTaskMemFree(Some(name.0.cast()));
        Ok(result)
    }
}

#[implement(IFileOperationProgressSink)]
struct Progress {
    expected: String,
    result: RefCell<Option<WinResult<OsString>>>,
}

#[allow(non_snake_case)]
impl IFileOperationProgressSink_Impl for Progress_Impl {
    fn PreDeleteItem(&self, flags: u32, item: Option<&IShellItem>) -> WinResult<()> {
        // Cancel instead of allowing the Shell to fall back to permanent deletion.
        if flags & TSF_DELETE_RECYCLE_IF_POSSIBLE.0 as u32 == 0 {
            return Err(E_ABORT.into());
        }
        let path = display_name(item.ok_or(E_ABORT)?, SIGDN_FILESYSPATH)?;
        if identity(Path::new(&path)).as_ref() != Some(&self.expected) {
            return Err(E_ABORT.into());
        }
        Ok(())
    }

    fn PostDeleteItem(
        &self,
        _: u32,
        _: Option<&IShellItem>,
        hr: HRESULT,
        new: Option<&IShellItem>,
    ) -> WinResult<()> {
        self.result.replace(Some(hr.ok().and_then(|_| {
            display_name(new.ok_or(E_ABORT)?, SIGDN_DESKTOPABSOLUTEPARSING)
        })));
        Ok(())
    }

    fn PostMoveItem(
        &self,
        _: u32,
        _: Option<&IShellItem>,
        _: Option<&IShellItem>,
        _: &PCWSTR,
        hr: HRESULT,
        new: Option<&IShellItem>,
    ) -> WinResult<()> {
        self.result
            .replace(Some(hr.ok().and_then(|_| {
                display_name(new.ok_or(E_ABORT)?, SIGDN_FILESYSPATH)
            })));
        Ok(())
    }

    fn PreMoveItem(
        &self,
        _: u32,
        source: Option<&IShellItem>,
        _: Option<&IShellItem>,
        _: &PCWSTR,
    ) -> WinResult<()> {
        let id = display_name(source.ok_or(E_ABORT)?, SIGDN_DESKTOPABSOLUTEPARSING)?;
        if identity(Path::new(&id)).as_ref() != Some(&self.expected) {
            return Err(E_ABORT.into());
        }
        Ok(())
    }
    fn StartOperations(&self) -> WinResult<()> {
        Ok(())
    }
    fn FinishOperations(&self, _: HRESULT) -> WinResult<()> {
        Ok(())
    }
    fn PreRenameItem(&self, _: u32, _: Option<&IShellItem>, _: &PCWSTR) -> WinResult<()> {
        Ok(())
    }
    fn PostRenameItem(
        &self,
        _: u32,
        _: Option<&IShellItem>,
        _: &PCWSTR,
        _: HRESULT,
        _: Option<&IShellItem>,
    ) -> WinResult<()> {
        Ok(())
    }
    fn PreCopyItem(
        &self,
        _: u32,
        _: Option<&IShellItem>,
        _: Option<&IShellItem>,
        _: &PCWSTR,
    ) -> WinResult<()> {
        Ok(())
    }
    fn PostCopyItem(
        &self,
        _: u32,
        _: Option<&IShellItem>,
        _: Option<&IShellItem>,
        _: &PCWSTR,
        _: HRESULT,
        _: Option<&IShellItem>,
    ) -> WinResult<()> {
        Ok(())
    }
    fn PreNewItem(&self, _: u32, _: Option<&IShellItem>, _: &PCWSTR) -> WinResult<()> {
        Ok(())
    }
    fn PostNewItem(
        &self,
        _: u32,
        _: Option<&IShellItem>,
        _: &PCWSTR,
        _: &PCWSTR,
        _: u32,
        _: HRESULT,
        _: Option<&IShellItem>,
    ) -> WinResult<()> {
        Ok(())
    }
    fn UpdateProgress(&self, _: u32, _: u32) -> WinResult<()> {
        Ok(())
    }
    fn ResetTimer(&self) -> WinResult<()> {
        Ok(())
    }
    fn PauseTimer(&self) -> WinResult<()> {
        Ok(())
    }
    fn ResumeTimer(&self) -> WinResult<()> {
        Ok(())
    }
}

fn perform(path: &Path, expected: &str, restore: Option<&OsStr>) -> WinResult<OsString> {
    let _apartment = Apartment::open()?;
    let sink = ComObject::new(Progress {
        expected: expected.to_owned(),
        result: RefCell::new(None),
    });
    let callback: IFileOperationProgressSink = sink.to_interface();
    let operation: IFileOperation =
        unsafe { CoCreateInstance(&FileOperation, None, CLSCTX_INPROC_SERVER)? };
    let flags = FOF_NO_UI | FOF_NO_CONNECTED_ELEMENTS | FOFX_EARLYFAILURE;
    unsafe {
        if let Some(id) = restore {
            // Resolve the receipt inside the virtual Recycle Bin folder to
            // retain Shell restore semantics. Never look up items by display name.
            let bin: IShellItem =
                SHGetKnownFolderItem(&FOLDERID_RecycleBinFolder, KF_FLAG_DEFAULT, None)?;
            let wide_id = wide(id);
            let source: IShellItem =
                SHCreateItemFromRelativeName(&bin, PCWSTR(wide_id.as_ptr()), None)?;
            let parent = shell_item(path.parent().ok_or(E_ABORT)?.as_os_str())?;
            let name = wide(path.file_name().ok_or(E_ABORT)?);
            // A race with a new same-name file must never silently replace it.
            operation.SetOperationFlags(flags | FOF_RENAMEONCOLLISION)?;
            operation.MoveItem(&source, &parent, PCWSTR(name.as_ptr()), &callback)?;
        } else {
            let source = shell_item(path.as_os_str())?;
            operation.SetOperationFlags(flags | FOFX_RECYCLEONDELETE | FOF_WANTNUKEWARNING)?;
            operation.DeleteItem(&source, &callback)?;
        }
        let result = operation.PerformOperations();
        if let Some(item) = sink.result.take() {
            return item;
        }
        result?;
        Err(E_ABORT.into())
    }
}

pub(super) fn recycle(path: &Path, expected: &str) -> Result<OsString, String> {
    perform(path, expected, None)
        .map_err(|error| format!("无法将“{}”移到回收站：{error}", path.display()))
}

pub(super) fn restore(id: &OsStr, path: &Path, expected: &str) -> Result<PathBuf, String> {
    if identity(Path::new(id)).as_deref() != Some(expected) {
        return Err("回收站中的原项目已被移走或替换。".into());
    }
    perform(path, expected, Some(id))
        .map(PathBuf::from)
        .map_err(|error| format!("无法从回收站恢复“{}”：{error}", path.display()))
}
