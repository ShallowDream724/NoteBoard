//! Installed fonts: family listing and lenient lookup by name.
//!
//! macOS asks CoreText; other platforms read the name tables of font files.

use std::{collections::HashMap, sync::OnceLock};

use skrifa::Font;
#[cfg(any(not(target_vendor = "apple"), test))]
use skrifa::font::attribute::Style;
#[cfg(any(not(target_vendor = "apple"), test))]
use skrifa::raw::types::NameId;

use super::font::{glyph, load, select};
use super::font_path::{FontFile, normalize};

/// An installed font family.
///
/// # Examples
///
/// ```
/// let mono: Vec<&str> = cpui_render::installed_fonts()
///     .iter()
///     .filter(|family| family.monospaced)
///     .map(|family| family.name.as_str())
///     .collect();
/// println!("{mono:?}");
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct FontFamily {
    /// The family name, usable as [`FontSpec::Name`](crate::FontSpec::Name).
    pub name: String,
    /// Localized family and face names of the regular face, for searching.
    pub aliases: Vec<String>,
    /// Whether the family is monospaced.
    pub monospaced: bool,
    /// File of the regular face.
    pub(crate) file: FontFile,
}

impl FontFamily {
    /// Fold a search query exactly as the installed family lookup does.
    pub fn name_key(name: &str) -> String {
        normalize(name.trim())
    }

    /// Resolve a saved name or an unambiguous localized name to the installed
    /// family. As with [`installed_fonts`], the first call can scan the disk.
    pub fn lookup(name: &str) -> Option<&'static Self> {
        find_family(name)
    }
}

/// Returns the installed font families, sorted by name ignoring case.
///
/// The first call reads font files and can be slow, so make it on a background thread. The result
/// is cached: fonts installed while running appear after a restart. On Linux with fontconfig,
/// only the fonts it lists appear.
///
/// # Examples
///
/// ```
/// // Fill a font menu in the background.
/// std::thread::spawn(|| {
///     let names: Vec<String> =
///         cpui_render::installed_fonts().iter().map(|family| family.name.clone()).collect();
///     names.len()
/// });
/// ```
pub fn installed_fonts() -> &'static [FontFamily] {
    static FONTS: OnceLock<Vec<FontFamily>> = OnceLock::new();
    FONTS.get_or_init(|| sorted(list()))
}

/// A real family always wins over an alias. Never pick between two families
/// merely because they share a localized name or short label.
fn name_index(fonts: &[FontFamily]) -> HashMap<String, Option<usize>> {
    fn record(index: &mut HashMap<String, Option<usize>>, key: String, i: usize) {
        let entry = index.entry(key).or_insert(Some(i));
        if *entry != Some(i) {
            *entry = None;
        }
    }

    let mut keys = HashMap::new();
    let mut aliases = HashMap::new();
    for (i, family) in fonts.iter().enumerate() {
        for label in std::iter::once(&family.name).chain(&family.aliases) {
            let key = normalize(label);
            // Some fonts prefix a Chinese family with a Latin brand, e.g.
            // "Studio Spring朝时体". Only accept a complete CJK suffix.
            let suffix = key.trim_start_matches(|c: char| c.is_ascii());
            if suffix.len() < key.len()
                && suffix.chars().nth(1).is_some()
                && suffix.chars().all(|c| matches!(c, '\u{3400}'..='\u{9fff}' | '\u{f900}'..='\u{faff}'))
            {
                record(&mut keys, suffix.to_owned(), i);
            }
            if label != &family.name {
                record(&mut aliases, key, i);
            }
        }
    }
    keys.extend(aliases);
    for (i, family) in fonts.iter().enumerate() {
        keys.insert(normalize(&family.name), Some(i));
    }
    keys
}

pub(crate) fn find_family(name: &str) -> Option<&'static FontFamily> {
    static INDEX: OnceLock<HashMap<String, Option<usize>>> = OnceLock::new();
    let target = FontFamily::name_key(name);
    if target.is_empty() {
        return None;
    }
    let fonts = installed_fonts();
    let index = INDEX.get_or_init(|| name_index(fonts)).get(&target)?;
    index.map(|i| &fonts[i])
}

/// Sorts by name, keeping one of each normalized name.
fn sorted(mut families: Vec<FontFamily>) -> Vec<FontFamily> {
    families.sort_by_cached_key(|family| (family.name.to_lowercase(), family.name.clone()));
    families.dedup_by_key(|family| normalize(&family.name));
    families
}

/// Returns CoreText's families plus system fonts it omits but accepts by name, excluding
/// reserved names starting with `.`.
#[cfg(target_vendor = "apple")]
fn list() -> Vec<FontFamily> {
    use super::font_path::{apple_families, exact_font};

    apple_families()
        .into_iter()
        .chain(["SF Mono".to_owned(), "SF Pro".to_owned()])
        .filter(|name| !name.starts_with('.'))
        .filter_map(|name| {
            let file = exact_font(&name)?;
            let monospaced = file_is_monospace(&file);
            Some(FontFamily {
                name,
                aliases: Vec::new(),
                monospaced,
                file,
            })
        })
        .collect()
}

/// Returns whether `file` is monospaced; `false` if unreadable.
#[cfg(target_vendor = "apple")]
fn file_is_monospace(file: &FontFile) -> bool {
    let Some(data) = load(&file.path) else {
        return false;
    };
    select(&data, file.postscript.as_deref(), file.index)
        .is_some_and(|selected| is_monospace(&selected.font))
}

/// Returns families from font files: those fontconfig lists (honoring its exclusions), else those
/// in the usual font directories.
#[cfg(not(target_vendor = "apple"))]
pub(super) fn list() -> Vec<FontFamily> {
    match super::fontconfig::files() {
        Some(paths) => scan(paths.iter()),
        None => scan(super::font_path::font_index().iter().map(|(_, path)| path)),
    }
}

/// Returns the families in `paths`, each with its face nearest regular. Skips non-fonts and fonts
/// without drawable glyphs.
#[cfg(any(not(target_vendor = "apple"), all(test, target_os = "macos")))]
fn scan<'a>(paths: impl Iterator<Item = &'a std::path::PathBuf>) -> Vec<FontFamily> {
    let mut found: HashMap<String, (RegularRank, FontFamily)> = HashMap::new();
    for path in paths {
        if !super::font_path::is_font_file(path) {
            continue;
        }
        let Some(data) = load(path) else {
            continue;
        };
        let count = super::font::font_count(&data);
        for (index, font) in super::font::fonts(&data) {
            let Some(name) = family_name(&font).filter(|n| !n.starts_with('.')) else {
                continue;
            };
            let postscript = super::font::postscript_name(&font);
            let index = (count > 1).then_some(index);
            let usable = select(&data, postscript.as_deref(), index).is_some();
            if !usable {
                continue;
            }
            let rank = regular_rank(&font);
            let key = normalize(&name);
            if found.get(&key).is_some_and(|(best, _)| rank >= *best) {
                continue;
            }
            let mut aliases = Vec::new();
            let names = font.names();
            for id in [
                NameId::TYPOGRAPHIC_FAMILY_NAME,
                NameId::FAMILY_NAME,
                NameId::FULL_NAME,
                NameId::POSTSCRIPT_NAME,
            ] {
                if let Some(localized) = names.get(id) {
                    for record in localized.iter() {
                        let text: String = record.name().chars().collect();
                        let text = text.trim();
                        if !text.is_empty() && text != name && !aliases.iter().any(|s| s == text) {
                            aliases.push(text.to_owned());
                        }
                    }
                }
            }
            let family = FontFamily {
                name,
                aliases,
                monospaced: is_monospace(&font),
                file: FontFile {
                    path: path.clone(),
                    postscript,
                    index,
                },
            };
            found.insert(key, (rank, family));
        }
    }
    found.into_values().map(|(_, family)| family).collect()
}

/// Returns the family name, preferring the typographic one that groups all weights.
#[cfg(any(not(target_vendor = "apple"), test))]
pub(super) fn family_name(font: &Font) -> Option<String> {
    let name = super::font::family(font)?;
    let name = name.trim();
    (!name.is_empty()).then(|| name.to_owned())
}

/// How far a face is from its family's regular face, the least first: (italic, style name,
/// distance of the weight from 400).
#[cfg(any(not(target_vendor = "apple"), test))]
pub(super) type RegularRank = (bool, u8, u16);

/// Ranks a face of a family: upright before italic, then by its style name (see
/// [`style_rank`]), then by weight nearest 400. The name comes first because some families
/// number their weights unusually: a Regular at 330 and a Medium at 380.
#[cfg(any(not(target_vendor = "apple"), test))]
pub(super) fn regular_rank(font: &Font) -> RegularRank {
    let attributes = font.default_attributes();
    let italic = attributes.style != Style::Normal;
    let weight = attributes.weight.value().round() as i32;
    (italic, style_rank(font), weight.abs_diff(400) as u16)
}

/// 0 for a face named Regular, 1 for Normal, Book, Roman or Standard, 2 otherwise.
///
/// The typographic subfamily names the style within the whole family. Without it, the legacy
/// subfamily counts only when the legacy family is the whole family: a Medium face is often the
/// "Regular" of a legacy family of its own, such as `MiSans Medium`.
#[cfg(any(not(target_vendor = "apple"), test))]
fn style_rank(font: &Font) -> u8 {
    let text = |id| Some(normalize(&super::font::name(font, id)?));
    let style = text(NameId::TYPOGRAPHIC_SUBFAMILY_NAME).or_else(|| {
        let whole = text(NameId::TYPOGRAPHIC_FAMILY_NAME)
            .is_none_or(|family| Some(family) == text(NameId::FAMILY_NAME));
        whole.then(|| text(NameId::SUBFAMILY_NAME)).flatten()
    });
    match style.as_deref() {
        Some("regular") => 0,
        Some("normal" | "book" | "roman" | "standard") => 1,
        _ => 2,
    }
}

/// Returns whether the font is monospaced.
///
/// Monospaced CJK fonts often lack the flag, so narrow and wide letter advances are compared too.
fn is_monospace(font: &Font) -> bool {
    if font.style_metrics().is_fixed_pitch == Some(true) {
        return true;
    }
    let [narrow, wide] = ['i', 'W'].map(|c| glyph(font, c));
    let advance = |glyph: u16| font.glyph_metrics().h_advance(glyph.into());
    narrow != 0 && wide != 0 && advance(narrow) > 0.0 && advance(narrow) == advance(wide)
}

#[cfg(test)]
mod tests;
