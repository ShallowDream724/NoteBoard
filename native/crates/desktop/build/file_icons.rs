use std::collections::BTreeMap;
use std::env;
use std::fmt::Write as _;
use std::fs;
use std::path::Path;

use resvg::{tiny_skia, usvg};
use serde::Deserialize;

const CATALOG: &str = "../../../src/core/fileIconCatalog.json";
const COLORS: &str = "../../../src/components/FileIcon.css";
const PIERRE: &str = "../../../src/assets/file-icons.svg";
const NOTEBOARD: &str = "../../../src/assets/noteboard-file-icons.svg";

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Catalog {
    icons: BTreeMap<String, Descriptor>,
    extension_rules: BTreeMap<String, Vec<String>>,
    filename_rules: BTreeMap<String, Vec<String>>,
    config_families: BTreeMap<String, Vec<String>>,
    config_suffixes: Vec<String>,
    prefix_rules: BTreeMap<String, String>,
    suffix_rules: BTreeMap<String, String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Descriptor {
    symbol: String,
    tone: String,
    secondary_tone: Option<String>,
    #[serde(default)]
    native: bool,
}

pub fn build() {
    for path in [CATALOG, COLORS, PIERRE, NOTEBOARD] {
        println!("cargo:rerun-if-changed={path}");
    }
    let directory = env::var_os("OUT_DIR").expect("cargo output directory");
    let directory = Path::new(&directory);
    let catalog: Catalog =
        serde_json::from_slice(&fs::read(CATALOG).expect("read file icon catalog"))
            .expect("parse file icon catalog");
    let css = fs::read_to_string(COLORS).expect("read file icon colors");
    let palettes = [
        palette(&css, ":root {"),
        palette(&css, ":root[data-theme=\"mo-ye\"] {"),
    ];
    let sprites = [Sprite::load(PIERRE), Sprite::load(NOTEBOARD)];
    let mut source = String::new();
    let indexes: BTreeMap<_, _> = catalog
        .icons
        .keys()
        .enumerate()
        .map(|(i, kind)| (kind.clone(), i))
        .collect();

    // Generate each size from its vector symbol. Small file-tree icons keep
    // their original memory footprint even when a details tab is opened.
    for (name, side) in [("ICONS", 32), ("DETAIL_ICONS", 80)] {
        writeln!(source, "static {name}: [FileIcon; {}] = [", catalog.icons.len()).unwrap();
        for (kind, descriptor) in &catalog.icons {
            for (theme, colors) in palettes.iter().enumerate() {
                let sprite = &sprites[usize::from(descriptor.native)];
                let png = sprite.render(descriptor, colors, side);
                fs::write(directory.join(format!("{kind}-{side}-{theme}.png")), png)
                    .expect("write file icon PNG");
            }
            writeln!(
                source,
                "    FileIcon::new([include_bytes!(\"{kind}-{side}-0.png\"), include_bytes!(\"{kind}-{side}-1.png\")]),"
            )
            .unwrap();
        }
        source.push_str("];\n");
    }
    for (constant, kind) in [
        ("DEFAULT_ICON", "file"),
        ("FOLDER_ICON", "folder"),
        ("OPEN_FOLDER_ICON", "folderOpen"),
    ] {
        writeln!(source, "const {constant}: usize = {};", indexes[kind]).unwrap();
    }

    let extensions = rules(&catalog.extension_rules);
    let mut filenames = rules(&catalog.filename_rules);
    for (kind, stems) in &catalog.config_families {
        for stem in stems {
            for suffix in &catalog.config_suffixes {
                filenames.insert(format!("{stem}{suffix}"), kind.clone());
            }
        }
    }
    for (constant, lookup) in [
        ("EXTENSIONS", extensions),
        ("FILENAMES", filenames),
        ("PREFIXES", catalog.prefix_rules),
        ("SUFFIXES", catalog.suffix_rules),
    ] {
        writeln!(source, "const {constant}: &[(&str, usize)] = &[").unwrap();
        for (name, kind) in lookup {
            writeln!(source, "    ({name:?}, {}),", indexes[&kind]).unwrap();
        }
        source.push_str("];\n");
    }
    fs::write(directory.join("file_icons.rs"), source).expect("write native file icon catalog");
}

fn rules(groups: &BTreeMap<String, Vec<String>>) -> BTreeMap<String, String> {
    groups
        .iter()
        .flat_map(|(kind, names)| names.iter().map(move |name| (name.clone(), kind.clone())))
        .collect()
}

fn palette<'a>(css: &'a str, selector: &str) -> BTreeMap<&'a str, &'a str> {
    let (_, declarations) = css.split_once(selector).expect("find file icon palette");
    let (declarations, _) = declarations
        .split_once('}')
        .expect("close file icon palette");
    declarations
        .split(';')
        .filter_map(|property| {
            let (tone, color) = property
                .trim()
                .strip_prefix("--file-icon-")?
                .split_once(':')?;
            Some((tone.trim(), color.trim()))
        })
        .collect()
}

struct Sprite {
    xml: String,
    symbols: BTreeMap<String, std::ops::Range<usize>>,
}

impl Sprite {
    fn load(path: &str) -> Self {
        let xml = fs::read_to_string(path).expect("read file icon sprite");
        let document = roxmltree::Document::parse(&xml).expect("parse file icon sprite");
        let symbols = document
            .root_element()
            .children()
            .filter(|node| node.has_tag_name("symbol"))
            .map(|node| {
                let name = node
                    .attribute("id")
                    .expect("file icon symbol ID")
                    .to_owned();
                (name, node.range())
            })
            .collect();
        Self { xml, symbols }
    }

    fn render(&self, icon: &Descriptor, colors: &BTreeMap<&str, &str>, side: u32) -> Vec<u8> {
        let primary = colors[icon.tone.as_str()];
        let secondary = icon
            .secondary_tone
            .as_deref()
            .map_or(primary, |tone| colors[tone]);
        let symbol = &self.xml[self.symbols[&icon.symbol].clone()];
        let symbol = symbol.replace("var(--file-icon-secondary, currentColor)", secondary);
        let svg = format!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" width="{side}" height="{side}" viewBox="0 0 16 16" fill="none" color="{primary}"><defs>{symbol}</defs><use xlink:href="#{}" width="16" height="16"/></svg>"##,
            icon.symbol
        );
        let tree = usvg::Tree::from_str(&svg, &usvg::Options::default())
            .expect("parse standalone file icon");
        let mut pixels = tiny_skia::Pixmap::new(side, side).expect("allocate file icon");
        resvg::render(
            &tree,
            tiny_skia::Transform::identity(),
            &mut pixels.as_mut(),
        );
        assert!(
            pixels.pixels().iter().any(|pixel| pixel.alpha() != 0),
            "file icon {} has no visible pixels",
            icon.symbol
        );
        pixels.encode_png().expect("encode file icon PNG")
    }
}
