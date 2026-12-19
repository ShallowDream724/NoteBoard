//! Serialize TYMED_ISTORAGE as an in-memory compound document. The standard HGLOBAL
//! implementation of ILockBytes grows without a limit, even during IStorage::CopyTo.

use std::ffi::c_void;
use std::sync::{Arc, Mutex};

use windows::Win32::Foundation::{E_NOTIMPL, E_POINTER, STG_E_MEDIUMFULL};
use windows::Win32::System::Com::StructuredStorage::{
    ILockBytes, ILockBytes_Impl, IStorage, StgCreateDocfileOnILockBytes,
};
use windows::Win32::System::Com::{
    STATSTG, STGC_DEFAULT, STGM_CREATE, STGM_READWRITE, STGM_SHARE_EXCLUSIVE, STGTY_LOCKBYTES,
};
use windows::core::{Result, implement};

pub(super) fn contents(source: &IStorage, limit: usize) -> Option<Vec<u8>> {
    let bytes = Arc::new(Mutex::new(Vec::new()));
    let backing: ILockBytes = Buffer {
        bytes: bytes.clone(),
        limit,
    }
    .into();
    let mode = STGM_CREATE | STGM_READWRITE | STGM_SHARE_EXCLUSIVE;
    // SAFETY: both storages and the private backing object live through commit. Direct mode
    // on ILockBytes keeps the document in memory, including its header and allocation tables.
    unsafe {
        let destination = StgCreateDocfileOnILockBytes(&backing, mode, 0).ok()?;
        source.CopyTo(None, None, &destination).ok()?;
        destination.Commit(STGC_DEFAULT.0 as u32).ok()?;
    }
    drop(backing);
    Arc::try_unwrap(bytes).ok()?.into_inner().ok()
}

#[implement(ILockBytes)]
struct Buffer {
    bytes: Arc<Mutex<Vec<u8>>>,
    limit: usize,
}

impl ILockBytes_Impl for Buffer_Impl {
    fn ReadAt(&self, offset: u64, out: *mut c_void, count: u32, read: *mut u32) -> Result<()> {
        let bytes = self.bytes.lock().unwrap();
        let start = offset.min(bytes.len() as u64) as usize;
        let len = (count as usize).min(bytes.len() - start);
        if len != 0 && out.is_null() {
            return Err(E_POINTER.into());
        }
        // SAFETY: the storage engine supplies count writable bytes and an optional count pointer.
        unsafe {
            if len != 0 {
                std::ptr::copy_nonoverlapping(bytes.as_ptr().add(start), out.cast(), len);
            }
            if !read.is_null() {
                *read = len as u32;
            }
        }
        Ok(())
    }

    fn WriteAt(
        &self,
        offset: u64,
        src: *const c_void,
        count: u32,
        written: *mut u32,
    ) -> Result<()> {
        if offset.saturating_add(u64::from(count)) > self.limit as u64 {
            return Err(STG_E_MEDIUMFULL.into());
        }
        if count != 0 && src.is_null() {
            return Err(E_POINTER.into());
        }
        let mut bytes = self.bytes.lock().unwrap();
        let end = offset as usize + count as usize;
        if end > bytes.len() {
            bytes.resize(end, 0);
        }
        // SAFETY: the engine supplies count readable bytes. The checked extent is allocated.
        unsafe {
            if count != 0 {
                std::ptr::copy_nonoverlapping(
                    src.cast(),
                    bytes.as_mut_ptr().add(offset as usize),
                    count as usize,
                );
            }
            if !written.is_null() {
                *written = count;
            }
        }
        Ok(())
    }

    fn SetSize(&self, size: u64) -> Result<()> {
        if size > self.limit as u64 {
            return Err(STG_E_MEDIUMFULL.into());
        }
        self.bytes.lock().unwrap().resize(size as usize, 0);
        Ok(())
    }

    fn Stat(&self, stat: *mut STATSTG, _: u32) -> Result<()> {
        if stat.is_null() {
            return Err(E_POINTER.into());
        }
        // SAFETY: the caller provides a writable STATSTG. No name or region locking is offered.
        unsafe {
            stat.write(STATSTG {
                r#type: STGTY_LOCKBYTES.0 as u32,
                cbSize: self.bytes.lock().unwrap().len() as u64,
                ..Default::default()
            });
        }
        Ok(())
    }

    fn Flush(&self) -> Result<()> {
        Ok(())
    }

    fn LockRegion(&self, _: u64, _: u64, _: u32) -> Result<()> {
        Err(E_NOTIMPL.into())
    }

    fn UnlockRegion(&self, _: u64, _: u64, _: u32) -> Result<()> {
        Err(E_NOTIMPL.into())
    }
}
