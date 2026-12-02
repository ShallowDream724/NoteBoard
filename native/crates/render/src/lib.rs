//! Headless rendering for NoteBoard's Mermaid and TeX blocks.

mod math;
mod mermaid;
mod raster;
#[cfg(test)]
mod tests;

use std::sync::OnceLock;

use merman::svg::HeadlessRenderer;

pub use raster::{export_svg, rasterize_svg, rasterize_svg_at_scale};

#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
pub enum Theme {
    #[default]
    Light,
    Sepia,
    Dark,
}

#[derive(Debug)]
pub struct RenderedImage {
    pub svg: String,
    pub width: u32,
    pub height: u32,
    pub logical_width: f32,
    pub logical_height: f32,
    /// Straight-alpha RGBA pixels in row-major order.
    pub rgba: Vec<u8>,
}

#[derive(Debug, thiserror::Error)]
pub enum RenderError {
    #[error("已取消预览")]
    Cancelled,
    #[error("缺少 Mermaid 图表类型")]
    UnknownDiagram,
    #[error("Mermaid 图表排版失败：{0}")]
    Mermaid(String),
    #[error("公式排版失败：{0}")]
    Math(String),
    #[error("{0}")]
    Limit(&'static str),
    #[error("SVG 无法显示：{0}")]
    Svg(String),
}

/// A reusable renderer. The caller schedules these synchronous operations off the UI thread.
#[derive(Default)]
pub struct Renderer {
    light: OnceLock<HeadlessRenderer>,
    sepia: OnceLock<HeadlessRenderer>,
    dark: OnceLock<HeadlessRenderer>,
}

impl Renderer {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn render_mermaid(&self, source: &str, theme: Theme) -> Result<RenderedImage, RenderError> {
        self.render_mermaid_cancellable(source, theme, || false)
    }

    /// Render a diagram, stopping before the next stage when the caller cancels.
    pub fn render_mermaid_cancellable(
        &self,
        source: &str,
        theme: Theme,
        cancelled: impl Fn() -> bool,
    ) -> Result<RenderedImage, RenderError> {
        self.mermaid_at_scale(source, theme, 1.0, cancelled)
    }

    pub fn render_mermaid_at_scale(
        &self,
        source: &str,
        theme: Theme,
        pixel_scale: f32,
    ) -> Result<RenderedImage, RenderError> {
        self.mermaid_at_scale(source, theme, pixel_scale, || false)
    }

    fn mermaid_at_scale(
        &self,
        source: &str,
        theme: Theme,
        pixel_scale: f32,
        cancelled: impl Fn() -> bool,
    ) -> Result<RenderedImage, RenderError> {
        checkpoint(&cancelled)?;
        let renderer = match theme {
            Theme::Light => &self.light,
            Theme::Sepia => &self.sepia,
            Theme::Dark => &self.dark,
        };
        let svg = mermaid::render(renderer, source, theme, &cancelled)?;
        raster::rasterize(svg, pixel_scale, &cancelled)
    }

    pub fn render_math(
        &self,
        source: &str,
        display: bool,
        theme: Theme,
    ) -> Result<RenderedImage, RenderError> {
        self.render_math_cancellable(source, display, theme, || false)
    }

    /// Render a formula, stopping before the next stage when the caller cancels.
    pub fn render_math_cancellable(
        &self,
        source: &str,
        display: bool,
        theme: Theme,
        cancelled: impl Fn() -> bool,
    ) -> Result<RenderedImage, RenderError> {
        self.math_at_scale(source, display, theme, 1.0, cancelled)
    }

    pub fn render_math_at_scale(
        &self,
        source: &str,
        display: bool,
        theme: Theme,
        pixel_scale: f32,
    ) -> Result<RenderedImage, RenderError> {
        self.math_at_scale(source, display, theme, pixel_scale, || false)
    }

    fn math_at_scale(
        &self,
        source: &str,
        display: bool,
        theme: Theme,
        pixel_scale: f32,
        cancelled: impl Fn() -> bool,
    ) -> Result<RenderedImage, RenderError> {
        checkpoint(&cancelled)?;
        let svg = math::render(source, display, theme, &cancelled)?;
        raster::rasterize(svg, pixel_scale, &cancelled)
    }
}

fn checkpoint(cancelled: &impl Fn() -> bool) -> Result<(), RenderError> {
    if cancelled() {
        return Err(RenderError::Cancelled);
    }
    Ok(())
}
