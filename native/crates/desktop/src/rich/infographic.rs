use super::{paginated, parse_color};
use crate::palette::Palette;
use cpui::{Color, Font, Painter, Rect, Sizing, Ui};
use serde_json::Value;
use std::{
    f32::consts::{FRAC_PI_2, TAU},
    hash::{DefaultHasher, Hash, Hasher},
    sync::Arc,
};

const PAGE: usize = 24;

pub(super) fn show(ui: &mut Ui<'_>, source: &str, palette: Palette) {
    let mut key = DefaultHasher::new();
    source.hash(&mut key);
    let parsed = ui.local(("infographic", key.finish()), || {
        Arc::new(if source.len() > 192 * 1024 {
            Err("信息图源码超过预览大小限制".to_owned())
        } else {
            serde_yaml::from_str::<Value>(source).map_err(|error| error.to_string())
        })
    });
    let data = match parsed.as_ref() {
        Ok(value) if value.is_object() => value,
        Ok(_) => {
            super::placeholder(
                ui,
                "信息图",
                "信息图需要一个 JSON 对象或 YAML 映射",
                palette,
            );
            return;
        }
        Err(error) => {
            super::placeholder(ui, "信息图", error, palette);
            return;
        }
    };
    let flavor = string(data, &["type", "kind"]).to_ascii_lowercase();
    ui.column()
        .w_fill()
        .gap(12)
        .p(14)
        .bg(palette.bar)
        .border(1, palette.border)
        .rounded(8)
        .children(|ui| {
            let title = string(data, &["title"]);
            let subtitle = string(data, &["subtitle"]);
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
            let items = data["data"]
                .as_array()
                .or_else(|| data["items"].as_array())
                .map_or(&[][..], Vec::as_slice);
            if flavor.contains("chart")
                || flavor.contains("bar")
                || flavor.contains("pie")
                || flavor.contains("tubiao")
            {
                chart(ui, &data["chart"], palette);
            } else if flavor.contains("quad")
                || flavor.contains("matrix")
                || flavor.contains("xiangxian")
            {
                quadrant(ui, data, palette);
            } else if flavor.contains("comp") || flavor == "vs" || flavor.contains("duibi") {
                comparison(ui, array(data, "groups"), palette);
            } else if flavor.contains("funnel") || flavor.contains("loudou") {
                funnel(ui, items, palette);
            } else if flavor.contains("time") || flavor.contains("lichengbei") {
                sequence(ui, items, Sequence::Timeline, palette);
            } else if flavor.contains("proc")
                || flavor.contains("step")
                || flavor.contains("liucheng")
            {
                sequence(ui, items, Sequence::Process, palette);
            } else if flavor.contains("list") || flavor.contains("qingdan") {
                sequence(ui, items, Sequence::List, palette);
            } else {
                metrics(ui, items, data["columns"].as_u64().unwrap_or(3), palette);
            }
        });
}

fn metrics(ui: &mut Ui<'_>, items: &[Value], columns: u64, palette: Palette) {
    if items.is_empty() {
        empty(ui, palette);
        return;
    }
    let available = ui.available_width();
    let columns = (columns.clamp(1, 6) as u32).min((available / 154.0).floor().max(1.0) as u32);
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
                let label = match mode {
                    Sequence::Timeline => string(item, &["label", "tag"]).to_owned(),
                    Sequence::Process => format!("{:02}", page * PAGE + index + 1),
                    Sequence::List => "•".to_owned(),
                };
                ui.column()
                    .w(if matches!(mode, Sequence::Timeline) {
                        94.0
                    } else {
                        30.0
                    })
                    .p(4)
                    .bg(color.alpha(0.10))
                    .rounded(5)
                    .items_center()
                    .children(|ui| {
                        ui.text(label)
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
                        let status = string(item, &["status"]);
                        let status = match status {
                            "done" => "已完成",
                            "active" => "进行中",
                            "pending" => "待处理",
                            "blocked" => "受阻",
                            _ => status,
                        };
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
    let max = items
        .iter()
        .map(|item| numeric(&item["value"]).abs())
        .fold(0.0_f32, f32::max)
        .max(1.0);
    let width = ui.available_width().max(1.0);
    let page = paginated(ui, "funnel", items.len(), PAGE, "项", palette);
    ui.column().w_fill().items_center().gap(5).children(|ui| {
        for item in window(items, page) {
            let fraction = (numeric(&item["value"]).abs() / max).max(0.32);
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
                    ui.text(format!(
                        "{}  {}  {}",
                        string(item, &["label", "title", "name"]),
                        value(item, "value"),
                        string(item, &["change"])
                    ))
                    .text_size(13)
                    .text_color(palette.ink)
                    .text_align(cpui::Align::Center);
                });
        }
    });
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
                        let mark = match feature["included"].as_bool() {
                            Some(true) => "✓ ",
                            Some(false) => "– ",
                            None => "",
                        };
                        ui.text(format!("{mark}{}", string(feature, &["name"])))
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
    let quadrants = &data["quadrants"];
    let page = paginated(ui, "quadrant", points.len(), PAGE, "点", palette);
    let shown = window(points, page);
    ui.canvas(Sizing::FILL, 260).paint(|p| {
        let (width, height) = p.size();
        let (left, top) = (10.0, 8.0);
        let (w, h) = ((width - 20.0).max(1.0), height - 28.0);
        let (middle_x, middle_y) = (left + w / 2.0, top + h / 2.0);
        let font = Font::ui(11.0);
        for (i, quadrant) in ["q2", "q1", "q3", "q4"].into_iter().enumerate() {
            let x = left + if i % 2 == 1 { w / 2.0 } else { 0.0 };
            let y = top + if i >= 2 { h / 2.0 } else { 0.0 };
            let tint = [0x5086c9, 0x42a68a, 0xe0a54e, 0x8e81c6][i];
            p.rect(
                Rect::new(x, y, w / 2.0, h / 2.0),
                Color::hex(tint).alpha(0.16),
            );
            p.text(
                font,
                (x + 5.0, y + 4.0),
                short_label(string(&quadrants[quadrant], &["title"]), 21),
                palette.muted,
            );
        }
        p.line((left, middle_y), (left + w, middle_y), 1.0, palette.border);
        p.line((middle_x, top), (middle_x, top + h), 1.0, palette.border);
        for (i, point) in shown.iter().enumerate() {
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
            let point_center = (left + x * w / 100.0, top + (100.0 - y) * h / 100.0);
            let color = accent(point, palette);
            p.rounded(
                Rect::new(point_center.0 - 3.5, point_center.1 - 3.5, 7.0, 7.0),
                3.5,
                color,
            );
            let label = format!("{}", page * PAGE + i + 1);
            p.text(
                font,
                (point_center.0 + 5.0, point_center.1 - 7.0),
                &label,
                palette.ink,
            );
        }
        p.text(
            font,
            (left, top + h + 4.0),
            string(data, &["quadrantXLabel"]),
            palette.muted,
        );
    });
    let axis_y = string(data, &["quadrantYLabel"]);
    if !axis_y.is_empty() {
        ui.text(axis_y).text_size(12).text_color(palette.muted);
    }
    for (i, point) in shown.iter().enumerate() {
        let desc = string(point, &["desc", "description"]);
        let label = string(point, &["name", "title"]);
        ui.text(format!("{}. {label}  {desc}", page * PAGE + i + 1))
            .text_size(12)
            .text_color(palette.ink);
    }
}

fn chart(ui: &mut Ui<'_>, chart: &Value, palette: Palette) {
    let categories = array(chart, "categories");
    let series = array(chart, "series");
    let count = categories.len().max(
        series
            .iter()
            .map(|set| array(set, "data").len())
            .max()
            .unwrap_or(0),
    );
    if count == 0 || series.is_empty() {
        empty(ui, palette);
        return;
    }
    let page = paginated(ui, "chart-categories", count, PAGE, "项", palette);
    let offset = page * PAGE;
    let count = (count - offset).min(PAGE);
    let flavor = string(chart, &["chartType"]);
    let series_page = if matches!(flavor, "pie" | "donut") {
        0
    } else {
        paginated(ui, "chart-series", series.len(), 8, "系列", palette)
    };
    let series: Vec<_> = series
        .iter()
        .skip(series_page * 8)
        .take(if matches!(flavor, "pie" | "donut") {
            1
        } else {
            8
        })
        .map(|set| {
            (
                set,
                array(set, "data")
                    .iter()
                    .skip(offset)
                    .take(count)
                    .map(numeric)
                    .collect::<Vec<_>>(),
            )
        })
        .collect();
    ui.canvas(Sizing::FILL, 255).paint(|p| match flavor {
        "pie" | "donut" => pie(p, &series[0].1, flavor == "donut", palette),
        "radar" => radar(p, &series, count, palette),
        _ => cartesian(p, &series, count, flavor == "line", palette),
    });
    let legend = ui.row().w_fill().flex_wrap().gap(8);
    legend.children(|ui| {
        if matches!(flavor, "pie" | "donut") {
            for (i, number) in series[0].1.iter().enumerate() {
                let label = categories
                    .get(offset + i)
                    .and_then(Value::as_str)
                    .unwrap_or_default();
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
    if !matches!(flavor, "pie" | "donut") {
        for i in 0..count {
            let label = categories
                .get(offset + i)
                .and_then(Value::as_str)
                .map(str::to_owned)
                .unwrap_or_else(|| (offset + i + 1).to_string());
            let values = series
                .iter()
                .map(|(_, values)| {
                    values
                        .get(i)
                        .map(f32::to_string)
                        .unwrap_or_else(|| "—".into())
                })
                .collect::<Vec<_>>()
                .join("  ·  ");
            ui.text(format!("{}. {label}   {values}", offset + i + 1))
                .text_size(12)
                .text_color(palette.muted);
        }
    }
}

type Series<'a> = [(&'a Value, Vec<f32>)];

fn cartesian(
    p: &mut Painter<'_>,
    series: &Series<'_>,
    categories: usize,
    line: bool,
    palette: Palette,
) {
    let (width, height) = p.size();
    let (left, top) = (48.0, 10.0);
    let (w, h) = ((width - left - 9.0).max(1.0), height - 28.0);
    let (lo, hi) = bounds(series);
    let y = |value: f32| top + (hi - value) / (hi - lo) * h;
    let font = Font::ui(10.0);
    for i in 0..=4 {
        let value = lo + (hi - lo) * i as f32 / 4.0;
        let y = y(value);
        p.line((left, y), (left + w, y), 1.0, palette.border);
        p.text(font, (2.0, y - 7.0), format!("{value:.1}"), palette.muted);
    }
    let step = w / categories as f32;
    for (j, (set, values)) in series.iter().enumerate() {
        let c = series_color(Some(set), j, palette);
        let bar = step * 0.75 / series.len() as f32;
        let mut previous = None;
        for (i, value) in values.iter().enumerate() {
            let center = left + step * (i as f32 + 0.5);
            let y = y(*value);
            if line {
                let at = (center, y);
                if let Some(previous) = previous {
                    p.line(previous, at, 2.0, c);
                }
                p.rounded(Rect::new(center - 3.0, y - 3.0, 6.0, 6.0), 3.0, c);
                previous = Some(at);
            } else {
                let zero = top + hi / (hi - lo) * h;
                p.rect(
                    Rect::new(
                        center - step * 0.375 + j as f32 * bar,
                        y.min(zero),
                        bar.max(1.0),
                        (y - zero).abs(),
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
        p.text(font, (x - 3.0, height - 14.0), i + 1, palette.muted);
    }
}

fn pie(p: &mut Painter<'_>, series: &[f32], donut: bool, palette: Palette) {
    let (w, h) = p.size();
    let center = (w / 2.0, h / 2.0);
    let r = w.min(h) * 0.45;
    let total = series.iter().map(|value| value.max(0.0)).sum::<f32>();
    if total <= 0.0 {
        return;
    }
    let mut at = 0.0;
    for (i, value) in series.iter().enumerate() {
        let length = *value / total;
        if length <= 0.0 {
            continue;
        }
        let end = at + length;
        let steps = (length * 360.0).ceil() as usize;
        let color = series_color(None, i, palette);
        for ray in 0..steps {
            let angle = (at + (ray as f32 + 0.5) / steps as f32 * length) * TAU - FRAC_PI_2;
            let point = |distance: f32| {
                (
                    center.0 + angle.cos() * distance,
                    center.1 + angle.sin() * distance,
                )
            };
            p.line(
                point(if donut { r * 0.53 } else { 0.0 }),
                point(r),
                2.5,
                color,
            );
        }
        at = end;
    }
}

fn radar(p: &mut Painter<'_>, series: &Series<'_>, categories: usize, palette: Palette) {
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
            let node = |i| at(i, (values.get(i).copied().unwrap_or(0.0) - lo) / (hi - lo));
            p.line(node(i), node(next), 2.0, color);
            let (x, y) = node(i);
            p.rounded(Rect::new(x - 2.5, y - 2.5, 5.0, 5.0), 2.5, color);
        }
    }
}

fn bounds(series: &Series<'_>) -> (f32, f32) {
    let values = series.iter().flat_map(|(_, set)| set.iter().copied());
    let (lo, hi) = values.fold((0.0_f32, 0.0_f32), |(lo, hi), value| {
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
    let text = string(item, &["desc", "description", "note"]);
    if !text.is_empty() {
        ui.text(text)
            .text_size(12)
            .text_color(palette.muted)
            .selectable();
    }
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
