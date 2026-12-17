use super::{directwrite, FontFamily};
use std::collections::HashSet;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use winreg::enums::{HKEY_CURRENT_USER, KEY_QUERY_VALUE, REG_SZ};
use winreg::types::FromRegValue;
use winreg::RegKey;

pub(super) fn complete_catalog(fonts: &mut Vec<FontFamily>) {
    let Some(local_app_data) = std::env::var_os("LOCALAPPDATA") else {
        return;
    };
    let directory = PathBuf::from(local_app_data).join(r"Microsoft\Windows\Fonts");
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
    if let Ok(registered) = directwrite::read_files(&paths) {
        for family in registered {
            merge_family(fonts, family);
        }
    }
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
    use crate::dto::UserFontFace;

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
