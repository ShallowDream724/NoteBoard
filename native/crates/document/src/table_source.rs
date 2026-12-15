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
    for (index, row) in table["content"].as_array_mut()?.iter_mut().enumerate() {
        for cell in row
            .get_mut("content")
            .and_then(Value::as_array_mut)
            .into_iter()
            .flatten()
        {
            if ty(cell) == "_defaultCell" || (!expanded && !header && index == 0) {
                cell["type"] = if header && index == 0 {
                    "tableHeader"
                } else {
                    "tableCell"
                }
                .into();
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
            let is_header = ty(cell) == "tableHeader";
            if is_header != (header && index == 0) {
                write!(body, " header={is_header}").unwrap();
            }
            for key in ["colspan", "rowspan"] {
                if let Some(span) = cell["attrs"][key].as_u64().filter(|&v| v > 1) {
                    write!(body, " {key}={span}").unwrap();
                }
            }
            for (key, field) in [
                ("bg", "background"),
                ("align", "align"),
                ("valign", "verticalAlign"),
            ] {
                if let Some(value) = cell["attrs"][field].as_str() {
                    write!(body, " {key}={value}").unwrap();
                }
            }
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

pub(crate) fn project(table: &Value) -> Option<String> {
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
    let simple = compact(&grid, header);
    let mut body = match simple {
        Some(grid) if label.is_empty() && table["attrs"]["caption"].is_null() => return Some(grid),
        Some(grid) => grid,
        None => expanded(table, header),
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
