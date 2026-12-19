use std::sync::OnceLock;

use merman::svg::{HeadlessError, HeadlessRenderer, SvgOutputPolicy, SvgPipelinePreset};
use merman::{MermaidConfig, runtime::RuntimePolicy};
use serde_json::{Value, json};

use crate::{RenderError, Theme, checkpoint};

pub(crate) fn render(
    renderer: &OnceLock<HeadlessRenderer>,
    source: &str,
    theme: Theme,
    cancelled: &impl Fn() -> bool,
) -> Result<String, RenderError> {
    let renderer = renderer.get_or_init(|| build_renderer(theme));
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

fn build_renderer(theme: Theme) -> HeadlessRenderer {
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
