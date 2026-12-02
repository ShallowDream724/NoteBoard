use super::*;
use crate::palette::ThemeName;
use std::fmt::Write;
use unicode_segmentation::UnicodeSegmentation;

const WIDTH: f32 = 960.0;
const MARGIN: f32 = 22.0;
const CONTENT: f32 = WIDTH - 2.0 * MARGIN;
const GAP: f32 = 10.0;
const MAX_SVG: usize = 8 * 1024 * 1024 - 1024;

pub(super) fn generate(model: &Infographic, dark: bool, family: &str) -> Result<Vec<u8>, String> {
    let palette = if dark {
        ThemeName::MoYe
    } else {
        ThemeName::ChenGuang
    }
    .palette();
    let design = Design::new(&model.data);
    let mut sheet = Sheet {
        plot: Vector::default(),
        palette,
        design,
        y: MARGIN,
    };
    for label in [
        Label::new(model.title(), 24.0, palette.ink).bold(),
        Label::new(model.subtitle(), 14.0, palette.muted),
    ] {
        sheet.y += sheet.plot.paragraph(MARGIN, sheet.y, CONTENT, &label);
    }
    if !model.title().is_empty() || !model.subtitle().is_empty() {
        sheet.y += 12.0;
    }
    let before = sheet.y;
    let items = model.items();
    match model.template {
        Template::Metrics => sheet.grid(items, model.columns(), metric),
        Template::Sequence(mode) => sheet.sequence(items, mode),
        Template::Funnel => sheet.funnel(items),
        Template::Comparison => sheet.grid(array(&model.data, "groups"), 4, comparison),
        Template::Quadrant => sheet.quadrant(&model.data),
        Template::Chart => sheet.chart(&Chart::new(&model.data["chart"]))?,
    }
    if sheet.y == before {
        sheet.detail("暂无信息图数据", palette.muted);
    }
    limit(&sheet.plot.xml)?;

    let height = (sheet.y + MARGIN).ceil();
    let font = font_stack(family);
    let mut svg = String::new();
    let _ = write!(
        svg,
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="{WIDTH}" height="{height}" viewBox="0 0 {WIDTH} {height}" role="img">"#
    );
    let _ = write!(
        svg,
        "<title>{}</title>",
        Xml(if model.title().is_empty() {
            "信息图"
        } else {
            model.title()
        })
    );
    if !model.subtitle().is_empty() {
        let _ = write!(svg, "<desc>{}</desc>", Xml(model.subtitle()));
    }
    let paper = if matches!(design, Design::Minimal) {
        palette.paper
    } else {
        palette.bar
    };
    if matches!(design, Design::Gradient) {
        let a = Rgb(paper.mix(palette.accent, 0.08));
        let b = Rgb(paper);
        let _ = write!(
            svg,
            r#"<defs><linearGradient id="page" x2="100%" y2="100%"><stop stop-color="{a}"/><stop offset="1" stop-color="{b}"/></linearGradient></defs><rect width="{WIDTH}" height="{height}" fill="url(#page)"/>"#
        );
    } else {
        let _ = write!(
            svg,
            r#"<rect width="{WIDTH}" height="{height}" fill="{}"/>"#,
            Rgb(paper)
        );
    }
    let _ = write!(
        svg,
        r#"<g font-family="{}" xml:space="preserve">"#,
        Xml(&font)
    );
    svg.push_str(&sheet.plot.xml);
    svg.push_str("</g></svg>");
    limit(&svg)?;
    Ok(svg.into_bytes())
}

fn limit(xml: &str) -> Result<(), String> {
    if xml.len() > MAX_SVG {
        Err("完整信息图超过 SVG 导出大小限制".into())
    } else {
        Ok(())
    }
}

#[derive(Clone, Copy)]
enum Design {
    Plain,
    Modern,
    Minimal,
    Gradient,
}

impl Design {
    fn new(data: &Value) -> Self {
        match string(data, &["theme"]) {
            "modern" => Self::Modern,
            "minimal" => Self::Minimal,
            "gradient" => Self::Gradient,
            _ => Self::Plain,
        }
    }
}

struct Sheet {
    plot: Vector,
    palette: Palette,
    design: Design,
    y: f32,
}

impl Sheet {
    fn detail(&mut self, text: impl Into<String>, color: Color) {
        let label = Label::new(text, 13.0, color);
        self.y += self
            .plot
            .paragraph(MARGIN + 4.0, self.y, CONTENT - 8.0, &label);
    }

    fn card(&mut self, x: f32, width: f32, card: &Card) -> f32 {
        let padding = 12.0;
        let inner = (width - 2.0 * padding).max(1.0);
        let content: Vec<_> = card
            .labels
            .iter()
            .map(|label| (label, label.lines(inner)))
            .collect();
        let height = content
            .iter()
            .map(|(label, lines)| label.height(lines.len()))
            .sum::<f32>()
            + 2.0 * padding;
        let rect = Rect::new(x, self.y, width, height);
        let color = card.accent;
        let fill = match self.design {
            Design::Gradient => card.fill.mix(color, 0.08),
            _ => card.fill,
        };
        let radius = if matches!(self.design, Design::Minimal) {
            2.0
        } else {
            8.0
        };
        let border = if card.highlight {
            color
        } else {
            self.palette.border
        };
        self.plot.panel(rect, radius, fill, border);
        if matches!(self.design, Design::Modern) {
            self.plot.rounded(
                Rect::new(x + 2.0, self.y + 7.0, 3.0, height - 14.0),
                1.5,
                color,
            );
        }
        let mut y = self.y + padding;
        for (label, lines) in content {
            self.plot.lines(x + padding, y, label, &lines);
            y += label.height(lines.len());
        }
        height
    }

    fn grid(&mut self, items: &[Value], columns: usize, build: fn(&Value, Palette) -> Card) {
        let columns = columns.min(items.len().max(1));
        let width = (CONTENT - (columns - 1) as f32 * GAP) / columns as f32;
        for row in items.chunks(columns) {
            let height = row.iter().enumerate().fold(0.0_f32, |height, (col, item)| {
                height.max(self.card(
                    MARGIN + col as f32 * (width + GAP),
                    width,
                    &build(item, self.palette),
                ))
            });
            self.y += height + GAP;
        }
    }

    fn sequence(&mut self, items: &[Value], mode: Sequence) {
        let badge = mode.badge_width();
        let x = MARGIN + badge + GAP;
        let center = MARGIN + badge / 2.0;
        for (index, item) in items.iter().enumerate() {
            let palette = self.palette;
            let color = accent(item, palette);
            let card = Card {
                labels: vec![
                    Label::new(string(item, &["title", "name", "label"]), 15.0, palette.ink).bold(),
                    Label::new(description(item), 13.0, palette.muted),
                    Label::new(status(item), 12.0, color),
                ],
                accent: color,
                fill: palette.paper,
                highlight: item["highlight"].as_bool() == Some(true),
            };
            let label = Label::new(mode.label(item, index), 13.0, color).bold();
            let lines = label.lines(badge - 12.0);
            let badge_height = label.height(lines.len()).max(18.0) + 10.0;
            let height = self.card(x, CONTENT - badge - GAP, &card).max(badge_height);
            if !matches!(mode, Sequence::List) && index + 1 < items.len() {
                self.plot.line(
                    (center, self.y + badge_height),
                    (center, self.y + height + GAP),
                    1.0,
                    palette.border,
                );
            }
            self.plot.rounded(
                Rect::new(MARGIN, self.y, badge, badge_height),
                6.0,
                palette.paper.mix(color, 0.10),
            );
            self.plot.lines(MARGIN + 6.0, self.y + 5.0, &label, &lines);
            self.y += height + GAP;
        }
    }

    fn funnel(&mut self, items: &[Value]) {
        let max = funnel_max(items);
        for item in items {
            let color = accent(item, self.palette);
            let width = CONTENT * funnel_fraction(item, max);
            let x = (WIDTH - width) * 0.5;
            let card = Card {
                labels: vec![
                    Label::new(funnel_label(item), 15.0, self.palette.ink).bold(),
                    Label::new(description(item), 13.0, self.palette.muted),
                ],
                accent: color,
                fill: self.palette.paper.mix(color, 0.20),
                highlight: true,
            };
            self.y += self.card(x, width, &card) + 6.0;
        }
    }

    fn quadrant(&mut self, data: &Value) {
        let points = array(data, "points");
        let palette = self.palette;
        for (page, window) in points
            .chunks(PAGE)
            .enumerate()
            .chain(points.is_empty().then_some((0, &[][..])))
        {
            self.plot.plot(MARGIN, self.y, CONTENT, 290.0, |plot| {
                draw_quadrant(plot, data, window, page * PAGE, palette);
            });
            self.y += 298.0;
            let axis_y = string(data, &["quadrantYLabel"]);
            self.detail(axis_y, palette.muted);
            if page == 0 {
                let axis_x = string(data, &["quadrantXLabel"]);
                if axis_x.chars().count() > 78 {
                    self.detail(axis_x, palette.muted);
                }
                for id in QUADRANTS {
                    let quadrant = &data["quadrants"][id];
                    let title = string(quadrant, &["title"]);
                    let description = description(quadrant);
                    if !title.is_empty() || !description.is_empty() {
                        self.detail(format!("{title}  {description}"), palette.muted);
                    }
                }
            }
            for (index, point) in window.iter().enumerate() {
                self.detail(
                    quadrant_label(point, page * PAGE + index),
                    accent(point, palette),
                );
            }
            self.y += GAP;
        }
    }

    fn chart(&mut self, chart: &Chart<'_>) -> Result<(), String> {
        if chart.empty() {
            return Ok(());
        }
        let palette = self.palette;
        // For a circular chart, preserve the sum of every category in its
        // series. Other plots stack category and series pages at readable sizes.
        let page_size = if chart.circular() { chart.count } else { PAGE };
        for offset in (0..chart.count).step_by(page_size) {
            let count = (chart.count - offset).min(page_size);
            for from in (0..chart.series.len()).step_by(chart.series_per_page()) {
                let series = chart.selection(offset, count, from);
                self.plot.plot(MARGIN, self.y, CONTENT, 260.0, |plot| {
                    chart.draw(plot, &series, offset, count, palette);
                });
                self.y += 266.0;
                for (index, (set, _)) in series.iter().enumerate() {
                    self.detail(
                        format!("● {}", string(set, &["name"])),
                        series_color(Some(set), index, palette),
                    );
                }
                for index in 0..count {
                    if chart.circular() {
                        let color = series_color(None, offset + index, palette);
                        let amount = series[0]
                            .1
                            .get(index)
                            .map(f32::to_string)
                            .unwrap_or_else(|| "—".into());
                        self.detail(
                            format!("● {}  {amount}", chart.category(offset + index)),
                            color,
                        );
                    } else {
                        self.detail(
                            chart.detail_line(&series, offset + index, index),
                            palette.muted,
                        );
                    }
                }
                self.y += GAP * 2.0;
                limit(&self.plot.xml)?;
            }
        }
        Ok(())
    }
}

struct Card {
    labels: Vec<Label>,
    accent: Color,
    fill: Color,
    highlight: bool,
}

fn metric(item: &Value, palette: Palette) -> Card {
    let color = accent(item, palette);
    let change = string(item, &["change", "tag"]);
    let (arrow, change_color) = match string(item, &["trend"]) {
        "up" if !change.is_empty() => ("↑ ", Color::hex(0x26966e)),
        "down" if !change.is_empty() => ("↓ ", Color::hex(0xc85060)),
        _ => ("", color),
    };
    Card {
        labels: vec![
            Label::new(
                string(item, &["label", "title", "name"]),
                14.0,
                palette.muted,
            ),
            Label::new(value(item, "value"), 25.0, color).bold(),
            Label::new(format!("{arrow}{change}"), 13.0, change_color),
            Label::new(description(item), 13.0, palette.muted),
        ],
        accent: color,
        fill: palette.paper,
        highlight: item["highlight"].as_bool() == Some(true),
    }
}

fn comparison(group: &Value, palette: Palette) -> Card {
    let color = accent(group, palette);
    let mut labels = vec![
        Label::new(string(group, &["name"]), 16.0, color).bold(),
        Label::new(string(group, &["badge"]), 12.0, color),
    ];
    for feature in array(group, "features") {
        labels.extend([
            Label::new(feature_label(feature), 14.0, palette.ink).bold(),
            Label::new(value(feature, "value"), 12.0, palette.muted),
            Label::new(description(feature), 12.0, palette.muted),
        ]);
    }
    Card {
        labels,
        accent: color,
        fill: palette.paper,
        highlight: group["highlight"].as_bool() == Some(true),
    }
}

struct Label {
    text: String,
    size: f32,
    color: Color,
    bold: bool,
}

impl Label {
    fn new(text: impl Into<String>, size: f32, color: Color) -> Self {
        Self {
            text: text.into(),
            size,
            color,
            bold: false,
        }
    }

    fn bold(mut self) -> Self {
        self.bold = true;
        self
    }

    fn height(&self, lines: usize) -> f32 {
        lines as f32 * self.size * 1.42
    }

    fn lines(&self, width: f32) -> Vec<&str> {
        if self.text.is_empty() {
            return Vec::new();
        }
        let mut lines = Vec::new();
        for paragraph in self.text.split('\n') {
            let (mut start, mut used) = (0, 0.0);
            for (offset, cluster) in paragraph.grapheme_indices(true) {
                // Leave room for full-width graphemes and wider Latin capitals.
                let factor = match cluster {
                    "M" | "W" | "m" | "w" | "@" => 1.0,
                    _ if cluster.is_ascii() => 0.70,
                    _ => 1.04,
                };
                let glyph = self.size * factor;
                if offset > start && used + glyph > width {
                    lines.push(&paragraph[start..offset]);
                    start = offset;
                    used = 0.0;
                }
                used += glyph;
            }
            lines.push(&paragraph[start..]);
        }
        lines
    }
}

#[derive(Default)]
struct Vector {
    xml: String,
    size: (f32, f32),
}

impl Vector {
    fn plot(&mut self, x: f32, y: f32, width: f32, height: f32, draw: impl FnOnce(&mut Self)) {
        let _ = write!(self.xml, r#"<g transform="translate({x} {y})">"#);
        self.size = (width, height);
        draw(self);
        self.xml.push_str("</g>");
    }

    fn panel(&mut self, rect: Rect, radius: f32, fill: Color, border: Color) {
        let Rect { x, y, w, h } = rect;
        let _ = write!(
            self.xml,
            r#"<rect x="{x:.2}" y="{y:.2}" width="{w:.2}" height="{h:.2}" rx="{radius}" fill="{}" stroke="{}" stroke-width="1"/>"#,
            Rgb(fill),
            Rgb(border)
        );
    }

    fn paragraph(&mut self, x: f32, y: f32, width: f32, label: &Label) -> f32 {
        let lines = label.lines(width);
        self.lines(x, y, label, &lines);
        label.height(lines.len())
    }

    fn lines(&mut self, x: f32, y: f32, label: &Label, lines: &[&str]) {
        for (i, line) in lines.iter().enumerate() {
            self.label(
                (x, y + label.height(i)),
                line,
                label.size,
                label.color,
                label.bold,
            );
        }
    }

    fn label(&mut self, (x, y): (f32, f32), text: &str, size: f32, color: Color, bold: bool) {
        if !text.is_empty() {
            let baseline = y + size * 0.94;
            let weight = if bold { 700 } else { 400 };
            let _ = write!(
                self.xml,
                r#"<text x="{x:.2}" y="{baseline:.2}" fill="{}" font-size="{size}" font-weight="{weight}">{}</text>"#,
                Rgb(color),
                Xml(text)
            );
        }
    }
}

impl Plot for Vector {
    fn size(&self) -> (f32, f32) {
        self.size
    }

    fn rect(&mut self, rect: Rect, color: Color) {
        self.rounded(rect, 0.0, color);
    }

    fn rounded(&mut self, rect: Rect, radius: f32, color: Color) {
        let Rect { x, y, w, h } = rect;
        let _ = write!(
            self.xml,
            r#"<rect x="{x:.2}" y="{y:.2}" width="{w:.2}" height="{h:.2}" rx="{radius}" fill="{}" fill-opacity="{:.3}"/>"#,
            Rgb(color),
            color.a
        );
    }

    fn line(&mut self, (x1, y1): (f32, f32), (x2, y2): (f32, f32), width: f32, color: Color) {
        let _ = write!(
            self.xml,
            r#"<line x1="{x1:.2}" y1="{y1:.2}" x2="{x2:.2}" y2="{y2:.2}" stroke-width="{width}" stroke="{}" stroke-opacity="{:.3}"/>"#,
            Rgb(color),
            color.a
        );
    }

    fn text(&mut self, size: f32, at: (f32, f32), text: impl Display, color: Color) {
        self.label(at, &text.to_string(), size, color, false);
    }

    fn sector(
        &mut self,
        (cx, cy): (f32, f32),
        (inner, outer): (f32, f32),
        (start, end): (f32, f32),
        color: Color,
    ) {
        if end - start <= f32::EPSILON {
            return;
        }
        let at = |radius: f32, angle: f32| (cx + radius * angle.cos(), cy + radius * angle.sin());
        let (x, y) = at(outer, start);
        let _ = write!(self.xml, r#"<path d="M{x:.3} {y:.3}"#);
        // An SVG arc cannot describe a full circle when start and end coincide.
        // Bisect only large arcs, including a one-value or otherwise full pie.
        let mut arc = |from: f32, to: f32, radius: f32, sweep: u8| {
            let count = if (to - from).abs() > std::f32::consts::PI {
                2
            } else {
                1
            };
            for segment in 1..=count {
                let angle = from + (to - from) * segment as f32 / count as f32;
                let (x, y) = at(radius, angle);
                let _ = write!(
                    self.xml,
                    " A{radius:.3} {radius:.3} 0 0 {sweep} {x:.3} {y:.3}"
                );
            }
        };
        arc(start, end, outer, 1);
        if inner > 0.0 {
            let (x, y) = at(inner, end);
            let _ = write!(self.xml, " L{x:.3} {y:.3}");
            // Reversed inner arc leaves a hole without relying on page color.
            let _ = write!(
                self.xml,
                " A{inner:.3} {inner:.3} 0 0 0 {:.3} {:.3}",
                at(inner, (start + end) / 2.0).0,
                at(inner, (start + end) / 2.0).1
            );
            let (x, y) = at(inner, start);
            let _ = write!(self.xml, " A{inner:.3} {inner:.3} 0 0 0 {x:.3} {y:.3}");
        } else {
            let _ = write!(self.xml, " L{cx:.3} {cy:.3}");
        }
        let _ = write!(self.xml, r#" Z" fill="{}"/>"#, Rgb(color));
    }
}

struct Rgb(Color);

impl Display for Rgb {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let byte = |channel: f32| (channel * 255.0).round() as u8;
        write!(
            f,
            "#{:02x}{:02x}{:02x}",
            byte(self.0.r),
            byte(self.0.g),
            byte(self.0.b)
        )
    }
}

struct Xml<'a>(&'a str);

impl Display for Xml<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        for ch in self.0.chars() {
            f.write_str(match ch {
                '&' => "&amp;",
                '<' => "&lt;",
                '>' => "&gt;",
                '"' => "&quot;",
                '\'' => "&apos;",
                '\t'
                | '\n'
                | '\r'
                | '\u{20}'..='\u{d7ff}'
                | '\u{e000}'..='\u{fffd}'
                | '\u{10000}'..='\u{10ffff}' => {
                    f.write_char(ch)?;
                    continue;
                }
                _ => "�",
            })?;
        }
        Ok(())
    }
}

fn font_stack(selected: &str) -> String {
    let mut families = Vec::new();
    for family in selected.split(',').take(8) {
        let family = family.trim().trim_matches(['\'', '"']);
        if !family.is_empty()
            && family
                .chars()
                .all(|c| c.is_alphanumeric() || matches!(c, ' ' | '-' | '_'))
        {
            families.push(format!("'{family}'"));
        }
    }
    families.push(
        "'Microsoft YaHei UI', 'Microsoft YaHei', 'Noto Sans CJK SC', 'PingFang SC', sans-serif"
            .into(),
    );
    families.join(", ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn export(data: Value) -> String {
        String::from_utf8(
            super::super::svg(&data.to_string(), false, "Microsoft YaHei UI").unwrap(),
        )
        .unwrap()
    }

    #[test]
    fn stable_templates_and_every_chart_kind_generate_vector_geometry() {
        let templates: Vec<Value> = serde_json::from_str(include_str!(
            "../../../../../../src/features/infographic/infographicTemplates.json"
        ))
        .unwrap();
        assert_eq!(templates.len(), 7);
        for template in templates {
            let source = template["code"].as_str().unwrap();
            let data = Infographic::parse(source).unwrap();
            let svg =
                String::from_utf8(generate(&data, false, "Microsoft YaHei").unwrap()).unwrap();
            let document = roxmltree::Document::parse(&svg).unwrap();
            assert!(
                document
                    .descendants()
                    .any(|node| node.has_tag_name("text") && node.text() == Some(data.title()))
            );
            assert!(
                document
                    .descendants()
                    .filter(|node| node.has_tag_name("rect"))
                    .count()
                    > 1
            );
        }
        let list =
            export(json!({"kind": "qingdan", "items": [{"title":"待办清单", "status":"done"}]}));
        assert!(list.contains("待办清单") && list.contains("已完成"));
        for flavor in ["bar", "line", "radar", "pie", "donut"] {
            let source = export(json!({"type":"chart", "chart": {
                "chartType":flavor, "categories":["第二季", "第三季", "第四季"],
                "series":[{"name":"销售额", "data":[10,0,0], "color":"emerald"}]
            }}));
            assert!(source.contains("销售额") && source.contains("第四季"));
            assert_eq!(
                source.contains("<path d="),
                matches!(flavor, "pie" | "donut")
            );
            assert!(!source.contains("<image"));
            let raster = noteboard_render::rasterize_svg_at_scale(source, 1.0).unwrap();
            assert!(raster.width > 0 && raster.height > 0 && raster.rgba.iter().any(|&n| n > 0));
        }
    }

    #[test]
    fn full_export_includes_items_beyond_page_and_series_limits() {
        let features: Vec<_> = (0..53).map(|i| json!({"name":format!("权限-{i}"), "included":true, "note":format!("附注-{i}")})).collect();
        let groups: Vec<_> = (0..26).map(|i| json!({"name":format!("方案-{i}"), "features": if i == 25 { features.clone() } else { vec![] }})).collect();
        let comparison = export(json!({"type":"comparison", "groups":groups}));
        assert!(
            comparison.contains("方案-25")
                && comparison.contains("权限-52")
                && comparison.contains("附注-52")
        );

        let points: Vec<_> = (0..52)
            .map(|i| json!({"name":format!("样本-{i}"), "x":i, "y":80}))
            .collect();
        let quadrant = export(json!({"type":"quadrant", "points":points, "quadrantYLabel":"价值"}));
        assert!(quadrant.contains("样本-51") && quadrant.contains("价值"));

        let data: Vec<_> = (0..53).collect();
        let series: Vec<_> = (0..11)
            .map(|i| json!({"name":format!("系列-{i}"), "data":data}))
            .collect();
        let categories: Vec<_> = (0..53).map(|i| format!("分类-{i}")).collect();
        let chart =
            export(json!({"type":"chart", "chart":{"categories":categories, "series":series}}));
        assert!(chart.contains("系列-10") && chart.contains("分类-52"));
        let document = roxmltree::Document::parse(&chart).unwrap();
        let height: f32 = document
            .root_element()
            .attribute("height")
            .unwrap()
            .parse()
            .unwrap();
        let raster = noteboard_render::rasterize_svg_at_scale(chart, 1.0).unwrap();
        assert!(height > 4096.0);
        assert!(raster.height <= 4096);
        assert_eq!(
            raster.width,
            (WIDTH * raster.height as f32 / height).ceil() as u32
        );
    }

    #[test]
    fn author_text_is_literal_unicode_and_cannot_create_svg_elements() {
        let title = "中文 <script>alert('x')</script> & \"标题\"";
        let source = json!({"type":"metric-cards", "title":title,
            "items":[{"label":"<& 是中文", "value":3, "description":"文字\u{0003}末尾"}]});
        let svg = String::from_utf8(
            super::super::svg(&source.to_string(), true, "思源黑体, Bad\" onload=\"evil()")
                .unwrap(),
        )
        .unwrap();
        let document = roxmltree::Document::parse(&svg).unwrap();
        assert!(
            document
                .descendants()
                .any(|node| node.has_tag_name("title") && node.text() == Some(title))
        );
        assert!(
            document
                .descendants()
                .any(|node| node.has_tag_name("text") && node.text() == Some("文字�末尾"))
        );
        assert!(!svg.contains("<script") && !svg.contains("onload="));
        assert!(svg.contains("思源黑体") && svg.contains("Microsoft YaHei UI"));
    }
}
