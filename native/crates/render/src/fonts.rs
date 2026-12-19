//! System fonts for SVG text, chosen per character the way browsers do.
//!
//! usvg shapes a span with the first installed family in its `font-family` list. When a glyph is
//! missing it searches the whole database, and if the font it finds covers the entire span it
//! replaces every glyph. A label like `收集资料 Collect` set in `"Segoe Print", KaiTi` therefore
//! comes out entirely in whichever CJK font the database happens to list first. Browsers take each
//! character from the first listed family that has it.
//!
//! [`split_runs`] resolves simple labels with explicit families on text or tspan elements.
//! Complex labels stay intact, with [`resolver`] preferring the requested families when possible.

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
    // usvg selects every face before shaping. The callback only identifies the base face,
    // so split_runs must never mix marked and unmarked spans within one text element.
    #[derive(Default)]
    struct Request {
        families: Vec<FontFamily>,
        first_fallback: HashMap<char, Option<ID>>,
    }
    let requested = Arc::new(Mutex::new(HashMap::<ID, Request>::new()));
    let remember = Arc::clone(&requested);
    let select = usvg::FontResolver::default_font_selector();
    let fallback = usvg::FontResolver::default_fallback_selector();
    usvg::FontResolver {
        select_font: Box::new(move |font, db| {
            let id = select(font, db)?;
            let mut requested = remember.lock().ok()?;
            let request = requested.entry(id).or_default();
            if request.families != font.families() {
                request.families = font.families().to_vec();
                request.first_fallback.clear();
            }
            Some(id)
        }),
        select_fallback: Box::new(move |c, used, db| {
            let base = *used.first()?;
            let mut requested = requested.lock().ok()?;
            let request = requested.get_mut(&base)?;
            if request
                .families
                .iter()
                .any(|family| matches!(family, FontFamily::Named(name) if name == RESOLVED))
            {
                return None;
            }
            // Later attempts exclude a different set of fonts, so only reuse the first.
            if used.len() == 1
                && let Some(found) = request.first_fallback.get(&c)
            {
                return *found;
            }
            let face = db.face(base)?;
            let (weight, stretch, style) = (face.weight, face.stretch, face.style);
            let listed = request
                .families
                .iter()
                .filter_map(|family| {
                    let families = &[family_of(family)];
                    db.query(&fontdb::Query {
                        families,
                        weight,
                        stretch,
                        style,
                    })
                })
                .find(|id| !used.contains(id) && covers(db, *id, &[c])[0]);
            let found = listed.or_else(|| fallback(c, used, db));
            if used.len() == 1 && request.first_fallback.len() < MAX_FALLBACK_SEARCHES {
                request.first_fallback.insert(c, found);
            }
            found
        }),
    }
}

// usvg shapes the entire chunk once per span. Limit both factors, even for a small SVG,
// and bound amplification across a document with many labels.
const MAX_CHARS: usize = 1024;
const MAX_RUNS: usize = 48;
const MAX_ELEMENT_BYTES: usize = 32 * 1024;
const MAX_EXTRA_BYTES: usize = 1024 * 1024;
const MAX_FALLBACK_SEARCHES: usize = 256;

type Edit = (std::ops::Range<usize>, String);

/// Either mark all the runs of a text element or leave it alone. usvg merges glyphs from
/// whole-chunk shapes, so an unmarked ASCII sibling could also switch to the fallback font.
pub(crate) fn split_runs<'a>(svg: &'a str, db: &Arc<Database>) -> Cow<'a, str> {
    if svg.is_ascii() && !svg.contains("&#") {
        return Cow::Borrowed(svg);
    }
    let Ok(document) = roxmltree::Document::parse(svg) else {
        return Cow::Borrowed(svg);
    };
    let mut cache = FontCache::default();
    let mut out = String::new();
    let mut copied = 0;
    for text in document.descendants().filter(|node| node.has_tag_name("text")) {
        let range = text.range();
        if range.len() > MAX_ELEMENT_BYTES || range.start < copied {
            continue;
        }
        let raw = &svg[range];
        // Adjacent CDATA and ordinary text share a roxmltree node but not its source range.
        if raw.contains("<![CDATA[") || (raw.is_ascii() && !raw.contains("&#")) {
            continue;
        }
        let Some(edits) = element_edits(text, db, &mut cache) else {
            continue;
        };
        let added: usize = edits.iter().map(|(_, runs)| runs.len()).sum();
        if out.len().saturating_sub(copied) + added > MAX_EXTRA_BYTES {
            break;
        }
        for (range, runs) in edits {
            out.push_str(&svg[copied..range.start]);
            out.push_str(&runs);
            copied = range.end;
        }
    }
    if copied == 0 {
        return Cow::Borrowed(svg);
    }
    out.push_str(&svg[copied..]);
    Cow::Owned(out)
}

// usvg 0.47 process_chunk uses UTF-8 byte counts as glyph counts when merging different
// clusters. In particular, one face can compose か + U+3099 while another outputs two
// glyphs. Only split simple left-to-right labels, never marks, joiners or emoji sequences.
fn simple(c: char) -> bool {
    matches!(c,
        '\t' | '\r' | '\n' | ' '..='~' | '\u{a0}'..='\u{24f}' |
        '\u{2010}'..='\u{2027}' | '\u{2030}'..='\u{205e}' |
        '\u{3000}'..='\u{3029}' | '\u{3030}'..='\u{303f}' |
        '\u{3041}'..='\u{3096}' | '\u{30a0}'..='\u{30ff}' |
        '\u{3400}'..='\u{4dbf}' | '\u{4e00}'..='\u{9fff}' |
        '\u{ff01}'..='\u{ff60}' | '\u{ffe0}'..='\u{ffe6}')
}

fn element_edits(text: roxmltree::Node, db: &Arc<Database>, cache: &mut FontCache) -> Option<Vec<Edit>> {
    let mut nodes = Vec::new();
    let mut count = 0;
    for node in text.descendants() {
        if node.is_element() {
            // textLength applies to the immediate parent in usvg. Adding a tspan loses it.
            if (node != text && !node.has_tag_name("tspan"))
                || node.has_attribute("textLength")
                || node.has_attribute("lengthAdjust")
            {
                return None;
            }
        } else if node.is_text() {
            let content = node.text()?;
            count += content.chars().count();
            if count > MAX_CHARS || nodes.len() >= MAX_RUNS || !content.chars().all(simple) {
                return None;
            }
            nodes.push(node);
        }
    }

    // In usvg's trim_text_nodes a pair with spaces at both ends only loses the
    // leading space (an if/else-if). Keep that pair intact if adding a third node
    // would change the result. For a single node trim both edges as usvg would.
    let pair_with_outer_spaces =
        nodes.len() == 2 && nodes[0].text()?.starts_with(xml_space) && nodes[1].text()?.ends_with(xml_space);
    let trim_edges = nodes.len() == 1
        && text
            .ancestors()
            .find_map(|n| n.attribute((roxmltree::NS_XML_URI, "space")))
            != Some("preserve");
    let mut edits = Vec::with_capacity(nodes.len());
    let mut remaining = MAX_RUNS;
    let mut changed = false;
    for node in nodes {
        let families = node
            .ancestors()
            .skip(1)
            .take_while(|ancestor| Some(*ancestor) != text.parent())
            .find_map(families_of)?;
        let content = node.text()?;
        let content = if trim_edges {
            content.trim_matches(xml_space)
        } else {
            content
        };
        let chars: Vec<_> = content.chars().collect();
        let Resolved { listed, owners } = cache.resolve(db, &families, &chars)?;
        changed |= owners.iter().flatten().any(|&font| font != 0);
        // Every original text node gains exactly one level. usvg uses relative depths
        // and the direct parent's xml:space when trimming across sibling spans.
        let space = node.parent_element()?.attribute((roxmltree::NS_XML_URI, "space"));
        let mut run = String::new();
        let mut current = owners.iter().flatten().next().copied().unwrap_or(0);
        let mut start = 0;
        for (index, owner) in owners.iter().copied().chain([None]).enumerate() {
            let next = owner.unwrap_or(current);
            if next == current && index < chars.len() {
                continue;
            }
            remaining = remaining.checked_sub(1)?;
            run.push_str("<tspan font-family=\"");
            escape_into(&mut run, &listed[current].1);
            run.push_str(", ");
            run.push_str(RESOLVED);
            run.push('"');
            match space {
                Some("preserve") => run.push_str(" xml:space=\"preserve\""),
                Some("default") => run.push_str(" xml:space=\"default\""),
                _ => {}
            }
            run.push('>');
            escape_into(&mut run, &chars[start..index].iter().collect::<String>());
            run.push_str("</tspan>");
            start = index;
            current = next;
        }
        edits.push((node.range(), run));
    }
    if pair_with_outer_spaces && MAX_RUNS - remaining > 2 {
        return None;
    }
    changed.then_some(edits)
}

fn xml_space(c: char) -> bool {
    matches!(c, ' ' | '\n' | '\r' | '\t')
}

#[derive(Default)]
struct FontCache {
    coverage: HashMap<(ID, char), bool>,
    fallback: HashMap<(ID, char), Option<ID>>,
}

struct Resolved {
    listed: Vec<(ID, String)>,
    owners: Vec<Option<usize>>,
}

impl FontCache {
    fn resolve(&mut self, db: &Arc<Database>, families: &[FontFamily], chars: &[char]) -> Option<Resolved> {
        if families.len() > 16 {
            return None;
        }
        let mut listed = Vec::new();
        for family in families {
            if let Some(id) = db.query(&fontdb::Query {
                families: &[family_of(family)],
                ..Default::default()
            }) && !listed.iter().any(|(known, _)| *known == id)
            {
                listed.push((id, css_name(family)));
            }
        }
        let base = listed.first()?.0;
        let mut owners = vec![None; chars.len()];
        for (index, (id, _)) in listed.iter().enumerate() {
            self.assign(db, *id, chars, &mut owners, index);
            if owners
                .iter()
                .zip(chars)
                .all(|(owner, &c)| owner.is_some() || xml_space(c))
            {
                break;
            }
        }
        for (owner, &c) in owners.iter_mut().zip(chars) {
            if owner.is_none() && !xml_space(c) {
                *owner = Some(self.unlisted(c, base, db, &mut listed)?);
            }
        }
        Some(Resolved { listed, owners })
    }

    fn assign(&mut self, db: &Database, id: ID, chars: &[char], owners: &mut [Option<usize>], index: usize) {
        if self.coverage.len() >= 16_384 {
            self.coverage.clear();
        }
        let missing: Vec<_> = chars
            .iter()
            .copied()
            .zip(owners.iter())
            .filter(|(c, owner)| owner.is_none() && !xml_space(*c) && !self.coverage.contains_key(&(id, *c)))
            .map(|(c, _)| c)
            .collect();
        if !missing.is_empty() {
            for (&c, covered) in missing.iter().zip(covers(db, id, &missing)) {
                self.coverage.insert((id, c), covered);
            }
        }
        for (owner, &c) in owners.iter_mut().zip(chars) {
            if owner.is_none() && self.coverage.get(&(id, c)) == Some(&true) {
                *owner = Some(index);
            }
        }
    }

    /// Cache negative searches too: each miss would otherwise reopen every installed font.
    fn unlisted(
        &mut self,
        c: char,
        base: ID,
        db: &Arc<Database>,
        fonts: &mut Vec<(ID, String)>,
    ) -> Option<usize> {
        if self.fallback.len() >= MAX_FALLBACK_SEARCHES && !self.fallback.contains_key(&(base, c)) {
            return None;
        }
        let id = (*self.fallback.entry((base, c)).or_insert_with(|| {
            (usvg::FontResolver::default_fallback_selector())(c, &[base], &mut Arc::clone(db))
        }))?;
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

#[cfg(test)]
mod tests {
    use super::*;

    fn label(body: &str) -> String {
        format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="320" height="40"><text id="label" x="4" y="28" font-family="Arial, Microsoft YaHei">{body}</text></svg>"#
        )
    }

    fn installed(db: &Database, names: &[&str]) -> bool {
        names.iter().all(|name| {
            db.faces()
                .any(|face| face.families.iter().any(|(family, _)| family == name))
        })
    }

    #[test]
    fn nested_spans_keep_their_own_stack_and_ascii_runs() {
        let db = system();
        if !installed(&db, &["Arial", "KaiTi", "Microsoft YaHei"]) {
            return;
        }
        let svg = label(concat!(
            "<tspan>Notes &amp; </tspan>",
            r#"<tspan style="font-family:Arial, KaiTi"><tspan>&#x4e2d;</tspan></tspan>"#,
            "<tspan>&#25991;</tspan>",
        ));
        assert!(svg.is_ascii());
        let split = split_runs(&svg, &db);
        let doc = roxmltree::Document::parse(&split).unwrap();
        let runs: Vec<_> = doc
            .descendants()
            .filter(|n| n.is_text())
            .map(|n| {
                let parent = n.parent_element().unwrap();
                (n.text().unwrap(), parent.attribute("font-family").unwrap())
            })
            .collect();
        assert_eq!(
            runs,
            [
                ("Notes & ", r#""Arial", noteboard-resolved-run"#),
                ("中", r#""KaiTi", noteboard-resolved-run"#),
                ("文", r#""Microsoft YaHei", noteboard-resolved-run"#),
            ]
        );
    }

    #[test]
    fn wrapping_preserves_usvg_whitespace_across_spans() {
        let db = system();
        if !installed(&db, &["Arial", "Microsoft YaHei"]) {
            return;
        }
        let options = usvg::Options {
            fontdb: db.clone(),
            font_resolver: resolver(),
            ..Default::default()
        };
        let rendered_text = |svg: &str| {
            let tree = usvg::Tree::from_str(svg, &options).unwrap();
            let usvg::Node::Text(text) = tree.node_by_id("label").unwrap() else {
                panic!()
            };
            text.chunks().iter().map(|chunk| chunk.text()).collect::<String>()
        };
        for body in [
            "<tspan>A</tspan><tspan> 中</tspan>",
            "<tspan>A </tspan><tspan> 中 </tspan><tspan>B</tspan>",
            r#"<tspan xml:space="preserve"> A  中 </tspan><tspan> B</tspan>"#,
            " A中 ",
            "中 A &amp; B ",
        ] {
            let svg = label(body);
            let split = split_runs(&svg, &db);
            assert_ne!(split, svg);
            assert_eq!(rendered_text(&split), rendered_text(&svg), "{body}");
        }
        let pair = label("<tspan> A </tspan><tspan>中 B </tspan>");
        assert_eq!(rendered_text(&split_runs(&pair, &db)), rendered_text(&pair));
    }

    #[test]
    fn unsafe_or_expensive_labels_stay_intact() {
        let db = system();
        for body in [
            "A<![CDATA[中]]>B",
            "<![CDATA[A]]>中",
            r#"<tspan textLength="200">A中</tspan>"#,
            r#"A中<tspan lengthAdjust="spacingAndGlyphs">B</tspan>"#,
            "A中<tspan>e&#x301;</tspan>",
            "A中&#x200d;B",
            "A中&#xfe0f;",
            "A中👩‍💻",
            &"A中".repeat(MAX_RUNS / 2 + 1),
            &format!("{}中", "A".repeat(MAX_CHARS)),
        ] {
            let svg = label(body);
            assert!(matches!(split_runs(&svg, &db), Cow::Borrowed(_)), "{body}");
        }
        let svg = label("A中").replace("<text ", r#"<text textLength="200" "#);
        assert_eq!(split_runs(&svg, &db), svg);
    }
}
