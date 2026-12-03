//! The Markdown extensions shared with the 1.0.5 editor.
use super::Grid;
use crate::{attr, children, markdown, positions, set_children, ty};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;

const STYLE: &str = "<!-- noteboard-document ";
const TABLE: &str = "<!-- noteboard-table ";
const MAX_DIMENSION: u16 = 10_000;
type Indexed<T> = BTreeMap<usize, T>;

#[derive(Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Layout {
    widths: Vec<u16>,
    heights: Indexed<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    no_header: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    grid: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    row_count: Option<usize>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    rows: Indexed<Row>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    blocks: Indexed<Indexed<Content>>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    fills: Indexed<Indexed<String>>,
}

#[derive(Serialize, Deserialize)]
struct Row {
    count: usize,
    cells: Indexed<Cell>,
}

#[derive(Serialize, Deserialize)]
struct Cell {
    colspan: usize,
    rowspan: usize,
    header: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    column: Option<usize>,
}

#[derive(Serialize, Deserialize)]
struct Content {
    markdown: String,
    preview: String,
}

impl Layout {
    fn valid(&self) -> bool {
        let width = self.widths.len();
        (1..=MAX_DIMENSION as usize).contains(&width)
            && self.grid != Some(false)
            && self
                .widths
                .iter()
                .chain(self.heights.values())
                .all(|&size| size <= MAX_DIMENSION)
            && self.rows.values().all(|row| {
                row.count <= MAX_DIMENSION as usize
                    && row.cells.iter().all(|(&index, cell)| {
                        index < row.count
                            && (1..=width).contains(&cell.colspan)
                            && (1..=MAX_DIMENSION as usize).contains(&cell.rowspan)
                            && cell.column.is_none_or(|column| column < width)
                    })
            })
            && self
                .fills
                .values()
                .flat_map(BTreeMap::values)
                .all(|value| color(value))
    }
}

fn comment<'a>(source: &'a str, prefix: &str) -> Option<&'a str> {
    source.trim().strip_prefix(prefix)?.strip_suffix("-->")
}

fn write_comment(prefix: &str, value: impl Serialize) -> Option<String> {
    let json = serde_json::to_string(&value)
        .ok()?
        .replace('<', "\\u003c")
        .replace('>', "\\u003e");
    Some(format!("{prefix}{json} -->"))
}

pub(crate) fn parse_style(source: &str) -> Option<Value> {
    if source.len() > 1027 {
        return None;
    }
    let value: Value = serde_json::from_str(comment(source, STYLE)?).ok()?;
    let style = value["tableStyle"].as_str()?;
    (value["version"] == 1 && matches!(style, "standard" | "three-line"))
        .then(|| json!({"type":"documentPresentation", "attrs":{"tableStyle":style}}))
}

pub(crate) fn project_style(node: &Value) -> Option<String> {
    let style = attr(node, "tableStyle");
    if !matches!(style, "standard" | "three-line") {
        return None;
    }
    write_comment(STYLE, json!({"version":1, "tableStyle":style}))
}

/// Consume a valid attached comment even if subsequent source edits made its
/// grid obsolete. In that case the authored cells stay authoritative.
pub(crate) fn attach(
    comment_source: &str,
    source: &str,
    table: &mut Value,
    parse_blocks: impl Fn(&str) -> Vec<Value>,
) -> bool {
    let Some(layout) = comment(comment_source, TABLE)
        .and_then(|data| serde_json::from_str::<Layout>(data).ok())
        .filter(Layout::valid)
    else {
        return false;
    };
    if let Some(rows) = apply(&layout, source, table, parse_blocks) {
        set_children(table, rows);
    }
    true
}

fn apply(
    layout: &Layout,
    source: &str,
    table: &Value,
    parse_blocks: impl Fn(&str) -> Vec<Value>,
) -> Option<Vec<Value>> {
    let mut rows = children(table);
    let width = layout.widths.len();
    let no_header = layout.no_header == Some(true);
    if no_header {
        let (sentinel, rest) = rows.split_first()?;
        if children(sentinel).len() != width || children(sentinel).iter().any(nonempty) {
            return None;
        }
        rows = rest;
    }
    if rows.is_empty()
        || rows.len() > super::MAX_SLOTS / width
        || layout.row_count.is_some_and(|count| count != rows.len())
        || rows.iter().any(|row| children(row).len() != width)
        || layout.rows.keys().any(|&row| row >= rows.len())
    {
        return None;
    }

    let mut occupied_until = vec![0; width];
    let mut result = Vec::with_capacity(rows.len());
    for (index, row) in rows.iter().enumerate() {
        let structure = layout.rows.get(&index);
        let row_cells = children(row);
        let count = structure.map_or(width, |row| row.count);
        let mut covered = vec![false; width];
        let mut cells = Vec::with_capacity(count.min(width));
        let mut column = 0;
        for index_in_row in 0..count {
            while column < width && occupied_until[column] > index {
                column += 1;
            }
            let structure = structure.and_then(|row| row.cells.get(&index_in_row));
            let authored = if layout.grid == Some(true) {
                structure
                    .and_then(|cell| cell.column)
                    .unwrap_or(index_in_row)
            } else {
                index_in_row
            };
            let original = row_cells.get(authored)?;
            if covered[authored] || (layout.grid == Some(true) && authored != column) {
                return None;
            }
            covered[authored] = true;
            let colspan = structure.map_or(1, |cell| cell.colspan);
            let rowspan = structure.map_or(1, |cell| cell.rowspan);
            let end = column + colspan;
            let bottom = index + rowspan;
            if end > width
                || bottom > rows.len()
                || occupied_until[column..end].iter().any(|&row| row > index)
            {
                return None;
            }
            occupied_until[column..end].fill(bottom);

            let mut cell = original.clone();
            if let Some(structure) = structure {
                cell["type"] = if structure.header {
                    "tableHeader"
                } else {
                    "tableCell"
                }
                .into();
            }
            if colspan > 1 {
                cell["attrs"]["colspan"] = colspan.into();
            }
            if rowspan > 1 {
                cell["attrs"]["rowspan"] = rowspan.into();
            }
            let widths = &layout.widths[column..end];
            if widths.iter().any(|&width| width > 0) {
                cell["attrs"]["colwidth"] = json!(widths);
            }
            if let Some(fill) = layout
                .fills
                .get(&index)
                .and_then(|cells| cells.get(&index_in_row))
            {
                cell["attrs"]["background"] = fill.to_ascii_lowercase().into();
            }
            if let Some(content) = layout
                .blocks
                .get(&index)
                .and_then(|cells| cells.get(&index_in_row))
                && let Some(range) = positions::tracked_range(original)
                && let Some(raw) = source.get(range.clone())
                && raw.trim().replace("\\|", "|") == content.preview
            {
                let mut nodes = parse_blocks(&content.markdown);
                if !nodes.is_empty() {
                    let mut cursor = range.start;
                    for node in &mut nodes {
                        track_visible(node, source, &mut cursor, range.end);
                    }
                    set_children(&mut cell, nodes);
                }
            }
            cells.push(cell);
            column = end;
        }
        if row_cells
            .iter()
            .zip(covered)
            .any(|(cell, origin)| !origin && nonempty(cell))
        {
            return None;
        }
        let mut row = (*row).clone();
        if let Some(&height) = layout.heights.get(&index).filter(|&&height| height > 0) {
            row["attrs"]["height"] = height.into();
        }
        set_children(&mut row, cells);
        result.push(row);
    }
    Some(result)
}

fn nonempty(cell: &Value) -> bool {
    children(cell)
        .iter()
        .any(|paragraph| !children(paragraph).is_empty())
}

fn track_visible(node: &mut Value, source: &str, cursor: &mut usize, end: usize) {
    let value = match ty(node) {
        "text" => node["text"].as_str().unwrap_or_default(),
        "mathInline" => attr(node, "latex"),
        "image" => attr(node, "alt"),
        _ => "",
    };
    if !value.is_empty() {
        let raw = &source[*cursor..end];
        let found = raw.find(value).map(|at| (at, value.len())).or_else(|| {
            let escaped = value.replace('|', "\\|");
            raw.find(&escaped).map(|at| (at, escaped.len()))
        });
        if let Some((at, length)) = found {
            let start = *cursor + at;
            *cursor = start + length;
            *node = positions::tracked(node.take(), start..*cursor);
        }
    }
    if let Some(children) = node.get_mut("content").and_then(Value::as_array_mut) {
        for child in children {
            track_visible(child, source, cursor, end);
        }
    }
}

fn size(value: &Value) -> u16 {
    value.as_f64().map_or(0, |size| {
        size.round().clamp(0.0, f64::from(MAX_DIMENSION)) as u16
    })
}

fn color(value: &str) -> bool {
    value
        .strip_prefix('#')
        .is_some_and(|hex| matches!(hex.len(), 6 | 8) && hex.bytes().all(|b| b.is_ascii_hexdigit()))
}

pub(crate) fn project(table: &Value) -> Option<String> {
    let grid = Grid::read(table).ok()?;
    let width = grid.columns.len();
    if width > MAX_DIMENSION as usize {
        return None;
    }
    let count = grid.rows.len();
    let has_header = grid
        .cells
        .iter()
        .any(|cell| cell.rows.start == 0 && ty(&cell.node) == "tableHeader");
    let mut layout = Layout {
        widths: grid
            .columns
            .iter()
            .map(|column| size(&column.width))
            .collect(),
        heights: grid
            .rows
            .iter()
            .enumerate()
            .filter_map(|(i, row)| {
                let height = size(&row["attrs"]["height"]);
                (height > 0).then_some((i, height))
            })
            .collect(),
        no_header: (!has_header).then_some(true),
        grid: Some(true),
        row_count: Some(count),
        ..Layout::default()
    };
    let mut rendered = vec![vec![String::new(); width]; count];
    let mut aligns = vec!["---"; width];
    let mut row_layouts: Vec<Row> = (0..count)
        .map(|_| Row {
            count: 0,
            cells: BTreeMap::new(),
        })
        .collect();
    let mut structured = vec![false; count];
    for cell in &grid.cells {
        let row = cell.rows.start;
        let column = cell.columns.start;
        let node = &cell.node;
        let current_align = match attr(node, "align") {
            "left" => ":---",
            "center" => ":---:",
            "right" => "---:",
            _ => "---",
        };
        if aligns[column] == "---" {
            aligns[column] = current_align;
        }
        let content = children(node);
        let authored = content
            .iter()
            .map(markdown::project)
            .collect::<Vec<_>>()
            .join("\n\n");
        let preview = cell_preview(&authored);
        if content.len() != 1 || ty(&content[0]) != "paragraph" || authored.contains(['\n', '|']) {
            layout.blocks.entry(row).or_default().insert(
                row_layouts[row].count,
                Content {
                    markdown: authored,
                    preview: preview.replace("\\|", "|"),
                },
            );
        }
        rendered[row][column] = preview;
        let row_layout = &mut row_layouts[row];
        let header = ty(node) == "tableHeader";
        let colspan = cell.columns.len();
        let rowspan = cell.rows.len();
        structured[row] |= colspan > 1 || rowspan > 1 || header != (row == 0 && has_header);
        let index = row_layout.count;
        row_layout.count += 1;
        row_layout.cells.insert(
            index,
            Cell {
                colspan,
                rowspan,
                header,
                column: Some(column),
            },
        );
        let fill = attr(node, "background");
        if color(fill) {
            layout
                .fills
                .entry(row)
                .or_default()
                .insert(index, fill.to_owned());
        }
    }
    for (index, row) in row_layouts.into_iter().enumerate() {
        if structured[index] || row.count != width {
            layout.rows.insert(index, row);
        }
    }
    let mut result = String::new();
    if !has_header
        || layout.widths.iter().any(|&width| width > 0)
        || !layout.heights.is_empty()
        || !layout.rows.is_empty()
        || !layout.blocks.is_empty()
        || !layout.fills.is_empty()
    {
        result.push_str(&write_comment(TABLE, &layout)?);
        result.push('\n');
    }
    let mut rendered = rendered.into_iter();
    let header = if has_header {
        rendered.next()?
    } else {
        vec![String::new(); width]
    };
    result.push_str(&format!(
        "| {} |\n| {} |",
        header.join(" | "),
        aligns.join(" | ")
    ));
    for row in rendered {
        result.push_str(&format!("\n| {} |", row.join(" | ")));
    }
    Some(result)
}

fn cell_preview(source: &str) -> String {
    let mut result = String::new();
    let mut slashes = 0;
    for (index, line) in source.trim().split('\n').enumerate() {
        if index > 0 {
            result.push_str("<br>");
            slashes = 0;
        }
        for ch in line.trim_matches([' ', '\t', '\r']).chars() {
            if ch == '|' && slashes % 2 == 0 {
                result.push('\\');
            }
            result.push(ch);
            slashes = if ch == '\\' { slashes + 1 } else { 0 };
        }
    }
    result
}
