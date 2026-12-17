use super::FontFamily;
use crate::dto::UserFontFace;
use std::collections::HashSet;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use winreg::enums::{HKEY_CURRENT_USER, KEY_QUERY_VALUE, REG_SZ};
use winreg::types::FromRegValue;
use winreg::RegKey;

pub(super) fn complete_catalog(fonts: &mut Vec<FontFamily>) {
    let Some(local_app_data) = dirs::data_local_dir() else {
        return;
    };
    let directory = local_app_data.join(r"Microsoft\Windows\Fonts");
    let Ok(registry) = RegKey::predef(HKEY_CURRENT_USER).open_subkey_with_flags(
        r"Software\Microsoft\Windows NT\CurrentVersion\Fonts",
        KEY_QUERY_VALUE,
    ) else {
        return;
    };
    let entries = registry
        .enum_values()
        .filter_map(Result::ok)
        .map(|(_, value)| value)
        .filter(|value| value.vtype == REG_SZ)
        .filter_map(|value| OsString::from_reg_value(&value).ok())
        .map(PathBuf::from);
    let paths = missing_files(&directory, entries, fonts);
    for path in paths {
        if let Some(family) = file_family(&path) {
            merge_family(fonts, family);
        }
    }
}

// A second DirectWrite collection can see the same stale names as the first.
// Inspect one missing face at a time and retain only the metadata used by CSS.
fn file_family(path: &Path) -> Option<FontFamily> {
    use std::io::Read;
    use ttf_parser::{name_id, Face};
    const LIMIT: u64 = 64 * 1024 * 1024;
    let file = std::fs::File::open(path).ok()?;
    let size = file.metadata().ok()?.len();
    if size > LIMIT {
        return None;
    }
    let mut data = Vec::with_capacity(size as usize);
    file.take(size).read_to_end(&mut data).ok()?;
    if data.starts_with(b"ttcf") {
        return None;
    }
    let face = Face::parse(&data, 0).ok()?;
    let mut names = Vec::new();
    for entry in face.names() {
        if !matches!(entry.name_id, name_id::FAMILY | name_id::TYPOGRAPHIC_FAMILY) {
            continue;
        }
        let Some(raw) = entry.to_string() else {
            continue;
        };
        let value = raw.trim();
        if value.is_empty() || value.starts_with('@') || value.contains(char::is_control) {
            continue;
        }
        let priority = match entry.language_id {
            0x0804 => 0,
            0x0404 => 1,
            0x0409 => 2,
            _ => 3,
        };
        names.push((
            priority,
            entry.name_id != name_id::TYPOGRAPHIC_FAMILY,
            value.to_owned(),
        ));
    }
    names.sort_unstable();
    let family = names.first()?.2.clone();
    let mut aliases: Vec<_> = names
        .into_iter()
        .map(|(_, _, name)| name)
        .filter(|name| *name != family)
        .collect();
    aliases.sort_unstable();
    aliases.dedup();
    let style = if face.is_oblique() {
        "oblique"
    } else if face.is_italic() {
        "italic"
    } else {
        "normal"
    };
    Some(FontFamily {
        family,
        aliases,
        user_faces: vec![UserFontFace {
            path: path.to_str()?.to_owned(),
            weight: face.weight().to_number().clamp(1, 1000),
            style: style.into(),
        }],
        is_monospace: face.is_monospaced(),
        has_cjk: ['字', '文']
            .into_iter()
            .all(|c| face.glyph_index(c).is_some()),
    })
}

fn missing_files(
    directory: &Path,
    entries: impl IntoIterator<Item = PathBuf>,
    fonts: &[FontFamily],
) -> Vec<PathBuf> {
    let Ok(resolved_directory) = dunce::canonicalize(directory) else {
        return Vec::new();
    };
    let directory_key = path_key(directory);
    let resolved_directory_key = path_key(&resolved_directory);
    let mut seen: HashSet<_> = fonts
        .iter()
        .flat_map(|family| &family.user_faces)
        .map(|face| path_key(Path::new(&face.path)))
        .collect();
    entries
        .into_iter()
        .filter_map(|path| {
            let name = path.file_name()?.to_str()?;
            let parent = path_key(path.parent()?);
            if !path.is_absolute()
                || (parent != directory_key && parent != resolved_directory_key)
                || name.contains(':')
                || !matches!(
                    path.extension()?.to_str()?.to_ascii_lowercase().as_str(),
                    "ttf" | "otf"
                )
                || seen.contains(&path_key(&path))
                || !path.symlink_metadata().ok()?.is_file()
            {
                return None;
            }
            let resolved = dunce::canonicalize(&path).ok()?;
            if path_key(resolved.parent()?) != resolved_directory_key
                || !seen.insert(path_key(&resolved))
            {
                return None;
            }
            Some(resolved)
        })
        .collect()
}

fn path_key(path: &Path) -> String {
    dunce::simplified(path)
        .to_string_lossy()
        .replace('/', "\\")
        .to_lowercase()
}

fn merge_family(fonts: &mut Vec<FontFamily>, registered: FontFamily) {
    if registered.user_faces.is_empty() {
        return;
    }
    let names: HashSet<_> = std::iter::once(&registered.family)
        .chain(&registered.aliases)
        .map(|name| name.to_lowercase())
        .collect();
    let existing = fonts.iter_mut().find(|family| {
        std::iter::once(&family.family)
            .chain(&family.aliases)
            .any(|name| names.contains(&name.to_lowercase()))
    });
    if let Some(existing) = existing {
        existing.user_faces.extend(registered.user_faces);
        existing.aliases.extend(
            std::iter::once(registered.family)
                .chain(registered.aliases)
                .filter(|name| *name != existing.family),
        );
        existing.aliases.sort_unstable();
        existing.aliases.dedup();
        existing.has_cjk |= registered.has_cjk;
    } else {
        fonts.push(registered);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn family(name: &str, path: &Path, weight: u16) -> FontFamily {
        FontFamily {
            family: name.into(),
            aliases: Vec::new(),
            user_faces: vec![UserFontFace {
                path: path.to_str().unwrap().into(),
                weight,
                style: "normal".into(),
            }],
            is_monospace: false,
            has_cjk: false,
        }
    }

    #[test]
    fn missing_files_skips_covered_case_variants_broken_entries_and_other_directories() {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path().join("Fonts");
        std::fs::create_dir(&dir).unwrap();
        let bold = dir.join("Bold.OTF");
        let regular = dir.join("Regular.ttf");
        let elsewhere = temp.path().join("Elsewhere.ttf");
        for path in [&bold, &regular, &elsewhere] {
            std::fs::write(path, b"fixture").unwrap();
        }
        let found = missing_files(
            &dir,
            [
                regular.with_file_name("REGULAR.TTF"),
                bold.clone(),
                bold.clone(),
                dir.join("Missing.ttf"),
                elsewhere,
                PathBuf::from("Relative.otf"),
            ],
            &[family("Sample", &regular, 400)],
        );
        assert_eq!(found, [dunce::canonicalize(bold).unwrap()]);
    }

    #[test]
    fn missing_weight_joins_its_existing_localized_family() {
        let mut fonts = vec![family("朝时体", Path::new("Regular.ttf"), 400)];
        fonts[0].aliases.push("Example Ink".into());
        let mut registered = family("Example Ink", Path::new("Bold.otf"), 700);
        registered.has_cjk = true;
        merge_family(&mut fonts, registered);
        assert_eq!(fonts.len(), 1);
        assert_eq!(fonts[0].family, "朝时体");
        assert_eq!(fonts[0].aliases, ["Example Ink"]);
        assert_eq!(fonts[0].user_faces.len(), 2);
        assert_eq!(fonts[0].user_faces[1].weight, 700);
        assert!(fonts[0].has_cjk);
    }
}
