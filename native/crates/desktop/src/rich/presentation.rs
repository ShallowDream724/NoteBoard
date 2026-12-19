use noteboard_settings::{NavigationPanelMode, Settings, TableColumnResizeMode};

#[derive(Clone, Copy)]
pub(crate) struct Presentation {
    pub(super) size: f32,
    pub(super) mono_size: f32,
    pub(super) line_height: f32,
    pub(super) font_revision: u64,
    /// CSS font stack for diagram labels.
    pub(super) diagram_font: &'static str,
    width: Width,
    pub(super) math: bool,
    pub(super) mermaid: bool,
    pub(super) block_handle: bool,
    pub(super) ask_before_replacing: bool,
    pub(super) native_controls: bool,
    pub(super) selection_above: bool,
    pub(super) docked_navigation: bool,
    pub(super) adjacent_columns: bool,
}

#[derive(Clone, Copy)]
enum Width {
    Ratio(f32),
    Pixels(f32),
}

impl Presentation {
    pub(crate) fn new(settings: &Settings) -> Self {
        let typography = &settings.typography;
        let editor = &settings.editor;
        let value = typography.content_width.trim();
        let width = match value {
            "narrow" => Width::Ratio(0.65),
            "standard" => Width::Ratio(0.8),
            "wide" => Width::Ratio(0.92),
            "full" => Width::Ratio(1.0),
            value => {
                let dimension = |unit: &str| {
                    value
                        .strip_suffix(unit)?
                        .trim()
                        .parse::<f32>()
                        .ok()
                        .filter(|n| n.is_finite())
                };
                if let Some(px) = dimension("px").or_else(|| dimension("rem").map(|rem| rem * 16.0))
                {
                    Width::Pixels(px.max(1.0))
                } else {
                    let percent = dimension("%")
                        .or_else(|| dimension("vw"))
                        .or_else(|| value.parse::<f32>().ok().filter(|n| n.is_finite()));
                    Width::Ratio(percent.unwrap_or(80.0).clamp(40.0, 100.0) / 100.0)
                }
            }
        };
        Self {
            size: typography.content_font_size.clamp(10, 48) as f32,
            mono_size: typography.mono_font_size.clamp(8, 48) as f32,
            line_height: (typography.content_line_height as f32).clamp(1.0, 3.0),
            font_revision: 0,
            diagram_font: super::diagrams::font_stack(typography),
            width,
            math: editor.enable_math,
            mermaid: editor.enable_mermaid,
            block_handle: editor.enable_block_handle,
            ask_before_replacing: editor.confirm_image_replace,
            native_controls: !editor.pure_markdown,
            selection_above: editor.selection_toolbar_position == "above",
            docked_navigation: editor.navigation_panel_mode == NavigationPanelMode::Docked,
            adjacent_columns: editor.table_column_resize_mode == TableColumnResizeMode::Adjacent,
        }
    }

    pub(crate) fn width(self, available: f32) -> f32 {
        let width = match self.width {
            Width::Ratio(ratio) => available * ratio,
            Width::Pixels(px) => px,
        };
        width.clamp(1.0, available.max(1.0))
    }

    pub(super) fn page(self, available: f32) -> (f32, f32, f32) {
        let compact = available <= 720.0;
        let margin = if compact { 64.0_f32 } else { 80.0 }.min(available / 5.0);
        let lane = (available - margin * 2.0).max(1.0);
        (
            if available <= 960.0 { lane } else { self.width(available).min(lane) },
            self.size * if compact { 2.8 } else { 3.2 },
            self.size * self.line_height * 4.0,
        )
    }

    pub(super) fn caption_size(self) -> f32 {
        self.size * 0.85
    }
}

impl Default for Presentation {
    fn default() -> Self {
        Self::new(&Settings::default())
    }
}
