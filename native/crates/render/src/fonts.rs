//! System fonts for SVG text, chosen per character the way browsers do.
//!
//! usvg shapes a span with the first installed family in its `font-family` list. When a glyph is
//! missing it searches the whole database, and if the font it finds covers the entire span it
//! replaces every glyph. A label like `收集资料 Collect` set in `"Segoe Print", KaiTi` therefore
//! comes out entirely in whichever CJK font the database happens to list first. Browsers take each
//! character from the first listed family that has it.
//!
//! [`split_runs`] reproduces that for text whose family is set on the `<text>` element itself:
//! each run goes into a `<tspan>` naming the family that covers it, marked so the resolver never
//! falls back for it. [`resolver`] makes every other fallback try the listed families first.

use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

use resvg::usvg::fontdb::{self, Database, ID};
use resvg::usvg::{self, FontFamily, roxmltree};

/// Appended to the family list of runs that [`split_runs`] already resolved.
const RESOLVED: &str = "noteboard-resolved-run";

static FONTS: OnceLock<Arc<Database>> = OnceLock::new();

pub(crate) fn system() -> Arc<Database> {
    Arc::clone(FONTS.get_or_init(|| {
        let mut fonts = Database::new();
        fonts.load_system_fonts();
        if cfg!(windows) {
            fonts.set_sans_serif_family("Arial");
        }
        Arc::new(fonts)
    }))
}

/// usvg's selection, with fallback walking the span's own family list before the whole database.
pub(crate) fn resolver() -> usvg::FontResolver<'static> {
    // usvg selects fonts for all spans of a text element right before shaping it, so the latest
    // list recorded for a face is the one its fallback is asked about.
    let requested = Arc::new(Mutex::new(HashMap::<ID, Vec<FontFamily>>::new()));
    let remember = Arc::clone(&requested);
    let select = usvg::FontResolver::default_font_selector();
    let fallback = usvg::FontResolver::default_fallback_selector();
    usvg::FontResolver {
        select_font: Box::new(move |font, db| {
            let id = select(font, db)?;
            if let Ok(mut requested) = remember.lock() {
                requested.insert(id, font.families().to_vec());
            }
            Some(id)
        }),
        select_fallback: Box::new(move |c, used, db| {
            let base = *used.first()?;
            let families = requested
                .lock()
                .ok()
                .and_then(|requested| requested.get(&base).cloned())
                .unwrap_or_default();
            if families.iter().any(|family| matches!(family, FontFamily::Named(name) if name == RESOLVED)) {
                return None;
            }
            let face = db.face(base)?;
            let (weight, stretch, style) = (face.weight, face.stretch, face.style);
            let listed = families
                .iter()
                .filter_map(|family| {
                    let families = &[family_of(family)];
                    db.query(&fontdb::Query { families, weight, stretch, style })
                })
                .find(|id| !used.contains(id) && covers(db, *id, &[c])[0]);
            listed.or_else(|| fallback(c, used, db))
        }),
    }
}

/// Wraps each run of text in a `<tspan>` naming the first listed family that has its characters.
pub(crate) fn split_runs<'a>(svg: &'a str, db: &Arc<Database>) -> Cow<'a, str> {
    if svg.is_ascii() {
        return Cow::Borrowed(svg);
    }
    let Ok(document) = roxmltree::Document::parse(svg) else {
        return Cow::Borrowed(svg);
    };
    let mut edits = Vec::new();
    for text in document.descendants().filter(|node| node.has_tag_name("text")) {
        // Nested family overrides are left to usvg and the resolver.
        if text.descendants().skip(1).any(|node| families_of(node).is_some()) {
            continue;
        }
        let Some(families) = families_of(text) else { continue };
        let listed: Vec<_> = families
            .iter()
            .filter_map(|family| {
                let id = db.query(&fontdb::Query { families: &[family_of(family)], ..Default::default() })?;
                Some((id, css_name(family)))
            })
            .collect();
        if listed.len() < 2 {
            continue;
        }
        for node in text.descendants().filter(|node| node.is_text()) {
            let parent = node.parent_element().map(|parent| parent.tag_name().name());
            let content = node.text().unwrap_or_default();
            if content.is_ascii() || !matches!(parent, Some("text" | "tspan")) {
                continue;
            }
            if let Some(runs) = split_text(content, &listed, db) {
                edits.push((node.range(), runs));
            }
        }
    }
    if edits.is_empty() {
        return Cow::Borrowed(svg);
    }
    let mut out = String::with_capacity(svg.len() + edits.len() * 96);
    let mut copied = 0;
    for (range, runs) in edits {
        out.push_str(&svg[copied..range.start]);
        out.push_str(&runs);
        copied = range.end;
    }
    out.push_str(&svg[copied..]);
    Cow::Owned(out)
}

fn split_text(text: &str, listed: &[(ID, String)], db: &Arc<Database>) -> Option<String> {
    let chars: Vec<char> = text.chars().collect();
    let coverage: Vec<_> = listed.iter().map(|(id, _)| covers(db, *id, &chars)).collect();
    let mut fonts = listed.to_vec();
    let mut owners: Vec<Option<usize>> = Vec::with_capacity(chars.len());
    for (index, &c) in chars.iter().enumerate() {
        owners.push((!c.is_whitespace()).then(|| {
            (0..listed.len())
                .find(|&font| coverage[font][index])
                .or_else(|| unlisted(c, listed[0].0, db, &mut fonts))
                .unwrap_or(0)
        }));
    }
    if owners.iter().flatten().all(|&font| font == 0) {
        return None;
    }
    // Spaces stay with the run before them, or the one after at the start.
    let mut current = owners.iter().flatten().next().copied().unwrap_or(0);
    let owners: Vec<usize> = owners
        .into_iter()
        .map(|owner| {
            current = owner.unwrap_or(current);
            current
        })
        .collect();
    let mut out = String::new();
    let mut start = 0;
    while start < chars.len() {
        let font = owners[start];
        let end = (start..chars.len()).find(|&index| owners[index] != font).unwrap_or(chars.len());
        out.push_str("<tspan font-family=\"");
        escape_into(&mut out, &format!("{}, {RESOLVED}", fonts[font].1));
        out.push_str("\">");
        escape_into(&mut out, &chars[start..end].iter().collect::<String>());
        out.push_str("</tspan>");
        start = end;
    }
    Some(out)
}

/// A database font for a character none of the listed families has.
fn unlisted(c: char, base: ID, db: &Arc<Database>, fonts: &mut Vec<(ID, String)>) -> Option<usize> {
    let id = (usvg::FontResolver::default_fallback_selector())(c, &[base], &mut Arc::clone(db))?;
    if let Some(index) = fonts.iter().position(|(font, _)| *font == id) {
        return Some(index);
    }
    let face = db.face(id)?;
    let name = face
        .families
        .iter()
        .find(|(_, language)| *language == fontdb::Language::English_UnitedStates)
        .or(face.families.first())?;
    fonts.push((id, css_name(&FontFamily::Named(name.0.clone()))));
    Some(fonts.len() - 1)
}

fn families_of(node: roxmltree::Node) -> Option<Vec<FontFamily>> {
    let declared = node.attribute("style").and_then(|style| {
        style.split(';').find_map(|declaration| {
            let (property, value) = declaration.split_once(':')?;
            (property.trim() == "font-family").then_some(value)
        })
    });
    let value = declared.or_else(|| node.attribute("font-family"))?;
    let families: Vec<_> = value
        .split(',')
        .filter_map(|name| {
            let name = name.trim().trim_matches(['"', '\'']).trim();
            Some(match name {
                "" => return None,
                "serif" => FontFamily::Serif,
                "sans-serif" => FontFamily::SansSerif,
                "monospace" => FontFamily::Monospace,
                "cursive" => FontFamily::Cursive,
                "fantasy" => FontFamily::Fantasy,
                name => FontFamily::Named(name.to_owned()),
            })
        })
        .collect();
    (!families.is_empty()).then_some(families)
}

fn family_of(family: &FontFamily) -> fontdb::Family<'_> {
    match family {
        FontFamily::Serif => fontdb::Family::Serif,
        FontFamily::SansSerif => fontdb::Family::SansSerif,
        FontFamily::Cursive => fontdb::Family::Cursive,
        FontFamily::Fantasy => fontdb::Family::Fantasy,
        FontFamily::Monospace => fontdb::Family::Monospace,
        FontFamily::Named(name) => fontdb::Family::Name(name),
    }
}

fn css_name(family: &FontFamily) -> String {
    match family {
        FontFamily::Named(name) => format!("\"{}\"", name.replace('"', "")),
        generic => generic.to_string(),
    }
}

fn covers(db: &Database, id: ID, chars: &[char]) -> Vec<bool> {
    db.with_face_data(id, |data, index| {
        let face = ttf_parser::Face::parse(data, index).ok()?;
        Some(chars.iter().map(|&c| face.glyph_index(c).is_some()).collect())
    })
    .flatten()
    .unwrap_or_else(|| vec![false; chars.len()])
}

fn escape_into(out: &mut String, text: &str) {
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            c => out.push(c),
        }
    }
}
