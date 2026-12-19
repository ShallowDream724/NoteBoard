use merman::svg::{HeadlessError, HeadlessRenderer, SvgOutputPolicy, SvgPipelinePreset};
use merman::{MermaidConfig, runtime::RuntimePolicy};
use merman_core::preprocess::{parse_frontmatter_yaml_fields, split_frontmatter_block};
use serde_json::{Value, json};

use crate::{RenderError, Theme, checkpoint};

pub(crate) fn render(
    renderer: &HeadlessRenderer,
    source: &str,
    cancelled: &impl Fn() -> bool,
) -> Result<String, RenderError> {
    checkpoint(cancelled)?;
    let semantic = renderer
        .prepare_semantic_sync(source)
        .map_err(mermaid_error)?
        .ok_or(RenderError::UnknownDiagram)?;
    checkpoint(cancelled)?;
    let layout = semantic.continue_layout().map_err(mermaid_error)?;
    checkpoint(cancelled)?;
    layout
        .render_svg_with_pipeline_and_debug(
            renderer.svg_options(),
            &renderer.svg_debug_options(),
            renderer.svg_pipeline().expect("preview SVG pipeline"),
        )
        .map_err(mermaid_error)
}

fn mermaid_error(error: HeadlessError) -> RenderError {
    match error {
        HeadlessError::Parse(merman::Error::DetectType(_)) => RenderError::UnknownDiagram,
        other => RenderError::Mermaid(other.to_string().chars().take(512).collect()),
    }
}

/// Whether the diagram's front matter or an init directive asks for the `handDrawn` look.
pub(crate) fn hand_drawn(mut source: &str) -> bool {
    if !source.contains("handDrawn") {
        return false;
    }
    let mut requested = false;
    if let Some(frontmatter) = split_frontmatter_block(source) {
        source = frontmatter.stripped;
        let body = frontmatter.dedented_body;
        if body.contains("handDrawn") && let Ok(fields) = parse_frontmatter_yaml_fields(&body) {
            requested = fields
                .get("config")
                .and_then(|config| config.get("look"))
                .and_then(Value::as_str)
                == Some("handDrawn");
        }
    }

    while let Some((prefix, rest)) = source.split_once("%%{") {
        if !prefix.rsplit('\n').next().unwrap_or_default().trim().is_empty() {
            source = rest;
            continue;
        }
        let Some((directive, remaining)) = rest.split_once("}%%") else { break };
        source = remaining;
        let Some((name, args)) = directive.split_once(':') else { continue };
        if matches!(name.trim(), "init" | "initialize")
            && let Some(look) = directive_look(args.trim())
        {
            requested = look;
        }
    }
    requested
}

/// Inspect the init object's own fields, so quoted strings and nested settings stay opaque.
fn directive_look(args: &str) -> Option<bool> {
    let fields = args.strip_prefix('{')?;
    let mut look = None;
    let mut start = 0;
    let mut nesting = 0;
    let mut quote = None;
    let mut escaped = false;
    for (index, byte) in fields.bytes().enumerate() {
        if let Some(delimiter) = quote {
            if escaped {
                escaped = false;
            } else if byte == b'\\' {
                escaped = true;
            } else if byte == delimiter {
                quote = None;
            }
            continue;
        }
        match byte {
            b'\'' | b'"' => quote = Some(byte),
            b'{' | b'[' => nesting += 1,
            b',' | b'}' if nesting == 0 => {
                if let Some((key, value)) = fields[start..index].split_once(':')
                    && matches!(key.trim(), "look" | "'look'" | "\"look\"")
                {
                    look = Some(matches!(value.trim(), "handDrawn" | "'handDrawn'" | "\"handDrawn\""));
                }
                if byte == b'}' {
                    return look;
                }
                start = index + 1;
            }
            b'}' | b']' => nesting -= 1,
            _ => {}
        }
    }
    None
}

#[cfg(test)]
#[test]
fn detects_hand_drawn_look() {
    let cases: Vec<(String, String, bool)> = serde_json::from_str(include_str!(
        "../../../../test/diagram-preview/mermaidLookCases.json"
    ))
    .unwrap();
    for (name, source, expected) in cases {
        assert_eq!(hand_drawn(&source), expected, "{name}");
    }
}

/// Sketched shapes fill with hatching in the fill color. The plain palette's pale fills
/// vanish as hatching on paper, so the sketch uses stronger ones, and a handwriting face.
/// Kept in step with `HAND_DRAWN` in `src/features/diagram-preview/mermaidTheme.ts`.
fn sketch(theme: Theme, variables: &mut Value) {
    let colors = match theme {
        Theme::Light => json!({
            "primaryColor": "#bfdbfe", "secondaryColor": "#bbf7d0", "tertiaryColor": "#e9d5ff",
            "primaryBorderColor": "#5b7fb8", "secondaryBorderColor": "#4f9a6c",
            "tertiaryBorderColor": "#8b6bbf", "lineColor": "#5f6f86", "defaultLinkColor": "#5f6f86",
            "clusterBkg": "#eef2f7", "actorBkg": "#bfdbfe", "actorBorder": "#5b7fb8",
            "noteBkgColor": "#fde68a", "noteBorderColor": "#c9a93a",
        }),
        Theme::Sepia => json!({
            "primaryColor": "#e2d3b4", "secondaryColor": "#d3ddbd", "tertiaryColor": "#e6cfc4",
            "primaryBorderColor": "#7a705f", "secondaryBorderColor": "#6f7a5c",
            "tertiaryBorderColor": "#8a6e62", "actorBkg": "#e2d3b4", "actorBorder": "#7a705f",
        }),
        Theme::Dark => json!({
            "primaryColor": "#3a5a86", "secondaryColor": "#2f6052", "tertiaryColor": "#54467a",
            "primaryBorderColor": "#9bb3d4", "secondaryBorderColor": "#8cc2b0",
            "tertiaryBorderColor": "#b8a8d8", "actorBkg": "#3a5a86", "actorBorder": "#9bb3d4",
        }),
    };
    if let (Some(variables), Value::Object(colors)) = (variables.as_object_mut(), colors) {
        variables.extend(colors);
    }
}

/// Latin handwriting faces that ship with Windows, then KaiTi for Chinese.
const HAND_FONT: &str = r#""Segoe Print", "Ink Free", KaiTi, STKaiti, sans-serif"#;

pub(crate) fn build_renderer(theme: Theme, font: Option<&str>, hand_drawn: bool) -> HeadlessRenderer {
    // Rounded by default; a diagram's own front matter may choose `classic` or `handDrawn`.
    let mut config = json!({"securityLevel": "strict", "startOnLoad": false, "look": "neo"});
    match theme {
        // NoteBoard's own light colors, shared with export in mermaidTheme.ts.
        Theme::Light => {
            config["theme"] = Value::from("base");
            config["themeVariables"] = json!({
                "background": "#ffffff", "primaryColor": "#eff6ff",
                "secondaryColor": "#f0fdf4", "tertiaryColor": "#faf5ff",
                "primaryTextColor": "#1e293b", "secondaryTextColor": "#1e293b",
                "tertiaryTextColor": "#1e293b", "textColor": "#334155",
                "primaryBorderColor": "#93b4e8", "secondaryBorderColor": "#8fcfa6",
                "tertiaryBorderColor": "#c4a8e8", "lineColor": "#8193ab",
                "defaultLinkColor": "#8193ab", "edgeLabelBackground": "#ffffff",
                "clusterBkg": "#f8fafc", "clusterBorder": "#cbd5e1", "actorBkg": "#eff6ff",
                "actorBorder": "#93b4e8", "actorTextColor": "#1e293b",
                "signalColor": "#64748b", "signalTextColor": "#1e293b",
                "labelBoxBkgColor": "#f8fafc", "labelTextColor": "#334155",
                "noteBkgColor": "#fefce8", "noteBorderColor": "#e6d37a", "noteTextColor": "#3f3a1e",
            });
        }
        Theme::Dark => {
            config["theme"] = Value::from("base");
            config["themeVariables"] = json!({
                "darkMode": true, "background": "#0f172a", "primaryColor": "#25364c",
                "secondaryColor": "#24413c", "tertiaryColor": "#38314a",
                "primaryTextColor": "#c6cfdd", "secondaryTextColor": "#c6cfdd",
                "tertiaryTextColor": "#c6cfdd", "textColor": "#c6cfdd",
                "primaryBorderColor": "#8097b6", "secondaryBorderColor": "#739e91",
                "tertiaryBorderColor": "#9b8eb6", "lineColor": "#a4b3c9",
                "defaultLinkColor": "#a4b3c9", "edgeLabelBackground": "#1e293b",
                "clusterBkg": "#182337", "clusterBorder": "#60758f", "actorBkg": "#25364c",
                "actorBorder": "#8097b6", "actorTextColor": "#c6cfdd",
                "signalColor": "#a4b3c9", "signalTextColor": "#c6cfdd",
                "labelBoxBkgColor": "#1e293b", "labelTextColor": "#c6cfdd",
            });
        }
        Theme::Sepia => {
            config["theme"] = Value::from("base");
            config["themeVariables"] = json!({
                "background": "#faf9f5", "primaryColor": "#eee9de",
                "secondaryColor": "#e9eddf", "tertiaryColor": "#eee5e1",
                "primaryTextColor": "#45433c", "secondaryTextColor": "#45433c",
                "tertiaryTextColor": "#45433c", "textColor": "#45433c",
                "primaryBorderColor": "#8c8475", "secondaryBorderColor": "#858c74",
                "tertiaryBorderColor": "#9b8278", "lineColor": "#716d62",
                "defaultLinkColor": "#716d62", "edgeLabelBackground": "#faf9f5",
                "clusterBkg": "#f3f0e8", "clusterBorder": "#a39a8a", "actorBkg": "#eee9de",
                "actorBorder": "#8c8475", "actorTextColor": "#45433c",
                "signalColor": "#716d62", "signalTextColor": "#45433c",
                "labelBoxBkgColor": "#faf9f5", "labelTextColor": "#45433c",
            });
        }
    }
    // Labels in the document's own font, or a handwriting one for a sketch. Merman measures
    // from its tables of known fonts, and an unknown family falls back to the generic family
    // at the end.
    let font = if hand_drawn {
        sketch(theme, &mut config["themeVariables"]);
        // Merman draws cylinders as plain paths inside a `rough-node`, which the theme's
        // `.node path` fill rule misses, so they come out in the default black.
        let color = |name: &str| config["themeVariables"][name].as_str().unwrap_or("none").to_owned();
        let css = format!(
            ".rough-node .outer-path{{fill:{};stroke:{};stroke-width:1.3px;}}",
            color("primaryColor"),
            color("primaryBorderColor"),
        );
        config["themeCSS"] = Value::from(css);
        // The same strokes on every render, as the web export draws them.
        config["handDrawnSeed"] = Value::from(1);
        Some(HAND_FONT)
    } else {
        font
    };
    if let Some(font) = font {
        config["fontFamily"] = Value::from(font);
        config["themeVariables"]["fontFamily"] = Value::from(font);
    }
    let svg_output = SvgOutputPolicy {
        preset: SvgPipelinePreset::ResvgSafe,
        root_background_color: Some("transparent".into()),
        ..SvgOutputPolicy::default()
    };
    let clock = RuntimePolicy::deterministic()
        .try_with_system_clock()
        .expect("Merman system-clock feature is enabled");
    let runtime = clock.clone().try_with_system_time_zone().unwrap_or(clock);
    HeadlessRenderer::new()
        .with_runtime_policy(runtime)
        .with_site_config(MermaidConfig::from_value(config))
        .with_strict_parsing()
        .with_svg_pipeline(svg_output.pipeline())
}
