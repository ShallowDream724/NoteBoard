//! File layout and trust manifest shared by the two desktop frontends.
use std::{
    fs,
    io::{self, Read},
    path::{Path, PathBuf},
};

pub const FONT_PACK_ID: &str = "core";
pub const FONT_PACK_VERSION: &str = "1.0.0";

pub struct FontFileSpec {
    pub name: &'static str,
    pub size: u64,
    pub sha256: &'static str,
    pub family: &'static str,
    pub weight: &'static str,
    pub style: &'static str,
}

pub const FONT_FILES: &[FontFileSpec] = &[
    FontFileSpec {
        name: "JetBrainsMono-Regular.woff2",
        size: 92_164,
        sha256: "a9cb1cd82332b23a47e3a1239d25d13c86d16c4220695e34b243effa999f45f2",
        family: "JetBrains Mono",
        weight: "400",
        style: "normal",
    },
    FontFileSpec {
        name: "JetBrainsMono-Italic.woff2",
        size: 95_864,
        sha256: "cb6a1b246318ed3885d7dffa14a2609297fe80e9b8e500bea33b52fa312a36a4",
        family: "JetBrains Mono",
        weight: "400",
        style: "italic",
    },
    FontFileSpec {
        name: "JetBrainsMono-Bold.woff2",
        size: 94_588,
        sha256: "c503cc5ec5f8b2c7666b7ecda1adf44bd45f2e6579b2eba0fc292150416588a2",
        family: "JetBrains Mono",
        weight: "700",
        style: "normal",
    },
    FontFileSpec {
        name: "JetBrainsMono-BoldItalic.woff2",
        size: 98_152,
        sha256: "3a013466c0eee979fb9d42c2d7a8887cd3645dc8b897cfc5b71781cf982efc5a",
        family: "JetBrains Mono",
        weight: "700",
        style: "italic",
    },
    FontFileSpec {
        name: "MapleMonoNormal-NF-CN-Regular.ttf",
        size: 18_102_808,
        sha256: "0a02d131cf514418c560b516fe53094a1b2ac94a54771cd817b44d61a924ed9b",
        family: "Maple Mono Normal NF CN",
        weight: "400",
        style: "normal",
    },
    FontFileSpec {
        name: "MapleMonoNormal-NF-CN-Bold.ttf",
        size: 17_957_868,
        sha256: "ab69a5e2abc5de7c031d2409f674e7a5957ae88f50c5d4ecb07c8e84f79ece07",
        family: "Maple Mono Normal NF CN",
        weight: "700",
        style: "normal",
    },
];

pub fn root(app_data: &Path) -> PathBuf {
    if !cfg!(debug_assertions) && cfg!(windows) {
        if let Ok(local) = std::env::var("LOCALAPPDATA") {
            let local = local.trim();
            if !local.is_empty() {
                return PathBuf::from(local).join("com.crazyfigure.noteboard/font-packs");
            }
        }
    }
    app_data.join("font-packs")
}

pub fn pack_version_dir(root: &Path) -> PathBuf {
    root.join(FONT_PACK_ID).join(FONT_PACK_VERSION)
}

pub fn verify_installed_pack(version_dir: &Path) -> Result<(), String> {
    use sha2::{Digest, Sha256};
    for spec in FONT_FILES {
        let file = fs::File::open(version_dir.join("fonts").join(spec.name))
            .map_err(|_| format!("font_pack_error:missing_file:{}", spec.name))?;
        let metadata = file
            .metadata()
            .map_err(|error| format!("font_pack_error:read:{error}"))?;
        if !metadata.is_file() || metadata.len() != spec.size {
            return Err(format!("font_pack_error:invalid_file:{}", spec.name));
        }
        let mut digest = Sha256::new();
        let bytes = io::copy(&mut file.take(spec.size + 1), &mut digest)
            .map_err(|error| format!("font_pack_error:read:{error}"))?;
        if bytes != spec.size || format!("{:x}", digest.finalize()) != spec.sha256 {
            return Err(format!("font_pack_error:invalid_file:{}", spec.name));
        }
    }
    Ok(())
}

#[cfg(windows)]
pub fn unpack_woff2(input: &[u8]) -> Result<Vec<u8>, String> {
    use windows::Win32::Graphics::DirectWrite::{
        DWRITE_CONTAINER_TYPE_WOFF2, DWRITE_FACTORY_TYPE_SHARED, DWriteCreateFactory,
        IDWriteFactory5,
    };
    let length = u32::try_from(input.len()).map_err(|error| error.to_string())?;
    let factory: IDWriteFactory5 = unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED) }
        .map_err(|error| error.to_string())?;
    let stream = unsafe {
        factory.UnpackFontFile(DWRITE_CONTAINER_TYPE_WOFF2, input.as_ptr().cast(), length)
    }
    .map_err(|error| error.to_string())?;
    let size = unsafe { stream.GetFileSize() }.map_err(|error| error.to_string())?;
    if size == 0 || size > 8 * 1024 * 1024 {
        return Err("无效的字体解包大小".into());
    }
    let (mut pointer, mut context) = (std::ptr::null_mut(), std::ptr::null_mut());
    // DirectWrite owns the stream and fragment through the corresponding release call.
    unsafe { stream.ReadFileFragment(&mut pointer, 0, size, &mut context) }
        .map_err(|error| error.to_string())?;
    let bytes = if pointer.is_null() {
        Vec::new()
    } else {
        unsafe { std::slice::from_raw_parts(pointer.cast(), size as usize) }.to_vec()
    };
    unsafe { stream.ReleaseFileFragment(context) };
    if bytes.is_empty() {
        Err("无法读取解包字体".into())
    } else {
        Ok(bytes)
    }
}
