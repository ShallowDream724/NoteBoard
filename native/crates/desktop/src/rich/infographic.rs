use super::{paginated, parse_color};
use crate::palette::Palette;
use cpui::{Color, Font, Painter, Rect, Sizing, Ui};
use serde_json::Value;
use std::{
    f32::consts::{FRAC_PI_2, TAU},
    fmt::Display,
    hash::{DefaultHasher, Hash, Hasher},
    sync::Arc,
};

#[path = "infographic/svg.rs"]
mod vector;

const PAGE: usize = 24;
const SERIES_PAGE: usize = 8;

#[derive(Clone, Copy)]
enum Template {
    Metrics,
    Sequence(Sequence),
    Funnel,
    Comparison,
    Quadrant,
    Chart,
}

struct Infographic {
    data: Value,
    template: Template,
}

impl Infographic {
    fn parse(source: &str) -> Result<Self, String> {
        if source.len() > 192 * 1024 {
            return Err("信息图源码超过预览大小限制".into());
        }
        let data: Value = serde_yaml::from_str(source).map_err(|error| error.to_string())?;
        if !data.is_object() {
            return Err("信息图需要一个 JSON 对象或 YAML 映射".into());
        }
        let raw = string(&data, &["type", "kind"]).to_ascii_lowercase();
        let matches = |words: &[&str]| words.iter().any(|word| raw.contains(word));
        let template = if matches(&["chart", "bar", "pie", "tubiao"]) {
            Template::Chart
        } else if matches(&["quad", "matrix", "xiangxian"]) {
            Template::Quadrant
        } else if raw == "vs" || matches(&["comp", "duibi"]) {
            Template::Comparison
        } else if matches(&["funnel", "loudou"]) {
            Template::Funnel
        } else if matches(&["time", "lichengbei"]) {
            Template::Sequence(Sequence::Timeline)
        } else if matches(&["proc", "step", "liucheng"]) {
            Template::Sequence(Sequence::Process)
        } else if matches(&["list", "qingdan"]) {
            Template::Sequence(Sequence::List)
        } else {
            Template::Metrics
        };
        Ok(Self { data, template })
    }

    fn title(&self) -> &str {
        string(&self.data, &["title"])
    }

    fn subtitle(&self) -> &str {
        string(&self.data, &["subtitle"])
    }

    fn items(&self) -> &[Value] {
        self.data["data"]
            .as_array()
            .or_else(|| self.data["items"].as_array())
            .map_or(&[], Vec::as_slice)
    }

    fn columns(&self) -> usize {
        self.data["columns"].as_u64().unwrap_or(3).clamp(1, 6) as usize
    }
}

pub(super) fn svg(source: &str, dark: bool, font_family: &str) -> Result<Vec<u8>, String> {
    vector::generate(&Infographic::parse(source)?, dark, font_family)
}

pub(super) fn show(ui: &mut Ui<'_>, source: &str, palette: Palette) {
    let mut key = DefaultHasher::new();
    source.hash(&mut key);
    let parsed = ui.local(("infographic", key.finish()), || {
        Arc::new(Infographic::parse(source))
    });
    let model = match parsed.as_ref() {
        Ok(model) => model,
        Err(error) => {
            super::placeholder(ui, "信息图", error, palette);
            return;
        }
    };
    ui.column()
        .w_fill()
        .gap(12)
        .p(14)
        .bg(palette.bar)
        .border(1, palette.border)
        .rounded(8)
        .children(|ui| {
            let title = model.title();
            let subtitle = model.subtitle();
            if !title.is_empty() {
                ui.text(title)
                    .text_size(20)
                    .font_bold()
                    .text_color(palette.ink)
                    .selectable();
            }
            if !subtitle.is_empty() {
                ui.text(subtitle)
                    .text_size(13)
                    .text_color(palette.muted)
                    .selectable();
            }
            let items = model.items();
            match model.template {
                Template::Chart => chart(ui, &model.data["chart"], palette),
                Template::Quadrant => quadrant(ui, &model.data, palette),
                Template::Comparison => comparison(ui, array(&model.data, "groups"), palette),
                Template::Funnel => funnel(ui, items, palette),
                Template::Sequence(mode) => sequence(ui, items, mode, palette),
                Template::Metrics => metrics(ui, items, model.columns(), palette),
            }
        });
}

fn metrics(ui: &mut Ui<'_>, items: &[Value], columns: usize, palette: Palette) {
    if items.is_empty() {
        empty(ui, palette);
        return;
    }
    let available = ui.available_width();
    let columns = (columns as u32).min((available / 154.0).floor().max(1.0) as u32);
    let page = paginated(ui, "metrics", items.len(), PAGE, "项", palette);
    ui.grid_cols(columns).w_fill().gap(9).children(|ui| {
        for item in window(items, page) {
            let accent = accent(item, palette);
            ui.column()
                .p(9)
                .gap(5)
                .bg(palette.paper)
                .border(1, palette.border)
                .rounded(6)
                .children(|ui| {
                    ui.text(string(item, &["label", "title", "name"]))
                        .text_size(13)
                        .text_color(palette.muted);
                    ui.text(value(item, "value"))
                        .text_size(25)
                        .font_bold()
                        .text_color(accent);
                    let change = string(item, &["change", "tag"]);
                    if !change.is_empty() {
                        ui.text(change).text_size(12).text_color(accent);
                    }
                    note(ui, item, palette);
                });
        }
    });
}

#[derive(Clone, Copy)]
enum Sequence {
    Timeline,
    Process,
    List,
}

impl Sequence {
    fn label(self, item: &Value, index: usize) -> String {
        match self {
            Self::Timeline => string(item, &["label", "tag"]).to_owned(),
            Self::Process => format!("{:02}", index + 1),
            Self::List => "•".to_owned(),
        }
    }

    fn badge_width(self) -> f32 {
        if matches!(self, Self::Timeline) {
            94.0
        } else {
            30.0
        }
    }
}

fn sequence(ui: &mut Ui<'_>, items: &[Value], mode: Sequence, palette: Palette) {
    if items.is_empty() {
        empty(ui, palette);
        return;
    }
    let page = paginated(ui, "sequence", items.len(), PAGE, "项", palette);
    ui.column().w_fill().gap(7).children(|ui| {
        for (index, item) in window(items, page).iter().enumerate() {
            let color = accent(item, palette);
            ui.row().w_fill().gap(9).items_start().children(|ui| {
                ui.column()
                    .w(mode.badge_width())
                    .p(4)
                    .bg(color.alpha(0.10))
                    .rounded(5)
                    .items_center()
                    .children(|ui| {
                        ui.text(mode.label(item, page * PAGE + index))
                            .text_color(color)
                            .font_semibold()
                            .text_size(13);
                    });
                ui.column()
                    .w_fill()
                    .gap(3)
                    .p(7)
                    .bg(palette.paper)
                    .border(1, palette.border)
                    .rounded(5)
                    .children(|ui| {
                        ui.text(string(item, &["title", "name", "label"]))
                            .font_semibold()
                            .text_color(palette.ink);
                        note(ui, item, palette);
                        let status = status(item);
                        if !status.is_empty() {
                            ui.text(status).text_size(11).text_color(color);
                        }
                    });
            });
        }
    });
}

fn funnel(ui: &mut Ui<'_>, items: &[Value], palette: Palette) {
    if items.is_empty() {
        empty(ui, palette);
        return;
    }
    let max = funnel_max(items);
    let width = ui.available_width().max(1.0);
    let page = paginated(ui, "funnel", items.len(), PAGE, "项", palette);
    ui.column().w_fill().items_center().gap(5).children(|ui| {
        for item in window(items, page) {
            let fraction = funnel_fraction(item, max);
            let color = accent(item, palette);
            ui.column()
                .w(width * fraction)
                .min_h(33)
                .p(5)
                .justify_center()
                .items_center()
                .bg(color.alpha(0.23))
                .border(1, color.alpha(0.65))
                .rounded(5)
                .children(|ui| {
                    ui.text(funnel_label(item))
                        .text_size(13)
                        .text_color(palette.ink)
                        .text_align(cpui::Align::Center);
                });
        }
    });
}

fn funnel_max(items: &[Value]) -> f32 {
    items
        .iter()
        .map(|item| numeric(&item["value"]).abs())
        .fold(1.0, f32::max)
}

fn funnel_fraction(item: &Value, max: f32) -> f32 {
    (numeric(&item["value"]).abs() / max).max(0.32)
}

fn funnel_label(item: &Value) -> String {
    format!(
        "{}  {}  {}",
        string(item, &["label", "title", "name"]),
        value(item, "value"),
        string(item, &["change"])
    )
}

fn status(item: &Value) -> &str {
    match string(item, &["status"]) {
        "done" => "已完成",
        "active" => "进行中",
        "pending" => "待处理",
        "blocked" => "受阻",
        value => value,
    }
}

fn feature_label(feature: &Value) -> String {
    let mark = match feature["included"].as_bool() {
        Some(true) => "✓ ",
        Some(false) => "– ",
        None => "",
    };
    format!("{mark}{}", string(feature, &["name"]))
}

fn comparison(ui: &mut Ui<'_>, groups: &[Value], palette: Palette) {
    if groups.is_empty() {
        empty(ui, palette);
        return;
    }
    let columns = (ui.available_width() / 180.0).floor().clamp(1.0, 4.0) as u32;
    let page = paginated(ui, "comparison", groups.len(), PAGE, "组", palette);
    ui.grid_cols(columns).w_fill().gap(7).children(|ui| {
        for group in window(groups, page) {
            let color = accent(group, palette);
            let border = if group["highlight"].as_bool() == Some(true) {
                color
            } else {
                palette.border
            };
            ui.column()
                .p(8)
                .gap(7)
                .bg(palette.paper)
                .border(1, border)
                .rounded(6)
                .children(|ui| {
                    ui.text(string(group, &["name"]))
                        .font_bold()
                        .text_color(color);
                    let badge = string(group, &["badge"]);
                    if !badge.is_empty() {
                        ui.text(badge).text_color(color).text_size(11);
                    }
                    let features = array(group, "features");
                    let feature_page =
                        paginated(ui, "features", features.len(), PAGE, "项", palette);
                    for feature in window(features, feature_page) {
                        ui.text(feature_label(feature))
                            .font_semibold()
                            .text_color(palette.ink)
                            .text_size(13);
                        let value = value(feature, "value");
                        if !value.is_empty() {
                            ui.text(value).text_color(palette.muted).text_size(12);
                        }
                        note(ui, feature, palette);
                    }
                });
        }
    });
}

fn quadrant(ui: &mut Ui<'_>, data: &Value, palette: Palette) {
    let points = array(data, "points");
    let page = paginated(ui, "quadrant", points.len(), PAGE, "点", palette);
    let shown = window(points, page);
    ui.canvas(Sizing::FILL, 260)
        .paint(|p| draw_quadrant(p, data, shown, page * PAGE, palette));
    let axis_y = string(data, &["quadrantYLabel"]);
    if !axis_y.is_empty() {
        ui.text(axis_y).text_size(12).text_color(palette.muted);
    }
    for (i, point) in shown.iter().enumerate() {
        ui.text(quadrant_label(point, page * PAGE + i))
            .text_size(12)
            .text_color(palette.ink);
    }
}

const QUADRANTS: [&str; 4] = ["q2", "q1", "q3", "q4"];

fn draw_quadrant(
    p: &mut impl Plot,
    data: &Value,
    points: &[Value],
    offset: usize,
    palette: Palette,
) {
    let (width, height) = p.size();
    let (left, top) = (10.0, 8.0);
    let (w, h) = ((width - 20.0).max(1.0), height - 28.0);
    let (middle_x, middle_y) = (left + w / 2.0, top + h / 2.0);
    for (i, quadrant) in QUADRANTS.into_iter().enumerate() {
        let x = left + if i % 2 == 1 { w / 2.0 } else { 0.0 };
        let y = top + if i >= 2 { h / 2.0 } else { 0.0 };
        let tint = [0x5086c9, 0x42a68a, 0xe0a54e, 0x8e81c6][i];
        p.rect(
            Rect::new(x, y, w / 2.0, h / 2.0),
            Color::hex(tint).alpha(0.16),
        );
        p.text(
            11.0,
            (x + 5.0, y + 4.0),
            short_label(string(&data["quadrants"][quadrant], &["title"]), 21),
            palette.muted,
        );
    }
    p.line((left, middle_y), (left + w, middle_y), 1.0, palette.border);
    p.line((middle_x, top), (middle_x, top + h), 1.0, palette.border);
    for (i, point) in points.iter().enumerate() {
        let (x, y) = if point.get("x").is_some() || point.get("y").is_some() {
            (
                numeric(&point["x"]).clamp(0.0, 100.0),
                numeric(&point["y"]).clamp(0.0, 100.0),
            )
        } else {
            match point["quadrant"].as_u64().unwrap_or(1) {
                2 => (25.0, 75.0),
                3 => (25.0, 25.0),
                4 => (75.0, 25.0),
                _ => (75.0, 75.0),
            }
        };
        let (x, y) = (left + x * w / 100.0, top + (100.0 - y) * h / 100.0);
        p.rounded(
            Rect::new(x - 3.5, y - 3.5, 7.0, 7.0),
            3.5,
            accent(point, palette),
        );
        p.text(
            11.0,
            ((x + 5.0).min(width - 24.0), y - 7.0),
            offset + i + 1,
            palette.ink,
        );
    }
    p.text(
        11.0,
        (left, top + h + 4.0),
        short_label(string(data, &["quadrantXLabel"]), 78),
        palette.muted,
    );
}

fn quadrant_label(point: &Value, index: usize) -> String {
    let desc = description(point);
    let label = string(point, &["name", "title"]);
    format!("{}. {label}  {desc}", index + 1)
}

fn chart(ui: &mut Ui<'_>, chart: &Value, palette: Palette) {
    let chart = Chart::new(chart);
    if chart.empty() {
        empty(ui, palette);
        return;
    }
    let page = paginated(ui, "chart-categories", chart.count, PAGE, "项", palette);
    let offset = page * PAGE;
    let count = (chart.count - offset).min(PAGE);
    let series_page = paginated(
        ui,
        "chart-series",
        chart.series.len(),
        chart.series_per_page(),
        "系列",
        palette,
    );
    let series_start = series_page * chart.series_per_page();
    let series = chart.selection(offset, count, series_start);
    ui.canvas(Sizing::FILL, 255)
        .paint(|p| chart.draw(p, &series, offset, count, palette));
    let legend = ui.row().w_fill().flex_wrap().gap(8);
    legend.children(|ui| {
        if chart.circular() {
            for (i, number) in series[0].1.iter().enumerate() {
                let label = chart.category(offset + i);
                ui.text(format!("● {label} {number}"))
                    .text_size(12)
                    .text_color(series_color(None, offset + i, palette));
            }
        } else {
            for (i, (set, _)) in series.iter().enumerate() {
                ui.text(format!("● {}", string(set, &["name"])))
                    .text_size(12)
                    .text_color(series_color(Some(set), i, palette));
            }
        }
    });
    if !chart.circular() {
        for i in 0..count {
            ui.text(chart.detail_line(&series, offset + i, i))
                .text_size(12)
                .text_color(palette.muted);
        }
    }
}

type Series<'a> = [(&'a Value, Vec<f32>)];

struct Chart<'a> {
    categories: &'a [Value],
    series: &'a [Value],
    flavor: &'a str,
    count: usize,
}

impl<'a> Chart<'a> {
    fn new(node: &'a Value) -> Self {
        let categories = array(node, "categories");
        let series = array(node, "series");
        let flavor = string(node, &["chartType"]);
        let count = series
            .iter()
            .map(|set| array(set, "data").len())
            .fold(categories.len(), usize::max);
        Self {
            categories,
            series,
            flavor,
            count,
        }
    }

    fn empty(&self) -> bool {
        self.count == 0 || self.series.is_empty()
    }

    fn circular(&self) -> bool {
        matches!(self.flavor, "pie" | "donut")
    }

    fn series_per_page(&self) -> usize {
        if self.circular() { 1 } else { SERIES_PAGE }
    }

    fn selection(&self, offset: usize, count: usize, start: usize) -> Vec<(&'a Value, Vec<f32>)> {
        self.series
            .iter()
            .skip(start)
            .take(self.series_per_page())
            .map(|set| {
                (
                    set,
                    array(set, "data")
                        .iter()
                        .skip(offset)
                        .take(count)
                        .map(numeric)
                        .collect(),
                )
            })
            .collect()
    }

    fn category(&self, index: usize) -> String {
        self.categories
            .get(index)
            .and_then(Value::as_str)
            .map(str::to_owned)
            .unwrap_or_else(|| (index + 1).to_string())
    }

    fn detail_line(&self, series: &Series<'_>, category: usize, index: usize) -> String {
        let label = self.category(category);
        let values = series
            .iter()
            .map(|(_, values)| {
                values
                    .get(index)
                    .map(f32::to_string)
                    .unwrap_or_else(|| "—".into())
            })
            .collect::<Vec<_>>()
            .join("  ·  ");
        format!("{}. {label}   {values}", category + 1)
    }

    fn draw(
        &self,
        p: &mut impl Plot,
        series: &Series<'_>,
        offset: usize,
        count: usize,
        palette: Palette,
    ) {
        match self.flavor {
            "pie" | "donut" => pie(p, &series[0].1, offset, self.flavor == "donut", palette),
            "radar" => radar(p, series, count, palette),
            _ => cartesian(p, series, count, self.flavor == "line", palette),
        }
    }
}

// A small drawing interface keeps chart coordinates identical in the native
// canvas and vector export. The two backends differ only in primitive output.
trait Plot {
    fn size(&self) -> (f32, f32);
    fn rect(&mut self, rect: Rect, color: Color);
    fn rounded(&mut self, rect: Rect, radius: f32, color: Color);
    fn line(&mut self, from: (f32, f32), to: (f32, f32), width: f32, color: Color);
    fn text(&mut self, size: f32, at: (f32, f32), text: impl Display, color: Color);
    fn sector(&mut self, center: (f32, f32), radii: (f32, f32), angles: (f32, f32), color: Color);
}

impl Plot for Painter<'_> {
    fn size(&self) -> (f32, f32) {
        Painter::size(self)
    }
    fn rect(&mut self, rect: Rect, color: Color) {
        Painter::rect(self, rect, color);
    }
    fn rounded(&mut self, rect: Rect, radius: f32, color: Color) {
        Painter::rounded(self, rect, radius, color);
    }
    fn line(&mut self, from: (f32, f32), to: (f32, f32), width: f32, color: Color) {
        Painter::line(self, from, to, width, color);
    }
    fn text(&mut self, size: f32, at: (f32, f32), text: impl Display, color: Color) {
        Painter::text(self, Font::ui(size), at, text, color);
    }
    fn sector(
        &mut self,
        center: (f32, f32),
        (inner, outer): (f32, f32),
        (start, end): (f32, f32),
        color: Color,
    ) {
        let length = end - start;
        let rays = (length / TAU * 360.0).ceil().max(1.0) as usize;
        for ray in 0..rays {
            let angle = start + (ray as f32 + 0.5) / rays as f32 * length;
            let (sin, cos) = angle.sin_cos();
            let point = |radius: f32| (center.0 + cos * radius, center.1 + sin * radius);
            Painter::line(self, point(inner), point(outer), 2.5, color);
        }
    }
}

fn cartesian(
    p: &mut impl Plot,
    series: &Series<'_>,
    categories: usize,
    line: bool,
    palette: Palette,
) {
    let (width, height) = p.size();
    let (left, top) = (48.0, 10.0);
    let (w, h) = ((width - left - 9.0).max(1.0), height - 28.0);
    let (lo, hi) = bounds(series);
    let y = |value: f64| top + ((hi - value) / (hi - lo)) as f32 * h;
    for i in 0..=4 {
        let value = lo + (hi - lo) * f64::from(i) / 4.0;
        let y = y(value);
        p.line((left, y), (left + w, y), 1.0, palette.border);
        let label = if value.abs() >= 10_000.0 {
            format!("{value:.1e}")
        } else {
            format!("{value:.1}")
        };
        p.text(10.0, (2.0, y - 7.0), label, palette.muted);
    }
    let step = w / categories as f32;
    for (j, (set, values)) in series.iter().enumerate() {
        let c = series_color(Some(set), j, palette);
        let bar = step * 0.75 / series.len() as f32;
        let mut previous = None;
        for (i, value) in values.iter().enumerate() {
            let center = left + step * (i as f32 + 0.5);
            let point_y = y(f64::from(*value));
            if line {
                let at = (center, point_y);
                if let Some(previous) = previous {
                    p.line(previous, at, 2.0, c);
                }
                p.rounded(Rect::new(center - 3.0, point_y - 3.0, 6.0, 6.0), 3.0, c);
                previous = Some(at);
            } else {
                let zero = y(0.0);
                p.rect(
                    Rect::new(
                        center - step * 0.375 + j as f32 * bar,
                        point_y.min(zero),
                        bar.max(1.0),
                        (point_y - zero).abs(),
                    ),
                    c,
                );
            }
        }
    }
    for i in 0..categories {
        if categories > 12 && i % 2 == 1 {
            continue;
        }
        let x = left + (i as f32 + 0.5) * step;
        p.text(10.0, (x - 3.0, height - 14.0), i + 1, palette.muted);
    }
}

fn pie(p: &mut impl Plot, series: &[f32], offset: usize, donut: bool, palette: Palette) {
    let (w, h) = p.size();
    let center = (w / 2.0, h / 2.0);
    let r = w.min(h) * 0.45;
    let total = series
        .iter()
        .map(|value| f64::from(value.max(0.0)))
        .sum::<f64>();
    if total <= 0.0 {
        return;
    }
    let mut at = 0.0;
    for (i, value) in series.iter().enumerate() {
        let length = f64::from(*value) / total;
        if length <= 0.0 {
            continue;
        }
        let end = at + length;
        let angle = |fraction: f64| fraction as f32 * TAU - FRAC_PI_2;
        p.sector(
            center,
            (if donut { r * 0.53 } else { 0.0 }, r),
            (angle(at), angle(end)),
            series_color(None, offset + i, palette),
        );
        at = end;
    }
}

fn radar(p: &mut impl Plot, series: &Series<'_>, categories: usize, palette: Palette) {
    let (w, h) = p.size();
    let center = (w / 2.0, h / 2.0);
    let r = w.min(h) * 0.43;
    let (lo, hi) = bounds(series);
    let at = |i: usize, scale: f32| {
        let angle = i as f32 / categories as f32 * TAU - FRAC_PI_2;
        (
            center.0 + angle.cos() * r * scale,
            center.1 + angle.sin() * r * scale,
        )
    };
    for i in 0..categories {
        p.line(center, at(i, 1.0), 1.0, palette.border);
        for ring in 1..=4 {
            let fraction = ring as f32 / 4.0;
            p.line(
                at(i, fraction),
                at((i + 1) % categories, fraction),
                1.0,
                palette.border,
            );
        }
    }
    for (j, (set, values)) in series.iter().enumerate() {
        let color = series_color(Some(set), j, palette);
        for i in 0..categories {
            let next = (i + 1) % categories;
            let node = |i| {
                at(
                    i,
                    ((f64::from(values.get(i).copied().unwrap_or(0.0)) - lo) / (hi - lo)) as f32,
                )
            };
            p.line(node(i), node(next), 2.0, color);
            let (x, y) = node(i);
            p.rounded(Rect::new(x - 2.5, y - 2.5, 5.0, 5.0), 2.5, color);
        }
    }
}

fn bounds(series: &Series<'_>) -> (f64, f64) {
    let values = series
        .iter()
        .flat_map(|(_, set)| set.iter().copied().map(f64::from));
    let (lo, hi) = values.fold((0.0_f64, 0.0_f64), |(lo, hi), value| {
        (lo.min(value), hi.max(value))
    });
    (lo, if lo == hi { 1.0 } else { hi })
}

fn empty(ui: &mut Ui<'_>, palette: Palette) {
    ui.text("暂无信息图数据")
        .text_color(palette.muted)
        .text_size(13);
}
fn window(values: &[Value], page: usize) -> &[Value] {
    let start = (page * PAGE).min(values.len());
    &values[start..(start + PAGE).min(values.len())]
}
fn string<'a>(node: &'a Value, keys: &[&str]) -> &'a str {
    keys.iter()
        .find_map(|key| node[*key].as_str())
        .unwrap_or_default()
}
fn array<'a>(node: &'a Value, key: &str) -> &'a [Value] {
    node[key].as_array().map_or(&[], Vec::as_slice)
}
fn value(node: &Value, key: &str) -> String {
    match &node[key] {
        Value::String(value) => value.clone(),
        Value::Bool(value) => if *value { "是" } else { "否" }.into(),
        Value::Number(value) => value.to_string(),
        _ => String::new(),
    }
}
fn numeric(input: &Value) -> f32 {
    input
        .as_f64()
        .map(|number| number as f32)
        .or_else(|| {
            input
                .as_str()?
                .replace(',', "")
                .trim_end_matches('%')
                .parse()
                .ok()
        })
        .filter(|number: &f32| number.is_finite())
        .unwrap_or_default()
}
fn note(ui: &mut Ui<'_>, item: &Value, palette: Palette) {
    let text = description(item);
    if !text.is_empty() {
        ui.text(text)
            .text_size(12)
            .text_color(palette.muted)
            .selectable();
    }
}

fn description(item: &Value) -> &str {
    string(item, &["desc", "description", "note"])
}
fn short_label(text: &str, limit: usize) -> String {
    text.chars().take(limit).collect()
}
fn accent(item: &Value, palette: Palette) -> Color {
    configured_color(item).unwrap_or(palette.accent)
}
fn series_color(item: Option<&Value>, index: usize, palette: Palette) -> Color {
    let defaults = [
        palette.accent,
        Color::hex(0x35a780),
        Color::hex(0x9281d1),
        Color::hex(0xc48048),
        Color::hex(0x458cb6),
        Color::hex(0xc16880),
    ];
    item.and_then(configured_color)
        .unwrap_or(defaults[index % defaults.len()])
}
fn configured_color(item: &Value) -> Option<Color> {
    let name = string(item, &["color"]);
    let rgb = match name {
        "blue" => 0x4c86cc,
        "green" | "emerald" => 0x2b9d75,
        "purple" | "violet" => 0x8c70c3,
        "amber" | "orange" => 0xc78433,
        "red" | "rose" => 0xc86063,
        "cyan" | "teal" => 0x339dab,
        "indigo" => 0x666cc0,
        "pink" => 0xc56fa5,
        "gray" | "slate" => 0x7d8796,
        _ => return parse_color(name),
    };
    Some(Color::hex(rgb))
}
