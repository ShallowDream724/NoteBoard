//! One IDataObject reader for both OLE drops and clipboard snapshots.

use std::path::PathBuf;
use std::sync::{Arc, OnceLock};

use windows::Win32::System::Com::{
    DVASPECT_CONTENT, FORMATETC, IDataObject, IStream, STGMEDIUM, STREAM_SEEK_SET, TYMED_HGLOBAL,
    TYMED_ISTORAGE, TYMED_ISTREAM,
};
use windows::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
use windows::Win32::System::Ole::{CF_DIB, CF_DIBV5, CF_HDROP, CF_UNICODETEXT, ReleaseStgMedium};
use windows::Win32::UI::Shell::{DragQueryFileW, HDROP};
use windows_sys::Win32::System::DataExchange::RegisterClipboardFormatW;

use super::parse::{self, Descriptor, MAX_ITEM, MAX_ITEMS, MAX_TOTAL};
use super::{Kinds, storage};
use crate::{ClipboardImage, TransferData, VirtualFile};

pub(super) struct Formats {
    pub descriptor: u16,
    pub contents: u16,
    pub png: u16,
    pub html: u16,
    pub url: u16,
}

pub(super) fn formats() -> &'static Formats {
    static FORMATS: OnceLock<Formats> = OnceLock::new();
    FORMATS.get_or_init(|| {
        let register = |name: &str| {
            let wide: Vec<_> = name.encode_utf16().chain([0]).collect();
            // SAFETY: a NUL-terminated format name copied by the system.
            unsafe { RegisterClipboardFormatW(wide.as_ptr()) as u16 }
        };
        Formats {
            descriptor: register("FileGroupDescriptorW"),
            contents: register("FileContents"),
            png: register("PNG"),
            html: register("HTML Format"),
            url: register("UniformResourceLocatorW"),
        }
    })
}

pub(in crate::platform::windows) fn format(clipboard: u16) -> FORMATETC {
    FORMATETC {
        cfFormat: clipboard,
        ptd: std::ptr::null_mut(),
        dwAspect: DVASPECT_CONTENT.0,
        lindex: -1,
        tymed: TYMED_HGLOBAL.0 as u32,
    }
}

pub(super) struct Medium(pub(super) STGMEDIUM);

impl Drop for Medium {
    fn drop(&mut self) {
        // SAFETY: one release for each successful GetData, including custom release owners.
        unsafe { ReleaseStgMedium(&mut self.0) };
    }
}

impl Medium {
    fn get(data: &IDataObject, request: FORMATETC) -> Option<Self> {
        if request.cfFormat == 0 {
            return None;
        }
        // SAFETY: the format is valid for the duration of the call.
        unsafe { data.GetData(&request) }.ok().map(Self)
    }

    fn global<T>(&self, limit: usize, read: impl FnOnce(&[u8]) -> Option<T>) -> Option<T> {
        if self.0.tymed != TYMED_HGLOBAL.0 as u32 {
            return None;
        }
        // SAFETY: the checked tag selects hGlobal. The slice cannot escape the lock.
        unsafe {
            let global = self.0.u.hGlobal;
            let size = GlobalSize(global);
            if size == 0 || size > limit {
                return None;
            }
            let ptr = GlobalLock(global);
            if ptr.is_null() {
                return None;
            }
            let result = read(std::slice::from_raw_parts(ptr.cast(), size));
            let _ = GlobalUnlock(global);
            result
        }
    }
}

pub(in crate::platform::windows) fn files_of(data: &IDataObject) -> Vec<PathBuf> {
    use std::os::windows::ffi::OsStringExt;
    let Some(medium) = Medium::get(data, format(CF_HDROP.0)) else {
        return Vec::new();
    };
    medium
        .global(4 << 20, |bytes| {
            // Check the DROPFILES header and terminator before asking the shell to decode either
            // ANSI or UTF-16. Keep one extra path for apps that report exceeding a 256-file limit.
            let start = u32::from_le_bytes(bytes.get(..4)?.try_into().ok()?) as usize;
            let wide = bytes.get(16..20)? != [0; 4];
            let list = bytes.get(start..)?;
            let terminated = if wide {
                start % 2 == 0 && list.as_chunks::<2>().0.windows(2).any(|w| w == [[0; 2]; 2])
            } else {
                list.windows(2).any(|w| w == [0; 2])
            };
            if start < 20 || !terminated {
                return None;
            }
            // SAFETY: the medium holds a live HDROP and each path is read into a sized buffer.
            unsafe {
                let drop = HDROP(medium.0.u.hGlobal.0);
                let count = DragQueryFileW(drop, u32::MAX, None).min(MAX_ITEMS as u32 + 1);
                let mut files = Vec::with_capacity(count as usize);
                for i in 0..count {
                    let length = DragQueryFileW(drop, i, None) as usize;
                    if !(1..=32767).contains(&length) {
                        return None;
                    }
                    let mut path = vec![0u16; length + 1];
                    let copied = DragQueryFileW(drop, i, Some(&mut path)) as usize;
                    if copied != length {
                        return None;
                    }
                    files.push(PathBuf::from(std::ffi::OsString::from_wide(
                        &path[..copied],
                    )));
                }
                Some(files)
            }
        })
        .unwrap_or_default()
}

pub(in crate::platform::windows) fn text_of(data: &IDataObject) -> Option<String> {
    Medium::get(data, format(CF_UNICODETEXT.0))?
        .global(8 << 20, parse::wide)
        .map(crate::platform::unix_newlines)
}

fn has(data: &IDataObject, id: u16) -> bool {
    // SAFETY: a live data object and a valid format. Some providers return S_FALSE for absence.
    id != 0 && unsafe { data.QueryGetData(&format(id)) } == windows::Win32::Foundation::S_OK
}

pub(in crate::platform::windows) fn kinds_of(data: &IDataObject) -> Kinds {
    let f = formats();
    let has = |id| has(data, id);
    let files = has(CF_HDROP.0) || has(f.descriptor);
    Kinds {
        files,
        images: has(f.png) || has(CF_DIBV5.0) || has(CF_DIB.0),
        html: has(f.html),
        url: has(f.url),
        text: !files && has(CF_UNICODETEXT.0),
    }
}

/// Cache only names and sizes at drag entry. No FileContents, image or text request until Drop.
pub(super) struct Offer {
    pub kinds: Kinds,
    pub paths: Arc<Vec<PathBuf>>,
    descriptors: Vec<Descriptor>,
}

impl Offer {
    pub fn new(data: &IDataObject) -> Self {
        let kinds = kinds_of(data);
        let mut files = Vec::new();
        let mut descriptors = Vec::new();
        if kinds.files && has(data, CF_HDROP.0) {
            files = files_of(data);
        }
        if kinds.files && has(data, formats().descriptor) {
            descriptors = Medium::get(data, format(formats().descriptor))
                .and_then(|m| m.global(256 << 10, parse::descriptors))
                .unwrap_or_default();
        }
        Self {
            kinds,
            paths: Arc::new(files),
            descriptors,
        }
    }

    pub fn names(&self) -> Vec<String> {
        self.paths
            .iter()
            .map(|p| p.to_string_lossy().into_owned())
            .chain(self.descriptors.iter().map(|d| d.name.clone()))
            .collect()
    }

    pub fn read(self, data: &IDataObject) -> Option<TransferData> {
        let mut remaining = MAX_TOTAL;
        for path in self.paths.iter() {
            remaining = remaining.checked_sub(path.as_os_str().len())?;
        }
        let mut result = TransferData {
            files: Arc::unwrap_or_clone(self.paths),
            ..Default::default()
        };
        // Bound discarded reads too, including oversized streams without a declared size.
        let mut work = MAX_TOTAL;
        for descriptor in self.descriptors {
            let Some(room) = remaining.checked_sub(descriptor.name.len()) else {
                break;
            };
            let limit = room.min(MAX_ITEM).min(work);
            if limit == 0 {
                break;
            }
            if descriptor.size.is_some_and(|size| size > limit as u64) {
                continue;
            }
            if let Some(bytes) = contents(data, &descriptor, limit, &mut work) {
                remaining = room - bytes.len();
                result.virtual_files.push(VirtualFile {
                    name: descriptor.name,
                    bytes,
                });
            }
        }
        let f = formats();
        if self.kinds.images && remaining > 0 {
            result.image = image(data, remaining.min(MAX_ITEM));
            if let Some(image) = &result.image {
                remaining -= image.png().len();
            }
        }
        if self.kinds.html && remaining > 0 {
            result.html = Medium::get(data, format(f.html))
                .and_then(|m| m.global(remaining.min(MAX_ITEM), parse::html));
            if let Some(html) = &result.html {
                remaining -= html.fragment.len() + html.source_url.as_deref().map_or(0, str::len);
            }
        }
        if self.kinds.url && remaining > 0 {
            result.url = Medium::get(data, format(f.url))
                .and_then(|m| m.global(128 << 10, parse::wide))
                .filter(|s| s.len() <= remaining);
            remaining -= result.url.as_deref().map_or(0, str::len);
        }
        if self.kinds.text && remaining > 0 {
            result.text = text_of(data).filter(|t| t.len() <= remaining);
        }
        (result != TransferData::default()).then_some(result)
    }
}

fn image(data: &IDataObject, limit: usize) -> Option<ClipboardImage> {
    if let Some(image) = Medium::get(data, format(formats().png))
        .and_then(|m| m.global(MAX_ITEM, |bytes| ClipboardImage::from_png(bytes.to_vec())))
        .filter(|image| image.png().len() <= limit)
    {
        return Some(image);
    }
    [CF_DIBV5, CF_DIB].into_iter().find_map(|id| {
        Medium::get(data, format(id.0))?
            .global(MAX_ITEM + 4096, parse::dib)
            .filter(|image| image.png().len() <= limit)
    })
}

fn contents(
    data: &IDataObject,
    file: &Descriptor,
    limit: usize,
    work: &mut usize,
) -> Option<Vec<u8>> {
    let request = FORMATETC {
        lindex: file.index,
        tymed: (TYMED_HGLOBAL.0 | TYMED_ISTREAM.0 | TYMED_ISTORAGE.0) as u32,
        ..format(formats().contents)
    };
    let medium = Medium::get(data, request).or_else(|| {
        // Some providers only accept a single medium flag, even for FileContents.
        [TYMED_ISTREAM, TYMED_HGLOBAL, TYMED_ISTORAGE]
            .into_iter()
            .find_map(|tymed| {
                Medium::get(
                    data,
                    FORMATETC {
                        tymed: tymed.0 as u32,
                        ..request
                    },
                )
            })
    })?;
    read_contents(medium, file.size, limit, work)
}

pub(super) fn read_contents(
    medium: Medium,
    size: Option<u64>,
    limit: usize,
    work: &mut usize,
) -> Option<Vec<u8>> {
    let tag = medium.0.tymed;
    // SAFETY: each tag selects its own union member. Borrow the interface until ReleaseStgMedium.
    unsafe {
        if tag == TYMED_ISTREAM.0 as u32 {
            let bytes = stream(medium.0.u.pstm.as_ref()?, limit);
            *work -= bytes.as_ref().map_or(limit, Vec::len);
            return bytes.filter(|b| size.is_none_or(|n| n == b.len() as u64));
        }
        if tag == TYMED_ISTORAGE.0 as u32 {
            let bytes = storage::contents(medium.0.u.pstg.as_ref()?, limit);
            *work -= bytes.as_ref().map_or(limit, Vec::len);
            return bytes;
        }
    }
    // HGLOBAL may include allocation padding. FD_FILESIZE is authoritative when present.
    medium.global(limit + 4096, |bytes| {
        let len = size.map_or(bytes.len(), |n| n as usize);
        if len > limit {
            return None;
        }
        let bytes = bytes.get(..len)?;
        *work -= len;
        Some(bytes.to_vec())
    })
}

pub(super) fn stream(source: &IStream, limit: usize) -> Option<Vec<u8>> {
    let mut bytes = Vec::new();
    let mut chunk = [0u8; 64 << 10];
    // SAFETY: a live stream. Some sources expose only sequential access and start at zero.
    let _ = unsafe { source.Seek(0, STREAM_SEEK_SET, None) };
    // Bound calls as well as bytes, even for providers returning one byte per successful read.
    for _ in 0..4096 {
        let request = chunk.len().min(limit - bytes.len() + 1);
        let mut read = 0;
        // SAFETY: request never exceeds the buffer length, and read points to a valid count.
        let status =
            unsafe { source.Read(chunk.as_mut_ptr().cast(), request as u32, Some(&mut read)) };
        let read = read as usize;
        if status.is_err() || read > request || bytes.len() + read > limit {
            return None;
        }
        bytes.extend_from_slice(&chunk[..read]);
        if read == 0 || status == windows::Win32::Foundation::S_FALSE {
            return Some(bytes);
        }
    }
    None
}
