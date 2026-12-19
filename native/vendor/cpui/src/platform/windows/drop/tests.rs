use std::cell::Cell;
use std::mem::ManuallyDrop;
use std::path::PathBuf;
use std::rc::Rc;

use windows::Win32::Foundation::POINTL;
use windows::Win32::System::Com::{IDataObject, STGMEDIUM, STGMEDIUM_0, TYMED_HGLOBAL};
use windows::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock};
use windows::Win32::System::Ole::{
    CF_DIB, CF_DIBV5, CF_HDROP, CF_UNICODETEXT, DROPEFFECT_COPY, DROPEFFECT_LINK, DROPEFFECT_MOVE,
    DROPEFFECT_NONE, IDropTarget, MK_ALT,
};
use windows::Win32::System::SystemServices::{
    MK_CONTROL, MK_RBUTTON, MK_SHIFT, MODIFIERKEYS_FLAGS,
};
use windows::Win32::UI::Shell::SHCreateDataObject;
use windows_sys::Win32::UI::WindowsAndMessaging::{CreateWindowExW, DestroyWindow, WS_POPUP};

use super::{DropEffect, DropState, DropTarget, Offer, Shared, Target, format, parse};
use crate::clipboard::rgba_dib;

fn wide(s: &str) -> Vec<u8> {
    s.encode_utf16()
        .chain([0])
        .flat_map(u16::to_le_bytes)
        .collect()
}

/// A private OLE object, never installed on the user's clipboard.
fn object() -> IDataObject {
    assert!(super::init_ole());
    // SAFETY: OLE is initialized. The shell object has no folder, child IDs or delegate.
    unsafe { SHCreateDataObject(None, None, None) }.unwrap()
}

fn put(data: &IDataObject, id: u16, index: i32, bytes: &[u8]) {
    let mut request = format(id);
    request.lindex = index;
    // SAFETY: copy exactly the allocated length, then hand the medium to the shell object.
    unsafe {
        let global = GlobalAlloc(GMEM_MOVEABLE, bytes.len()).unwrap();
        let ptr = GlobalLock(global);
        assert!(!ptr.is_null());
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), ptr.cast(), bytes.len());
        let _ = GlobalUnlock(global);
        let medium = STGMEDIUM {
            tymed: TYMED_HGLOBAL.0 as u32,
            u: STGMEDIUM_0 { hGlobal: global },
            pUnkForRelease: ManuallyDrop::new(None),
        };
        data.SetData(&request, &medium, true).unwrap();
    }
}

fn descriptor(name: &str, size: u64) -> Vec<u8> {
    let mut record = vec![0; 592];
    record[0] = 0x40;
    record[64..68].copy_from_slice(&((size >> 32) as u32).to_le_bytes());
    record[68..72].copy_from_slice(&(size as u32).to_le_bytes());
    let name = wide(name);
    record[72..72 + name.len()].copy_from_slice(&name);
    record
}

#[test]
fn descriptors_keep_indices_sizes_and_utf16_names_and_reject_short_or_excessive_lists() {
    let mut folder = descriptor("folder", 0);
    folder[0] = 4;
    folder[36] = 0x10;
    let mut bytes = 3u32.to_le_bytes().to_vec();
    bytes.extend(folder);
    bytes.extend(descriptor("图🦀.jpg", (1 << 32) + 7));
    let mut unknown = descriptor("z", 42);
    unknown[0] = 0;
    bytes.extend(unknown);
    let files = parse::descriptors(&bytes).unwrap();
    assert_eq!(files.len(), 2);
    assert_eq!(files[0].index, 1);
    assert_eq!(files[0].name, "图🦀.jpg");
    assert_eq!(files[0].size, Some((1 << 32) + 7));
    assert_eq!(files[1].size, None);
    bytes.pop();
    assert!(parse::descriptors(&bytes).is_none());
    assert!(parse::descriptors(&u32::MAX.to_le_bytes()).is_none());
}

#[test]
fn html_uses_utf8_byte_offsets_and_does_not_read_headers_from_markup() {
    let prefix = "Version:1.0\r\nStartHTML:-1\r\nStartFragment:0000000000\r\nEndFragment:0000000000\r\nSourceURL:https://example.org/图/\r\n<p>选中";
    let fragment = "<img src=\"a.png\">é";
    let header = prefix
        .replacen("0000000000", &format!("{:010}", prefix.len()), 1)
        .replacen(
            "0000000000",
            &format!("{:010}", prefix.len() + fragment.len()),
            1,
        );
    let html = parse::html(format!("{header}{fragment}</p>\0padding").as_bytes()).unwrap();
    assert_eq!(html.fragment, fragment);
    assert_eq!(html.source_url.as_deref(), Some("https://example.org/图/"));
    let fallback = b"StartFragment:-1\nEndFragment:-1\n<html>\nSourceURL:fake\n<!--StartFragment-->a<!--EndFragment--></html>";
    let html = parse::html(fallback).unwrap();
    assert_eq!(html.fragment, "a");
    assert_eq!(html.source_url, None);
    assert!(parse::html(b"StartFragment:1000\nEndFragment:12\nabc").is_none());
    assert!(parse::html(b"<!--StartFragment-->truncated").is_none());
}

#[test]
fn dib_to_png_preserves_explicit_transparency_and_ignores_legacy_padding() {
    for alpha in [0, 128, 255] {
        let rgba = [255, 0, 3, alpha];
        let dib = rgba_dib(1, 1, &rgba);
        let png = parse::dib(&dib).unwrap();
        assert_eq!(cpui_render::png::decode(png.png(), 1024).unwrap().2, rgba);
        assert!(parse::dib(&dib[..dib.len() - 1]).is_none());
    }
    let mut legacy = vec![0; 40];
    legacy[0] = 40;
    legacy[4] = 1;
    legacy[8] = 1;
    legacy[12] = 1;
    legacy[14] = 32;
    legacy.extend([1, 2, 3, 0]);
    let png = parse::dib(&legacy).unwrap();
    assert_eq!(
        cpui_render::png::decode(png.png(), 1024).unwrap().2,
        [3, 2, 1, 255]
    );
    legacy[4..8].copy_from_slice(&i32::MAX.to_le_bytes());
    assert!(parse::dib(&legacy).is_none());
}

#[test]
fn drop_target_tracks_pointer_button_modifiers_and_each_drags_effect() {
    let class: Vec<u16> = "STATIC\0".encode_utf16().collect();
    // SAFETY: a window of a system class, destroyed below.
    let handle = unsafe {
        CreateWindowExW(
            0,
            class.as_ptr(),
            class.as_ptr(),
            WS_POPUP,
            100,
            50,
            200,
            100,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null(),
        )
    };
    assert!(!handle.is_null());
    let redraws = Rc::new(Cell::new(0));
    let counted = redraws.clone();
    let shared = Rc::new(Shared {
        handle,
        scale: Box::new(|| 2.0),
        redraw: Box::new(move || counted.set(counted.get() + 1)),
        state: DropState::default(),
        drag: Default::default(),
    });
    let target: IDropTarget = Target(shared.clone()).into();
    let window = DropTarget { shared };
    let data = object();
    put(&data, CF_UNICODETEXT.0, -1, &wide("a link\r\nsecond line"));
    let keys = MODIFIERKEYS_FLAGS(0);
    let at = POINTL { x: 120, y: 70 };
    let all = DROPEFFECT_COPY | DROPEFFECT_MOVE | DROPEFFECT_LINK;
    let mut effect = all;
    // SAFETY: live target and data object, with valid input and output values.
    unsafe {
        super::RegisterDragDrop(super::ComWindow(handle), &target).unwrap();
        target
            .DragEnter(&data, MK_RBUTTON | MK_CONTROL, at, &mut effect)
            .unwrap();
        assert_eq!(effect, DROPEFFECT_COPY);
        let drops = window.take().unwrap();
        let hover = drops.hover.unwrap();
        assert!(
            hover.kinds.text && !hover.kinds.files && hover.ctrl && hover.right_button,
            "{hover:?}"
        );
        assert_eq!(hover.at, (10.0, 10.0));
        assert!(redraws.get() > 0);
        let feedback = drops.feedback.unwrap();
        for (choice, expected) in [
            (DropEffect::None, DROPEFFECT_NONE),
            (DropEffect::Move, DROPEFFECT_MOVE),
            (DropEffect::Link, DROPEFFECT_LINK),
        ] {
            *feedback.effect.lock().unwrap() = choice;
            effect = all;
            target.DragOver(keys, at, &mut effect).unwrap();
            assert_eq!(effect, expected);
            let hover = window.take().unwrap().hover.unwrap();
            assert!(hover.right_button && !hover.ctrl);
        }
        effect = DROPEFFECT_COPY;
        target.DragOver(keys, at, &mut effect).unwrap();
        assert_eq!(effect, DROPEFFECT_NONE);
        effect = all;
        target
            .Drop(
                &data,
                MODIFIERKEYS_FLAGS(MK_SHIFT.0 | MK_ALT),
                at,
                &mut effect,
            )
            .unwrap();
        assert_eq!(effect, DROPEFFECT_LINK);
        let drops = window.take().unwrap();
        assert!(drops.hover.is_none() && drops.feedback.is_none());
        let (info, payload) = drops.event.unwrap();
        assert_eq!(payload.text.as_deref(), Some("a link\nsecond line"));
        assert!(info.right_button && info.shift && info.alt && !info.ctrl);
        assert_eq!(info.at, (10.0, 10.0));
        assert!(window.take().is_none());

        let files = object();
        let mut paths: Vec<u8> = [20u32, 0, 0, 0, 1]
            .into_iter()
            .flat_map(u32::to_le_bytes)
            .collect();
        paths.extend(wide("C:\\Temp\\a.txt\0C:\\Temp\\b.txt\0"));
        put(&files, CF_HDROP.0, -1, &paths);
        put(&files, CF_UNICODETEXT.0, -1, &wide("names"));
        effect = all;
        target.DragEnter(&files, keys, at, &mut effect).unwrap();
        assert_eq!(effect, DROPEFFECT_COPY);
        let drops = window.take().unwrap();
        let hover = drops.hover.unwrap();
        assert!(hover.kinds.files && !hover.kinds.text && !hover.right_button);
        let names = [r"C:\Temp\a.txt", r"C:\Temp\b.txt"];
        let feedback = drops.feedback.unwrap();
        assert_eq!(feedback.names, names);
        assert_eq!(*feedback.paths, names.map(PathBuf::from));
        target.Drop(&files, keys, at, &mut effect).unwrap();
        assert_eq!(
            window.take().unwrap().event.unwrap().1.files,
            names.map(PathBuf::from)
        );

        effect = DROPEFFECT_MOVE;
        target.DragEnter(&data, keys, at, &mut effect).unwrap();
        assert_eq!(effect, DROPEFFECT_NONE);
        assert!(window.take().unwrap().hover.is_some());
        target.DragLeave().unwrap();
        assert!(window.take().unwrap().hover.is_none());
        effect = all;
        target.DragEnter(&data, keys, at, &mut effect).unwrap();
        *window
            .take()
            .unwrap()
            .feedback
            .unwrap()
            .effect
            .lock()
            .unwrap() = DropEffect::None;
        target.Drop(&data, keys, at, &mut effect).unwrap();
        assert_eq!(effect, DROPEFFECT_NONE);
        assert!(window.take().unwrap().event.is_none());
        drop(window);
        DestroyWindow(handle);
    }
}

#[test]
fn original_file_and_png_are_both_available_along_with_markup_and_url() {
    let data = object();
    let f = super::data::formats();
    let mut group = 1u32.to_le_bytes().to_vec();
    group.extend(descriptor("original.jpg", 3));
    put(&data, f.descriptor, -1, &group);
    let dib = rgba_dib(1, 1, &[1, 2, 3, 127]);
    let png = parse::dib(&rgba_dib(1, 1, &[9; 4])).unwrap();
    put(&data, CF_DIBV5.0, -1, &dib);
    put(&data, f.png, -1, png.png());
    put(&data, f.url, -1, &wide("https://example.org/图"));
    put(
        &data,
        f.html,
        -1,
        b"<!--StartFragment--><img><!--EndFragment-->\0",
    );
    let offer = Offer::new(&data);
    assert!(offer.kinds.files && offer.kinds.images && offer.kinds.url && offer.kinds.html);
    assert_eq!(offer.names(), ["original.jpg"]);
    assert!(offer.paths.is_empty());
    put(&data, f.contents, 0, b"abc\0padding");
    let payload = offer.read(&data).unwrap();
    assert_eq!(payload.virtual_files[0].bytes, b"abc");
    assert_eq!(payload.image.unwrap(), png);
    assert_eq!(payload.url.as_deref(), Some("https://example.org/图"));
    assert_eq!(payload.html.unwrap().fragment, "<img>");

    let data = object();
    put(&data, f.png, -1, b"truncated");
    put(&data, CF_DIBV5.0, -1, &dib);
    put(&data, CF_DIB.0, -1, &rgba_dib(1, 1, &[255; 4]));
    assert_eq!(
        Offer::new(&data).read(&data).unwrap().image,
        parse::dib(&dib)
    );
    let data = object();
    put(&data, CF_DIB.0, -1, &dib);
    assert_eq!(
        Offer::new(&data).read(&data).unwrap().image,
        parse::dib(&dib)
    );
}

#[test]
fn streams_rewind_and_storage_round_trips_in_memory_with_hard_limits() {
    use windows::Win32::System::Com::StructuredStorage::{
        CreateILockBytesOnHGlobal, CreateStreamOnHGlobal, StgCreateDocfileOnILockBytes,
        StgOpenStorageOnILockBytes,
    };
    use windows::Win32::System::Com::{
        STGM_CREATE, STGM_READ, STGM_READWRITE, STGM_SHARE_EXCLUSIVE,
    };
    use windows::Win32::System::Com::{TYMED_ISTORAGE, TYMED_ISTREAM};
    use windows::core::w;

    assert!(super::init_ole());
    let body = vec![0x5au8; 65537];
    let attachment = |tymed: u32, u: STGMEDIUM_0| {
        let medium = super::data::Medium(STGMEDIUM {
            tymed,
            u,
            ..Default::default()
        });
        let mut work = parse::MAX_TOTAL;
        let bytes =
            super::data::read_contents(medium, Some(body.len() as u64), parse::MAX_ITEM, &mut work)
                .unwrap();
        assert_eq!(work, parse::MAX_TOTAL - bytes.len());
        bytes
    };
    // SAFETY: the OLE objects own their memory. Each buffer is valid for its stated length.
    unsafe {
        let stream = CreateStreamOnHGlobal(Default::default(), true).unwrap();
        stream
            .Write(body.as_ptr().cast(), body.len() as u32, None)
            .ok()
            .unwrap();
        assert_eq!(super::data::stream(&stream, body.len()).unwrap(), body);
        assert!(super::data::stream(&stream, body.len() - 1).is_none());
        assert_eq!(
            attachment(
                TYMED_ISTREAM.0 as u32,
                STGMEDIUM_0 {
                    pstm: ManuallyDrop::new(Some(stream)),
                }
            ),
            body
        );

        let backing = CreateILockBytesOnHGlobal(None, true).unwrap();
        let create = STGM_CREATE | STGM_READWRITE | STGM_SHARE_EXCLUSIVE;
        let storage = StgCreateDocfileOnILockBytes(&backing, create, 0).unwrap();
        let entry = storage.CreateStream(w!("body"), create, 0, 0).unwrap();
        entry
            .Write(body.as_ptr().cast(), body.len() as u32, None)
            .ok()
            .unwrap();
        drop(entry);
        storage.Commit(0).unwrap();
        assert!(super::storage::contents(&storage, 4096).is_none());
        let serialized = attachment(
            TYMED_ISTORAGE.0 as u32,
            STGMEDIUM_0 {
                pstg: ManuallyDrop::new(Some(storage)),
            },
        );
        let copy = CreateILockBytesOnHGlobal(None, true).unwrap();
        copy.WriteAt(0, serialized.as_ptr().cast(), serialized.len() as u32, None)
            .unwrap();
        let read = STGM_READ | STGM_SHARE_EXCLUSIVE;
        let reopened = StgOpenStorageOnILockBytes(&copy, None, read, None, None).unwrap();
        let entry = reopened.OpenStream(w!("body"), None, read, 0).unwrap();
        assert_eq!(super::data::stream(&entry, parse::MAX_ITEM).unwrap(), body);
    }
}
