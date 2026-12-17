use super::FontFamily;
use crate::dto::UserFontFace;
use std::path::Path;
use windows::core::{w, Interface, Result, HSTRING};
use windows::Win32::Foundation::BOOL;
use windows::Win32::Graphics::DirectWrite::{
    DWriteCreateFactory, IDWriteFactory, IDWriteFactory3, IDWriteFont, IDWriteFont1, IDWriteFont3,
    IDWriteFontFamily, IDWriteLocalFontFileLoader, IDWriteLocalizedStrings,
    DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_FILE_TYPE, DWRITE_FONT_SIMULATIONS_NONE,
    DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_ITALIC, DWRITE_FONT_STYLE_NORMAL,
    DWRITE_FONT_STYLE_OBLIQUE, DWRITE_FONT_WEIGHT_NORMAL,
};

pub(super) fn enumerate() -> Result<Vec<FontFamily>> {
    // The refreshed system collection includes fonts installed for the current user.
    unsafe {
        let factory: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
        let mut collection = None;
        factory.GetSystemFontCollection(&mut collection, true)?;
        let Some(collection) = collection else {
            return Ok(Vec::new());
        };
        Ok((0..collection.GetFontFamilyCount())
            .filter_map(|index| collection.GetFontFamily(index).ok())
            .filter_map(|family| read_family(&family, false))
            .collect())
    }
}

pub(super) fn read_files(paths: &[impl AsRef<Path>]) -> Result<Vec<FontFamily>> {
    if paths.is_empty() {
        return Ok(Vec::new());
    }
    unsafe {
        let factory: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
        let factory3 = factory.cast::<IDWriteFactory3>()?;
        let builder = factory3.CreateFontSetBuilder()?;
        for path in paths {
            let path = HSTRING::from(path.as_ref().as_os_str());
            let Ok(file) = factory.CreateFontFileReference(&path, None) else {
                continue;
            };
            let mut supported = BOOL(0);
            let mut file_type = DWRITE_FONT_FILE_TYPE::default();
            let mut count = 0;
            if file
                .Analyze(&mut supported, &mut file_type, None, &mut count)
                .is_err()
                || !supported.as_bool()
                || count != 1
            {
                continue;
            }
            if let Ok(reference) =
                factory3.CreateFontFaceReference(&file, 0, DWRITE_FONT_SIMULATIONS_NONE)
            {
                let _ = builder.AddFontFaceReference2(&reference);
            }
        }
        let set = builder.CreateFontSet()?;
        let collection = factory3.CreateFontCollectionFromFontSet(&set)?;
        // IDWriteFontCollection1's GetFontFamily returns IDWriteFontFamily1.
        let collection = &*collection;
        Ok((0..collection.GetFontFamilyCount())
            .filter_map(|index| collection.GetFontFamily(index).ok())
            .filter_map(|family| read_family(&family, true))
            .collect())
    }
}

fn read_family(family: &IDWriteFontFamily, from_user_files: bool) -> Option<FontFamily> {
    unsafe {
        let face = family
            .GetFirstMatchingFont(
                DWRITE_FONT_WEIGHT_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                DWRITE_FONT_STYLE_NORMAL,
            )
            .ok()?;
        // Most families only need their regular face inspected. A symbol face
        // can share a family with a text face, so check the rest in that case.
        let face = if face.IsSymbolFont().as_bool() {
            (0..family.GetFontCount())
                .filter_map(|index| family.GetFont(index).ok())
                .find(|face| !face.IsSymbolFont().as_bool())?
        } else {
            face
        };
        let names = family.GetFamilyNames().ok()?;
        let user_faces = if from_user_files || user_face(&face).is_some() {
            (0..family.GetFontCount())
                .filter_map(|index| family.GetFont(index).ok())
                .filter_map(|font| user_face(&font))
                .collect()
        } else {
            Vec::new()
        };
        let family = [w!("zh-cn"), w!("en-us")]
            .into_iter()
            .find_map(|locale| {
                let mut index = 0;
                let mut found = BOOL(0);
                names.FindLocaleName(locale, &mut index, &mut found).ok()?;
                found
                    .as_bool()
                    .then(|| family_name(&names, index))
                    .flatten()
            })
            .or_else(|| family_name(&names, 0))?;
        let mut aliases: Vec<_> = (0..names.GetCount())
            .filter_map(|index| family_name(&names, index))
            .filter(|name| *name != family)
            .collect();
        aliases.sort_unstable();
        aliases.dedup();
        let is_monospace = face
            .cast::<IDWriteFont1>()
            .is_ok_and(|font| font.IsMonospacedFont().as_bool());
        let has_cjk = ['字', '文'].into_iter().all(|character| {
            face.HasCharacter(character as u32)
                .is_ok_and(|has| has.as_bool())
        });
        Some(FontFamily {
            family,
            aliases,
            user_faces,
            is_monospace,
            has_cjk,
        })
    }
}

// Resolve the actual installed file from DirectWrite. A face reference gives
// metadata without mapping every installed font into the browser process.
fn user_face(font: &IDWriteFont) -> Option<UserFontFace> {
    unsafe {
        // Let WebView synthesize missing weights/styles. Registering the regular
        // file as a bold face would silently disable bold for handwritten fonts.
        if font.GetSimulations().0 != 0 {
            return None;
        }
        let reference = font
            .cast::<IDWriteFont3>()
            .ok()?
            .GetFontFaceReference()
            .ok()?;
        let file = reference.GetFontFile().ok()?;
        let loader = file
            .GetLoader()
            .ok()?
            .cast::<IDWriteLocalFontFileLoader>()
            .ok()?;
        let (mut key, mut size) = (std::ptr::null_mut(), 0);
        file.GetReferenceKey(&mut key, &mut size).ok()?;
        let length = loader.GetFilePathLengthFromKey(key, size).ok()? as usize;
        let mut path = vec![0; length + 1];
        loader.GetFilePathFromKey(key, size, &mut path).ok()?;
        let path = String::from_utf16(&path[..length]).ok()?;
        if !is_user_font_file(&path) {
            return None;
        }
        Some(UserFontFace {
            path,
            weight: font.GetWeight().0.clamp(1, 1000) as u16,
            style: match font.GetStyle() {
                DWRITE_FONT_STYLE_ITALIC => "italic",
                DWRITE_FONT_STYLE_OBLIQUE => "oblique",
                _ => "normal",
            }
            .into(),
        })
    }
}

fn is_user_font_file(path: &str) -> bool {
    // DirectWrite may uppercase the whole path. Leave collections to
    // Windows rather than mapping the first face to every family inside.
    let normalized = path.to_ascii_lowercase();
    let source = Path::new(&normalized);
    source
        .parent()
        .is_some_and(|dir| dir.ends_with("microsoft/windows/fonts"))
        && matches!(
            source.extension().and_then(|s| s.to_str()),
            Some("ttf" | "otf")
        )
}

fn family_name(names: &IDWriteLocalizedStrings, index: u32) -> Option<String> {
    unsafe {
        let len = names.GetStringLength(index).ok()? as usize;
        let mut buffer = vec![0; len + 1];
        names.GetString(index, &mut buffer).ok()?;
        let name = String::from_utf16(&buffer[..len]).ok()?;
        let name = name.trim();
        (!name.is_empty() && !name.starts_with('@')).then(|| name.into())
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn user_fonts_allow_normalized_paths_but_exclude_collections_and_system_files() {
        use super::is_user_font_file;
        assert!(is_user_font_file(
            r"C:\USERS\ME\APPDATA\LOCAL\MICROSOFT\WINDOWS\FONTS\INK.TTF"
        ));
        assert!(is_user_font_file(
            "D:/Local/Microsoft/Windows/Fonts/手写.otf"
        ));
        assert!(!is_user_font_file(
            "D:/Local/Microsoft/Windows/Fonts/合集.ttc"
        ));
        assert!(!is_user_font_file(r"C:\Windows\Fonts\segoeui.ttf"));
    }

    #[test]
    fn directwrite_reports_text_coverage() {
        let fonts = super::enumerate().unwrap();
        assert!(fonts.iter().any(|font| font.family == "Segoe UI"));
        assert!(fonts
            .iter()
            .any(|font| font.family == "Consolas" && font.is_monospace));
    }
}
