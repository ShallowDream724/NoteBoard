//! Editable NB tables. Keep an ordinary Markdown grid whenever its cells fit
//! on a line. In the expanded form, a cell owns its blocks and styling, so
//! moving rows never requires renumbering references elsewhere in the source.
use super::Grid;
use crate::{
    attr, children,
    directives::{alignment, color},
    markdown::{node, project_native, text},
    ty,
};
use serde_json::{Value, json};
use std::{collections::HashMap, fmt::Write};

type Params = HashMap<String, String>;

fn cells_mut(table: &mut Value) -> impl Iterator<Item = &mut Value> {
    table["content"]
        .as_array_mut()
        .into_iter()
        .flatten()
        .flat_map(|row| {
            row.get_mut("content")
                .and_then(Value::as_array_mut)
                .into_iter()
                .flatten()
        })
}

/// On the comparison copy only, expand sparse column hints from older files.
/// Conflicting hints and malformed arrays must remain distinguishable.
pub(crate) fn normalize(n: &mut Value) {
    match ty(n) {
        "tableCell" | "tableHeader" => {
            if attr(n, "align") == "left" && n["attrs"]["textAlign"].is_null() {
                n["attrs"].as_object_mut().unwrap().remove("align");
            }
        }
        "table" => {
            if !children(n)
                .iter()
                .flat_map(children)
                .any(|cell| cell["attrs"]["colwidth"].is_array())
            {
                return;
            }
            let Ok(grid) = Grid::read(n) else { return };
            for (cell, placed) in cells_mut(n).zip(&grid.cells) {
                let widths = &grid.columns[placed.columns.clone()];
                let original = &cell["attrs"]["colwidth"];
                if widths
                    .iter()
                    .all(|w| w.width.as_f64().is_some_and(|x| x <= 10000.0))
                    && (original.is_null()
                        || original.as_array().is_some_and(|values| {
                            values.len() == widths.len()
                                && values
                                    .iter()
                                    .zip(widths)
                                    .all(|(value, width)| value.as_f64() == width.width.as_f64())
                        }))
                {
                    cell["attrs"]["colwidth"] =
                        widths.iter().map(|w| json!(w.width.as_f64())).collect();
                }
            }
        }
        _ => {}
    }
}

fn dimension(value: &str) -> Option<usize> {
    value.parse().ok().filter(|v| (1..=10000).contains(v))
}

fn column_widths(input: &str, expanded: bool) -> Option<Vec<Value>> {
    let list = input.strip_prefix('[')?.strip_suffix(']')?;
    list.split(',')
        .map(|token| {
            let token = token.trim();
            if token == "auto" {
                return Some(0.into());
            }
            let number: serde_json::Number = token.parse().ok()?;
            let width = number.as_f64().filter(|&v| v > 0.0)?;
            // Existing GFM directives expose floating-point widths. Explicit
            // cells keep integer pixel measurements across merges and splits.
            Some(if expanded {
                number.into()
            } else {
                width.into()
            })
        })
        .collect()
}

pub(crate) fn cell(params: &Params, mut content: Vec<Value>) -> Option<Value> {
    if content.is_empty() {
        content.push(node("paragraph", vec![]));
    }
    let kind = match params.get("header").map(String::as_str) {
        None => "_defaultCell",
        Some("true") => "tableHeader",
        Some("false") => "tableCell",
        _ => return None,
    };
    let mut cell = node(kind, content);
    for key in ["colspan", "rowspan"] {
        if let Some(value) = params.get(key) {
            cell["attrs"][key] = dimension(value)?.into();
        }
    }
    if let Some(bg) = params.get("bg") {
        cell["attrs"]["background"] = color(bg)?.into();
    }
    if let Some(value) = params.get("align") {
        cell["attrs"]["align"] = if value == "justify" {
            "justify"
        } else {
            alignment(value)?
        }
        .into();
    }
    if let Some(value) = params.get("valign") {
        if !matches!(value.as_str(), "top" | "middle" | "bottom") {
            return None;
        }
        cell["attrs"]["verticalAlign"] = value.clone().into();
    }
    Some(cell)
}

pub(crate) fn row(params: &Params, cells: Vec<Value>) -> Option<Value> {
    if cells
        .iter()
        .any(|c| !matches!(ty(c), "_defaultCell" | "tableCell" | "tableHeader"))
    {
        return None;
    }
    let mut row = node("tableRow", cells);
    if let Some(height) = params.get("height") {
        row["attrs"]["height"] = dimension(height)?.into();
    }
    Some(row)
}

pub(crate) fn table(
    params: &Params,
    size: (usize, usize),
    mut table: Value,
    expanded: bool,
) -> Option<Value> {
    let header = match params.get("header").map(String::as_str) {
        None | Some("true") => true,
        Some("false") => false,
        _ => return None,
    };
    let grid_layout = params.get("layout").is_some_and(|v| v == "grid");
    let rows = table["content"].as_array_mut()?;
    let head_rows = if let Some(count) = params.get("head-rows") {
        if !grid_layout || params.contains_key("header") {
            return None;
        }
        count.parse::<usize>().ok().filter(|n| *n <= rows.len())?
    } else {
        usize::from(header)
    };
    let cell_align = if let Some(value) = params.get("cell-align") {
        if !grid_layout {
            return None;
        }
        Some(alignment(value)?)
    } else {
        None
    };
    for (index, row) in rows.iter_mut().enumerate() {
        for cell in row
            .get_mut("content")
            .and_then(Value::as_array_mut)
            .into_iter()
            .flatten()
        {
            if ty(cell) == "_defaultCell" || (!expanded && !header && index == 0) {
                cell["type"] = if index < head_rows {
                    "tableHeader"
                } else {
                    "tableCell"
                }
                .into();
            }
            if let Some(align) = cell_align && cell["attrs"]["align"].is_null() {
                cell["attrs"]["align"] = align.into();
            }
        }
    }
    let grid = Grid::read(&table).ok()?;
    let width = grid.columns.len();
    if size != (0, 0) && (grid.rows.len(), width) != size {
        return None;
    }
    // Grid::read rejects overlaps. Reject holes too, including a missing
    // trailing cell, instead of assigning the next row to the wrong columns.
    if expanded
        && grid
            .cells
            .iter()
            .map(|c| c.columns.len() * c.rows.len())
            .sum::<usize>()
            != width * grid.rows.len()
    {
        return None;
    }
    if let Some(widths) = params.get("widths") {
        let widths = column_widths(widths, expanded)?;
        if widths.len() != width {
            return None;
        }
        for (cell, placed) in cells_mut(&mut table).zip(&grid.cells) {
            let hints = &widths[placed.columns.clone()];
            if hints.iter().any(|width| width != 0) {
                cell["attrs"]["colwidth"] = hints.to_vec().into();
            }
        }
    }
    if let Some(align) = params.get("align") {
        table["attrs"]["tableAlign"] = alignment(align)?.into();
    }
    Some(table)
}

fn compact(grid: &Grid, header: bool) -> Option<String> {
    let width = grid.columns.len();
    if grid.cells.len() != width * grid.rows.len()
        || grid
            .rows
            .iter()
            .any(|row| !row["attrs"]["height"].is_null())
    {
        return None;
    }
    let mut result = String::new();
    let mut alignments = vec!["---"; width];
    for (i, row) in grid.cells.chunks(width).enumerate() {
        if i > 0 {
            result.push('\n');
        }
        result.push('|');
        for (j, placed) in row.iter().enumerate() {
            let cell = &placed.node;
            if (ty(cell) == "tableHeader") != (header && i == 0)
                || !cell["attrs"]["background"].is_null()
                || !cell["attrs"]["verticalAlign"].is_null()
            {
                return None;
            }
            let align = match attr(cell, "align") {
                "left" | "" => "---",
                "center" => ":---:",
                "right" => "---:",
                _ => return None,
            };
            if i == 0 {
                alignments[j] = align;
            } else if alignments[j] != align {
                return None;
            }
            let [paragraph] = children(cell) else {
                return None;
            };
            if ty(paragraph) != "paragraph" {
                return None;
            }
            let body = if children(paragraph).is_empty() {
                String::new()
            } else {
                project_native(paragraph).replace("  \n", "<br>")
            };
            if body.contains('\n') {
                return None;
            }
            write!(result, " {body} |").unwrap();
        }
        if i == 0 {
            write!(result, "\n| {} |", alignments.join(" | ")).unwrap();
        }
    }
    Some(result)
}

fn prefix<'a>(s: &'a str, kind: &str, allowed: &[&str]) -> Option<(Params, &'a str)> {
    let Some(value) = s.strip_prefix('{') else {
        return Some((Params::new(), s));
    };
    let (attrs, rest) = value.split_once('}')?;
    if !rest.is_empty() && !rest.starts_with(char::is_whitespace) {
        return None;
    }
    Some((crate::directives::parameters(attrs, kind, allowed)?, rest.trim_start()))
}

pub(crate) fn grid_rows(source: &str, depth: usize) -> Option<(Vec<Value>, usize)> {
    let mut rows = Vec::new();
    let mut offset = 0;
    for full in source.split_inclusive('\n') {
        let line = full.trim();
        if line.is_empty() {
            break;
        }
        let (params, body) = prefix(line, "row", &["height"])?;
        let start = offset + full.len() - full.trim_start().len() + line.len() - body.len();
        let trimmed = body.strip_prefix('|')?.strip_suffix('|')?;
        let mut cells = Vec::new();
        if !trimmed.is_empty() {
            let mut begin = 0;
            for end in trimmed.match_indices('|')
                .filter(|(i, _)| !crate::inline::escaped(trimmed.as_bytes(), *i))
                .map(|(i, _)| i)
                .chain(std::iter::once(trimmed.len()))
            {
                let raw = &trimmed[begin..end];
                let clean = raw.trim();
                let (params, body) = prefix(clean, "cell", &["header", "colspan", "rowspan", "bg", "align", "valign"])?;
                let start = start + 1 + begin + raw.len() - raw.trim_start().len()
                    + clean.len() - body.len();
                let content = crate::markdown::parse_inline(source, start..start + body.len(), depth)?;
                cells.push(cell(&params, vec![node("paragraph", content)])?);
                begin = end + 1;
            }
        }
        rows.push(row(&params, cells)?);
        offset += full.len();
    }
    (!rows.is_empty()).then_some((rows, offset))
}

fn grid_source(table: &Value, head_rows: usize, cell_align: &str) -> Option<String> {
    let mut body = String::new();
    for (index, row) in children(table).iter().enumerate() {
        if index != 0 {
            body.push('\n');
        }
        if let Some(height) = row["attrs"]["height"].as_u64() {
            write!(body, "{{height={height}}} ").unwrap();
        }
        body.push('|');
        for cell in children(row) {
            let [paragraph] = children(cell) else { return None };
            if ty(paragraph) != "paragraph" {
                return None;
            }
            let mut attrs = String::new();
            cell_parameters(&mut attrs, cell, index < head_rows, cell_align);
            if !attrs.is_empty() {
                write!(body, " {{{}}}", attrs.trim()).unwrap();
            }
            let mut content = if children(paragraph).is_empty() {
                String::new()
            } else {
                project_native(paragraph)
            };
            if content.contains('\n') || content.match_indices('|')
                .any(|(i, _)| !crate::inline::escaped(content.as_bytes(), i)) {
                return None;
            }
            if attrs.is_empty() && content.starts_with('{') {
                content.insert(0, '\\');
            }
            write!(body, " {content} |").unwrap();
        }
        if children(row).is_empty() {
            body.push('|');
        }
    }
    Some(body)
}

fn cell_parameters(body: &mut String, cell: &Value, expected_header: bool, cell_align: &str) {
    let is_header = ty(cell) == "tableHeader";
    if is_header != expected_header {
        write!(body, " header={is_header}").unwrap();
    }
    for key in ["colspan", "rowspan"] {
        if let Some(span) = cell["attrs"][key].as_u64().filter(|&v| v > 1) {
            write!(body, " {key}={span}").unwrap();
        }
    }
    for (key, field) in [("bg", "background"), ("align", "align"), ("valign", "verticalAlign")] {
        if let Some(value) = cell["attrs"][field].as_str()
            && (key != "align" || value != cell_align)
        {
            write!(body, " {key}={value}").unwrap();
        }
    }
}

fn expanded(table: &Value, header: bool) -> String {
    let mut body = String::new();
    for (index, row) in children(table).iter().enumerate() {
        if index != 0 {
            body.push('\n');
        }
        body.push_str("::: row");
        if let Some(height) = row["attrs"]["height"].as_u64() {
            write!(body, " height={height}").unwrap();
        }
        for cell in children(row) {
            body.push_str("\n::: cell");
            cell_parameters(&mut body, cell, header && index == 0, "");
            let content = children(cell);
            if !matches!(content, [p] if ty(p) == "paragraph" && children(p).is_empty()) {
                body.push('\n');
                body.push_str(
                    &content
                        .iter()
                        .map(project_native)
                        .collect::<Vec<_>>()
                        .join("\n\n"),
                );
            }
            body.push_str("\n:::");
        }
        body.push_str("\n:::");
    }
    body
}

pub(crate) fn project(table: &Value, compact_first: bool) -> Option<String> {
    let grid = Grid::read(table).ok()?;
    let header = grid.headers[0];
    let mut label = String::new();
    if let Some(align) = table["attrs"]["tableAlign"].as_str() {
        write!(label, " {align}").unwrap();
    }
    if grid.columns.iter().any(|c| !c.width.is_null()) {
        let widths = grid
            .columns
            .iter()
            .map(|c| {
                c.width
                    .as_f64()
                    .map_or_else(|| "auto".into(), |v| v.to_string())
            })
            .collect::<Vec<_>>();
        write!(label, " widths=[{}]", widths.join(",")).unwrap();
    }
    if !header {
        label.push_str(" header=false");
    }
    let mut body = if let Some(grid) = compact_first.then(|| compact(&grid, header)).flatten() {
        if label.is_empty() && table["attrs"]["caption"].is_null() && table["attrs"]["captionContent"].is_null() {
            return Some(grid);
        }
        grid
    } else if compact_first && let Some(body) = {
        let head_rows = grid.headers.iter().take_while(|&&header| header).count();
        let cell_align = grid.cells.first().map_or("", |cell| attr(&cell.node, "align"));
        let cell_align = if alignment(cell_align).is_some()
            && grid.cells.iter().all(|cell| attr(&cell.node, "align") == cell_align)
        {
            cell_align
        } else {
            ""
        };
        grid_source(table, head_rows, cell_align).map(|body| (body, head_rows, cell_align))
    } {
        let (body, head_rows, cell_align) = body;
        label.push_str(" layout=grid");
        if head_rows > 1 {
            write!(label, " head-rows={head_rows}").unwrap();
        }
        if !cell_align.is_empty() {
            write!(label, " cell-align={cell_align}").unwrap();
        }
        body
    } else {
        expanded(table, header)
    };
    let caption = match table["attrs"]["captionContent"].as_array() {
        Some(runs) if !runs.is_empty() => runs.clone(),
        _ if !attr(table, "caption").is_empty() => vec![text(attr(table, "caption"))],
        _ => vec![],
    };
    if !caption.is_empty() {
        body.push_str("\n\n");
        body.push_str(&project_native(&node("paragraph", caption)));
    }
    Some(format!("::: table{label}\n{body}\n:::"))
}
