//! SVG output.

use core::fmt::{self, Write};
use std::string::String;

use crate::{GRID, IconName, STROKE_WIDTH, Shape};

impl IconName {
    /// Writes the icon as an SVG document whose strokes take the current text color
    /// (`currentColor`).
    ///
    /// # Errors
    ///
    /// Returns any error from `out`.
    ///
    /// # Examples
    ///
    /// ```
    /// use cpui_icons::IconName;
    ///
    /// let mut svg = String::new();
    /// IconName::Plus.write_svg(&mut svg).unwrap();
    /// assert!(svg.starts_with("<svg"));
    /// ```
    pub fn write_svg(self, out: &mut impl Write) -> fmt::Result {
        write!(
            out,
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="{GRID}" height="{GRID}" viewBox="0 0 {GRID} {GRID}" fill="none" stroke="currentColor" stroke-width="{STROKE_WIDTH}" stroke-linecap="round" stroke-linejoin="round">"#
        )?;
        for shape in &self.shapes() {
            match *shape {
                Shape::Line { from, to } => write!(
                    out,
                    r#"<line x1="{}" y1="{}" x2="{}" y2="{}"/>"#,
                    Num(from.0),
                    Num(from.1),
                    Num(to.0),
                    Num(to.1)
                )?,
                Shape::Circle { center, radius } => write!(
                    out,
                    r#"<circle cx="{}" cy="{}" r="{}"/>"#,
                    Num(center.0),
                    Num(center.1),
                    Num(radius)
                )?,
                Shape::Arc {
                    center,
                    radius,
                    start,
                    end,
                } => {
                    let point = |degrees: f32| {
                        let angle = degrees.to_radians();
                        (
                            center.0 + radius * angle.cos(),
                            center.1 + radius * angle.sin(),
                        )
                    };
                    let (a, b) = (point(start), point(end));
                    let large = u8::from(end - start > 180.0);
                    write!(
                        out,
                        r#"<path d="M{} {}A{r} {r} 0 {large} 1 {} {}"/>"#,
                        Num(a.0),
                        Num(a.1),
                        Num(b.0),
                        Num(b.1),
                        r = Num(radius)
                    )?;
                }
            }
        }
        out.write_str("</svg>")
    }

    /// The icon as an SVG document whose strokes take the current text color (`currentColor`).
    ///
    /// # Examples
    ///
    /// ```
    /// use cpui_icons::IconName;
    ///
    /// let svg = IconName::Search.to_svg();
    /// assert!(svg.contains(r#"viewBox="0 0 24 24""#));
    /// ```
    pub fn to_svg(self) -> String {
        let mut svg = String::new();
        // Writing to a `String` does not fail.
        let _ = self.write_svg(&mut svg);
        svg
    }
}

/// A coordinate with at most three decimals and no trailing zeros.
struct Num(f32);

impl fmt::Display for Num {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let rounded = (self.0 * 1000.0).round() / 1000.0;
        // Avoids "-0".
        let value = if rounded == 0.0 { 0.0 } else { rounded };
        write!(f, "{value}")
    }
}
