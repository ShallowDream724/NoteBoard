use ratex_layout::{LayoutOptions, layout, to_display_list, validate_layout};
use ratex_svg::{SvgColorSyntax, SvgOptions, render_to_svg_with_color_syntax};
use ratex_types::{color::Color, math_style::MathStyle};

use crate::{RenderError, Theme, checkpoint};

const MAX_SOURCE_UNITS: usize = 16_384;
const MAX_SOURCE_GROUP_DEPTH: usize = 64;
const MAX_DISPLAY_ITEMS: usize = 4_096;

pub(crate) fn render(
    source: &str,
    display: bool,
    theme: Theme,
    cancelled: &impl Fn() -> bool,
) -> Result<String, RenderError> {
    check_source(source)?;
    let style = if display {
        MathStyle::Display
    } else {
        MathStyle::Text
    };
    let color = match theme {
        Theme::Light => "#172033",
        Theme::Sepia => "#45433c",
        Theme::Dark => "#c6cfdd",
    };
    let options = LayoutOptions::default()
        .with_style(style)
        .with_color(Color::from_hex(color).expect("valid theme foreground"));
    let ast = ratex_parser::parse(source)
        .map_err(|error| RenderError::Math(error.to_string().chars().take(512).collect()))?;
    checkpoint(cancelled)?;
    let layout = layout(&ast, &options);
    validate_layout(&layout).map_err(RenderError::Math)?;
    let list = to_display_list(&layout);
    if list.items.len() > MAX_DISPLAY_ITEMS {
        return Err(RenderError::Limit("公式排版结果过大"));
    }
    checkpoint(cancelled)?;
    Ok(render_to_svg_with_color_syntax(
        &list,
        &SvgOptions {
            font_size: if display { 19.0 } else { 16.0 },
            padding: 2.0,
            stroke_width: 1.0,
            embed_glyphs: true,
            ..SvgOptions::default()
        },
        SvgColorSyntax::Rgb,
    ))
}

fn check_source(source: &str) -> Result<(), RenderError> {
    if source.encode_utf16().take(MAX_SOURCE_UNITS + 1).count() > MAX_SOURCE_UNITS {
        return Err(RenderError::Limit("公式源码过长"));
    }
    let mut depth = 0_usize;
    let mut chars = source.chars();
    while let Some(character) = chars.next() {
        match character {
            '\\' => {
                chars.next();
            }
            '%' => {
                for character in chars.by_ref() {
                    if character == '\n' {
                        break;
                    }
                }
            }
            '{' => {
                depth += 1;
                if depth > MAX_SOURCE_GROUP_DEPTH {
                    return Err(RenderError::Limit("公式嵌套过深"));
                }
            }
            '}' => depth = depth.saturating_sub(1),
            _ => {}
        }
    }
    Ok(())
}
