use std::{env, fmt::Write, fs, path::PathBuf};

// Keep the native shell and the embedded editors on the same design tokens.
// Resolve the three semantic color tables when building, never while painting.
const SOURCES: &[&str] = &[
    "../../../src/styles/chenGuangContent.css",
    "../../../src/styles/globals.css",
];
const TOKENS: &[(&str, &str)] = &[
    ("paper", "editor-bg"),
    ("bar", "editor-surface"),
    ("code", "editor-code-bg"),
    ("code_surface", "code-block-bg"),
    ("code_language", "code-language-text"),
    ("syntax_keyword", "hljs-keyword"),
    ("syntax_builtin", "hljs-class"),
    ("syntax_string", "hljs-string"),
    ("syntax_number", "hljs-number"),
    ("syntax_comment", "hljs-comment"),
    ("syntax_attr", "hljs-attr"),
    ("syntax_punctuation", "hljs-punctuation"),
    ("syntax_title", "hljs-title"),
    ("inline_code_bg", "code-inline-bg"),
    ("inline_code_ink", "code-inline-text"),
    ("search_active", "cm-search-active-bg"),
    ("ink", "editor-text"),
    ("muted", "editor-text-secondary"),
    ("faint", "editor-text-muted"),
    ("heading", "editor-heading"),
    ("accent", "editor-accent"),
    ("accent_strong", "accent-strong"),
    ("link", "editor-link"),
    ("border", "editor-border"),
    ("hover", "toolbar-hover"),
    ("active", "toolbar-active"),
    ("sidebar", "explorer-bg"),
    ("statusbar", "statusbar-bg"),
    ("tree_ink", "explorer-text"),
    ("tree_muted", "explorer-text-muted"),
    ("tree_hover", "explorer-hover"),
    ("tree_border", "explorer-border"),
    ("tree_branch", "explorer-indent-guide-active"),
    ("tree_selected", "explorer-active"),
    ("save_pending", "save-pending-text"),
    ("save_error", "save-error-text"),
];

pub fn build() {
    let mut css = String::new();
    for source in SOURCES {
        println!("cargo:rerun-if-changed={source}");
        css.push_str(&fs::read_to_string(source).expect("read NoteBoard theme tokens"));
    }
    let mut code = String::from("match self {\n");
    for (theme, variant, titlebar, bg) in [
        ("chen-guang", "ChenGuang", 0xdce9fd, 0xf8fafc),
        ("hu-po", "HuPo", 0xf4e2d9, 0xefeee9),
        ("mo-ye", "MoYe", 0x2a3f5d, 0x151f30),
    ] {
        let selector = format!(":root[data-theme=\"{theme}\"] {{");
        let blocks: Vec<_> = css
            .match_indices(&selector)
            .filter_map(|(at, _)| {
                css[at + selector.len()..]
                    .split_once('}')
                    .map(|(block, _)| block)
            })
            .collect();
        let token = |name: &str| {
            let prefix = format!("--{name}:");
            let value = blocks
                .iter()
                .flat_map(|block| block.lines())
                .filter_map(|line| line.trim().strip_prefix(&prefix))
                .next()
                .unwrap_or_else(|| panic!("missing color {name} for {theme}"));
            value.trim().trim_end_matches(';')
        };
        writeln!(code, "Self::{variant} => Palette {{").unwrap();
        for &(field, name) in TOKENS {
            let hex = token(name).strip_prefix('#').expect("hex theme color");
            assert_eq!(hex.len(), 6, "expected RGB for {theme} {name}");
            let rgb = u32::from_str_radix(hex, 16).expect("theme RGB");
            writeln!(code, "{field}: Color::hex(0x{rgb:06x}),").unwrap();
        }
        writeln!(
            code,
            "bg: Color::hex(0x{bg:06x}), titlebar: Color::hex(0x{titlebar:06x}),"
        )
        .unwrap();
        let selection = token("editor-selection")
            .strip_prefix("rgba(")
            .and_then(|s| s.strip_suffix(')'))
            .expect("RGBA selection color");
        let mut channels = selection.split(',').map(str::trim);
        let mut rgb = 0_u32;
        for _ in 0..3 {
            let channel: u8 = channels
                .next()
                .expect("selection channel")
                .parse()
                .expect("RGB byte");
            rgb = (rgb << 8) | u32::from(channel);
        }
        let opacity: f32 = channels
            .next()
            .expect("selection opacity")
            .parse()
            .expect("alpha fraction");
        assert!(channels.next().is_none() && (0.0..=1.0).contains(&opacity));
        writeln!(
            code,
            "selected: Color::hex(0x{rgb:06x}).alpha({opacity:?}),"
        )
        .unwrap();
        writeln!(
            code,
            "dark: {}, amber: {} }},",
            variant == "MoYe",
            variant == "HuPo"
        )
        .unwrap();
    }
    code.push('}');
    let out = PathBuf::from(env::var_os("OUT_DIR").expect("Cargo output directory"));
    fs::write(out.join("noteboard_palette.rs"), code).expect("write native theme table");
}
