use crate::{
    Document, EditError, RichFormat, TextAlignment, children, markdown, node_at_mut, set_children,
    ty,
};
use serde_json::{Value, json};
use std::ops::Range;

mod axis_moves;
#[path = "table_clipboard.rs"]
mod clipboard;
#[path = "table_markdown.rs"]
pub(crate) mod markdown_compat;
#[path = "table_source.rs"]
pub(crate) mod source;
pub use axis_moves::TableAxisMoves;
pub use clipboard::TableScope;

/// Zero-based coordinates in the visual grid, in which a spanning cell occupies
/// every coordinate it covers. Insertion takes a boundary between rows or columns.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TableEdit {
    Paste {
        area: TableArea,
        scope: TableScope,
        nodes: Vec<Value>,
    },
    InsertRow(usize),
    DeleteRow(usize),
    DeleteRows(Range<usize>),
    InsertColumn(usize),
    DeleteColumn(usize),
    DeleteColumns(Range<usize>),
    MoveRows {
        rows: Range<usize>,
        boundary: usize,
    },
    MoveColumns {
        columns: Range<usize>,
        boundary: usize,
    },
    ResizeColumns(Vec<u16>),
    ResizeRows {
        rows: Range<usize>,
        height: u16,
    },
    ResetDimensions,
    SetDocumentStyle(TableStyle),
    SetTableAlignment(TextAlignment),
    ToggleHeader {
        column: bool,
    },
    SetAlignment {
        area: TableArea,
        alignment: TextAlignment,
    },
    SetVerticalAlignment {
        area: TableArea,
        alignment: TableVerticalAlignment,
    },
    SetFill {
        area: TableArea,
        color: Option<u32>,
    },
    FormatCells {
        area: TableArea,
        format: RichFormat,
    },
    Clear(TableArea),
    DeleteTable,
    Merge {
        rows: Range<usize>,
        columns: Range<usize>,
    },
    Split {
        row: usize,
        column: usize,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TableArea {
    pub rows: Range<usize>,
    pub columns: Range<usize>,
}

impl TableArea {
    /// Whether the range includes the entire cell, including any merged span.
    pub fn contains_cell(&self, rows: &Range<usize>, columns: &Range<usize>) -> bool {
        self.rows.start <= rows.start
            && self.rows.end >= rows.end
            && self.columns.start <= columns.start
            && self.columns.end >= columns.end
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TableVerticalAlignment {
    Top,
    Middle,
    Bottom,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum TableStyle {
    #[default]
    Standard,
    ThreeLine,
    ThreeLineFill,
}

impl TableStyle {
    pub fn from_attr(value: &str) -> Option<Self> {
        Some(match value {
            "standard" => Self::Standard,
            "three-line" => Self::ThreeLine,
            "three-line-fill" => Self::ThreeLineFill,
            _ => return None,
        })
    }

    pub fn as_attr(self) -> &'static str {
        match self {
            Self::Standard => "standard",
            Self::ThreeLine => "three-line",
            Self::ThreeLineFill => "three-line-fill",
        }
    }

    pub fn three_line(self) -> bool {
        self != Self::Standard
    }

    pub fn shows_fill(self) -> bool {
        self != Self::ThreeLine
    }
}

impl Document {
    /// Validate the grid, apply the operation, then commit one undoable patch.
    /// `table_path` is the path from the top-level block to a nested table.
    pub fn edit_table(
        &mut self,
        block_index: usize,
        table_path: &[usize],
        operation: TableEdit,
    ) -> Result<(), EditError> {
        let block = self
            .block_slice()
            .get(block_index)
            .ok_or_else(table_error)?;
        let range = block.edit_range();
        let mut root = block.node.clone().ok_or_else(table_error)?;
        let table = node_at_mut(&mut root, table_path)
            .filter(|n| ty(n) == "table")
            .ok_or_else(table_error)?;
        match operation {
            TableEdit::SetDocumentStyle(style) => return self.set_table_style(style),
            TableEdit::SetTableAlignment(alignment) if alignment != TextAlignment::Justify => {
                table["attrs"]["tableAlign"] = alignment.as_attr().into();
                return crate::rich_edit::project_change(self, range, &[root])?.commit(self);
            }
            _ => {}
        }
        if operation == TableEdit::DeleteTable {
            let Some((&index, path)) = table_path.split_last() else {
                return crate::rich_edit::project_change(self, range, &[])?.commit(self);
            };
            let parent = node_at_mut(&mut root, path).ok_or_else(table_error)?;
            let mut content = children(parent).to_vec();
            content.remove(index);
            if content.is_empty() {
                content.push(markdown::node("paragraph", vec![]));
            }
            set_children(parent, content);
            return crate::rich_edit::project_change(self, range, &[root])?.commit(self);
        }
        let mut grid = Grid::read(table)?;
        if let TableEdit::Paste { area, scope, nodes } = operation {
            let (nodes, bodies) = crate::rich_edit::rich_copy::prepare(self, &nodes);
            let [part] = nodes.as_ref() else {
                return Err(table_error());
            };
            if ty(part) != "table" {
                return Err(table_error());
            }
            grid.paste(area, scope, Grid::read(part)?)?;
            grid.write(table)?;
            return crate::rich_edit::project_changes_with_annotations(
                self,
                &[(range, &[root])],
                &bodies,
            )?
            .commit(self);
        }
        if !grid.edit(operation)? {
            return Ok(());
        }
        grid.write(table)?;
        crate::rich_edit::project_change(self, range, &[root])?.commit(self)
    }

    fn set_table_style(&mut self, style: TableStyle) -> Result<(), EditError> {
        let source = self.source();
        let existing = self.block_slice().iter().find(|block| {
            block
                .node
                .as_ref()
                .is_some_and(|node| ty(node) == "documentPresentation")
        });
        let presentation = || {
            json!({
                "type": "documentPresentation",
                "attrs": {"tableStyle": style.as_attr()}
            })
        };
        match (existing, style.three_line()) {
            (Some(block), true)
                if block
                    .node
                    .as_ref()
                    .is_some_and(|node| node["attrs"]["tableStyle"] != style.as_attr()) =>
            {
                let mut node = block.node.clone().ok_or_else(table_error)?;
                node["attrs"]["tableStyle"] = style.as_attr().into();
                crate::rich_edit::project_change(self, block.edit_range(), &[node])?.commit(self)
            }
            (Some(block), false) => {
                let range = block.edit_range();
                let tail = source[range.end..]
                    .strip_prefix("\r\n")
                    .or_else(|| source[range.end..].strip_prefix('\n'))
                    .unwrap_or(&source[range.end..]);
                let tail = tail
                    .strip_prefix("\r\n")
                    .or_else(|| tail.strip_prefix('\n'))
                    .unwrap_or(tail);
                self.set_source(&format!("{}{}", &source[..range.start], tail))
            }
            (None, true) => {
                let eol = if source
                    .find('\n')
                    .is_some_and(|at| source[..at].ends_with('\r'))
                {
                    "\r\n"
                } else {
                    "\n"
                };
                let authored = markdown::project(&presentation());
                self.set_source(&format!("{authored}{eol}{eol}{source}"))
            }
            _ => Ok(()),
        }
    }
}

fn table_error() -> EditError {
    EditError("表格结构或选定的网格坐标无效。".into())
}

// Bound workspace allocation from a malformed source colspan/rowspan.
const MAX_SLOTS: usize = 1_000_000;

struct Grid {
    rows: Vec<Value>,
    headers: Vec<bool>,
    columns: Vec<Column>,
    cells: Vec<Cell>,
}

#[derive(Default)]
struct Column {
    width: Value,
    align: Value,
}

struct Cell {
    rows: Range<usize>,
    columns: Range<usize>,
    node: Value,
}

impl Cell {
    fn contains(&self, row: usize, column: usize) -> bool {
        self.rows.contains(&row) && self.columns.contains(&column)
    }

    fn set_spans(&mut self) {
        set_span(&mut self.node, "rowspan", self.rows.len());
        set_span(&mut self.node, "colspan", self.columns.len());
    }

    fn intersects(&self, area: &TableArea) -> bool {
        intersects(&self.rows, &area.rows) && intersects(&self.columns, &area.columns)
    }

    fn is_within(&self, area: &TableArea) -> bool {
        area.contains_cell(&self.rows, &self.columns)
    }
}

impl Grid {
    fn read(table: &Value) -> Result<Self, EditError> {
        let height = children(table).len();
        if height == 0 || height > MAX_SLOTS {
            return Err(table_error());
        }
        let mut grid = Self {
            rows: Vec::with_capacity(height),
            headers: Vec::with_capacity(height),
            columns: vec![],
            cells: vec![],
        };
        let mut covered_until = vec![];
        for (row_number, row) in children(table).iter().enumerate() {
            if ty(row) != "tableRow" {
                return Err(table_error());
            }
            let mut row_shell = row.clone();
            set_children(&mut row_shell, vec![]);
            grid.rows.push(row_shell);
            grid.headers.push(
                !children(row).is_empty() && children(row).iter().all(|n| ty(n) == "tableHeader"),
            );
            let mut column = 0;
            for node in children(row) {
                if !matches!(ty(node), "tableCell" | "tableHeader") {
                    return Err(table_error());
                }
                let wide = span(node, "colspan")?;
                let high = span(node, "rowspan")?;
                let bottom = row_number
                    .checked_add(high)
                    .filter(|n| *n <= height)
                    .ok_or_else(table_error)?;
                while covered_until
                    .get(column)
                    .is_some_and(|&end| end > row_number)
                {
                    column += 1;
                }
                let end = column
                    .checked_add(wide)
                    .filter(|n| *n <= MAX_SLOTS / height)
                    .ok_or_else(table_error)?;
                if end > covered_until.len() {
                    covered_until.resize(end, 0);
                    grid.columns.resize_with(end, Column::default);
                }
                if covered_until[column..end]
                    .iter()
                    .any(|&end| end > row_number)
                {
                    return Err(table_error());
                }
                covered_until[column..end].fill(bottom);
                for (offset, slot) in grid.columns[column..end].iter_mut().enumerate() {
                    let hint = &node["attrs"]["colwidth"][offset];
                    if slot.width.is_null() && hint.as_f64().is_some_and(|n| n > 0.0) {
                        slot.width = hint.clone();
                    }
                    let align = &node["attrs"]["align"];
                    if slot.align.is_null() && align.is_string() {
                        slot.align = align.clone();
                    }
                }
                grid.cells.push(Cell {
                    rows: row_number..bottom,
                    columns: column..end,
                    node: node.clone(),
                });
                column = end;
            }
        }
        if grid.columns.is_empty() {
            return Err(table_error());
        }
        Ok(grid)
    }

    fn edit(&mut self, operation: TableEdit) -> Result<bool, EditError> {
        let height = self.rows.len();
        let width = self.columns.len();
        match operation {
            TableEdit::InsertRow(row) if row <= height => {
                self.rows.insert(row, markdown::node("tableRow", vec![]));
                self.headers.insert(row, row == 0 && self.headers[0]);
                for cell in &mut self.cells {
                    if insert_axis(&mut cell.rows, row) {
                        cell.set_spans();
                    }
                }
            }
            TableEdit::DeleteRow(row) if row < height && height > 1 => {
                self.delete_rows(row..row + 1);
            }
            TableEdit::DeleteRows(rows) if valid_range(&rows, height) && rows.len() < height => {
                self.delete_rows(rows);
            }
            TableEdit::InsertColumn(column) if column <= width => {
                let nearest = column.min(width - 1);
                let align = self.columns[nearest].align.clone();
                self.columns.insert(
                    column,
                    Column {
                        width: Value::Null,
                        align,
                    },
                );
                for cell in &mut self.cells {
                    let old_columns = cell.columns.clone();
                    if insert_axis(&mut cell.columns, column) {
                        if let Some(widths) = cell.node["attrs"]["colwidth"].as_array_mut() {
                            widths.resize(old_columns.len(), 0.into());
                            widths.insert(column - old_columns.start, 0.into());
                        }
                        cell.set_spans();
                    }
                }
            }
            TableEdit::DeleteColumn(column) if column < width && width > 1 => {
                self.delete_columns(column..column + 1);
            }
            TableEdit::MoveRows { rows, boundary } => return self.move_axis(rows, boundary, false),
            TableEdit::MoveColumns { columns, boundary } => {
                return self.move_axis(columns, boundary, true);
            }
            TableEdit::DeleteColumns(columns)
                if valid_range(&columns, width) && columns.len() < width =>
            {
                self.delete_columns(columns);
            }
            TableEdit::ResizeColumns(widths)
                if widths.len() == width
                    && widths.iter().all(|width| (20..=10000).contains(width)) =>
            {
                for (column, width) in self.columns.iter_mut().zip(widths) {
                    column.width = width.into();
                }
                for cell in &mut self.cells {
                    set_widths(&mut cell.node, &self.columns[cell.columns.clone()]);
                }
            }
            TableEdit::ResizeRows {
                rows,
                height: value,
            } if valid_range(&rows, height) && (24..=10000).contains(&value) => {
                for row in &mut self.rows[rows] {
                    row["attrs"]["height"] = value.into();
                }
            }
            TableEdit::ResetDimensions => {
                for row in &mut self.rows {
                    clear_attr(row, "height");
                }
                for column in &mut self.columns {
                    column.width = Value::Null;
                }
                for cell in &mut self.cells {
                    clear_attr(&mut cell.node, "colwidth");
                }
            }
            TableEdit::ToggleHeader { column } => return self.toggle_header(column),
            TableEdit::SetAlignment { area, alignment } if self.valid_area(&area) => {
                for cell in self.cells.iter_mut().filter(|cell| cell.is_within(&area)) {
                    cell.node["attrs"]["align"] = alignment.as_attr().into();
                }
            }
            TableEdit::SetVerticalAlignment { area, alignment } if self.valid_area(&area) => {
                let value = match alignment {
                    TableVerticalAlignment::Top => "top",
                    TableVerticalAlignment::Middle => "middle",
                    TableVerticalAlignment::Bottom => "bottom",
                };
                for cell in self.cells.iter_mut().filter(|cell| cell.is_within(&area)) {
                    cell.node["attrs"]["verticalAlign"] = value.into();
                }
            }
            TableEdit::SetFill { area, color } if self.valid_area(&area) => {
                for cell in self
                    .cells
                    .iter_mut()
                    .filter(|cell| cell.is_within(&area) && ty(&cell.node) != "tableHeader")
                {
                    if let Some(color) = color {
                        cell.node["attrs"]["background"] =
                            format!("#{:06x}", color & 0xffffff).into();
                    } else {
                        clear_attr(&mut cell.node, "background");
                    }
                }
            }
            TableEdit::FormatCells {
                area,
                format: RichFormat::Paragraph,
            } if self.valid_area(&area) => {
                for cell in self.cells.iter_mut().filter(|cell| cell.is_within(&area)) {
                    let mut content = take_content(&mut cell.node);
                    content = content.into_iter().flat_map(restore_paragraphs).collect();
                    set_children(&mut cell.node, content);
                }
            }
            TableEdit::FormatCells { area, format }
                if self.valid_area(&area) && format.is_typing_style() =>
            {
                let remove = if let RichFormat::Mark(mark) = format {
                    self.cells
                        .iter()
                        .filter(|cell| cell.is_within(&area))
                        .all(|cell| all_text_has_mark(&cell.node, mark.name()))
                } else {
                    false
                };
                for cell in self.cells.iter_mut().filter(|cell| cell.is_within(&area)) {
                    format_text(&mut cell.node, &format, remove);
                }
            }
            TableEdit::Clear(area) if self.valid_area(&area) => {
                for cell in self.cells.iter_mut().filter(|cell| cell.is_within(&area)) {
                    set_children(&mut cell.node, vec![markdown::node("paragraph", vec![])]);
                }
            }
            TableEdit::Merge { rows, columns }
                if !rows.is_empty()
                    && rows.end <= height
                    && !columns.is_empty()
                    && columns.end <= width =>
            {
                return self.merge(rows, columns);
            }
            TableEdit::Split { row, column } if row < height && column < width => {
                return self.split(row, column);
            }
            _ => return Err(table_error()),
        }
        Ok(true)
    }

    fn valid_area(&self, area: &TableArea) -> bool {
        valid_range(&area.rows, self.rows.len()) && valid_range(&area.columns, self.columns.len())
    }

    fn move_axis(
        &mut self,
        range: Range<usize>,
        boundary: usize,
        column: bool,
    ) -> Result<bool, EditError> {
        let length = if column {
            self.columns.len()
        } else {
            self.rows.len()
        };
        if !valid_range(&range, length) || boundary > length {
            return Err(table_error());
        }
        if (range.start..=range.end).contains(&boundary) {
            return Ok(false);
        }
        let spans = self.cells.iter().map(|cell| {
            if column {
                cell.columns.clone()
            } else {
                cell.rows.clone()
            }
        });
        if !TableAxisMoves::new(length, spans).destinations(range.clone())[boundary] {
            return Err(EditError("移动范围必须包含完整的合并单元格。".into()));
        }
        let start = range.start.min(boundary);
        let end = range.end.max(boundary);
        let shift = if boundary < range.start {
            range.start - boundary
        } else {
            range.len()
        };
        if column {
            self.columns[start..end].rotate_left(shift);
        } else {
            self.rows[start..end].rotate_left(shift);
            self.headers[start..end].rotate_left(shift);
        }
        for cell in &mut self.cells {
            let span = if column {
                &mut cell.columns
            } else {
                &mut cell.rows
            };
            if span.start <= start && span.end >= end {
                if column
                    && let Some(widths) = cell
                        .node
                        .get_mut("attrs")
                        .and_then(|attrs| attrs.get_mut("colwidth"))
                        .and_then(Value::as_array_mut)
                {
                    let window = start - span.start..end - span.start;
                    if widths.len() < window.end {
                        widths.resize(window.end, 0.into());
                    }
                    widths[window].rotate_left(shift);
                }
            } else if (start..end).contains(&span.start) {
                let new_start = if span.start < start + shift {
                    span.start + (end - start - shift)
                } else {
                    span.start - shift
                };
                *span = new_start..new_start + span.len();
            }
        }
        Ok(true)
    }

    fn delete_rows(&mut self, rows: Range<usize>) {
        self.rows.drain(rows.clone());
        self.headers.drain(rows.clone());
        self.cells.retain_mut(|cell| {
            let length = cell.rows.len();
            delete_axis(&mut cell.rows, &rows);
            if cell.rows.len() != length && !cell.rows.is_empty() {
                cell.set_spans();
            }
            !cell.rows.is_empty()
        });
    }

    fn delete_columns(&mut self, columns: Range<usize>) {
        self.columns.drain(columns.clone());
        self.cells.retain_mut(|cell| {
            let old = cell.columns.clone();
            delete_axis(&mut cell.columns, &columns);
            if cell.columns.len() != old.len() && !cell.columns.is_empty() {
                if let Some(widths) = cell.node["attrs"]["colwidth"].as_array_mut() {
                    widths.resize(old.len(), 0.into());
                    let start = old.start.max(columns.start) - old.start;
                    let end = old.end.min(columns.end) - old.start;
                    widths.drain(start..end);
                }
                cell.set_spans();
            }
            !cell.columns.is_empty()
        });
    }

    fn toggle_header(&mut self, column: bool) -> Result<bool, EditError> {
        let on_axis = |cell: &Cell| {
            if column {
                cell.columns.start == 0
            } else {
                cell.rows.start == 0
            }
        };
        let on_other_axis = |cell: &Cell| {
            if column {
                cell.rows.start == 0
            } else {
                cell.columns.start == 0
            }
        };
        if self.cells.iter().filter(|cell| on_axis(cell)).any(|cell| {
            if column {
                cell.columns.len() != 1
            } else {
                cell.rows.len() != 1
            }
        }) {
            return Err(table_error());
        }
        let enabled = !self
            .cells
            .iter()
            .filter(|cell| on_axis(cell))
            .all(|cell| ty(&cell.node) == "tableHeader");
        let preserve = self
            .cells
            .iter()
            .filter(|cell| on_other_axis(cell))
            .all(|cell| ty(&cell.node) == "tableHeader");
        for cell in self.cells.iter_mut().filter(|cell| on_axis(cell)) {
            cell.node["type"] = if enabled || (preserve && on_other_axis(cell)) {
                "tableHeader"
            } else {
                "tableCell"
            }
            .into();
        }
        if !column {
            self.headers[0] = enabled;
        }
        Ok(true)
    }

    fn merge(&mut self, rows: Range<usize>, columns: Range<usize>) -> Result<bool, EditError> {
        let mut selected = vec![];
        for (index, cell) in self.cells.iter().enumerate() {
            if intersects(&rows, &cell.rows) && intersects(&columns, &cell.columns) {
                if cell.rows.start < rows.start
                    || cell.rows.end > rows.end
                    || cell.columns.start < columns.start
                    || cell.columns.end > columns.end
                {
                    return Err(EditError("合并区域须包含完整的已有合并单元格。".into()));
                }
                selected.push(index);
            }
        }
        let first = *selected.first().ok_or_else(table_error)?;
        let start = &self.cells[first];
        if !start.contains(rows.start, columns.start)
            || selected
                .iter()
                .map(|&i| self.cells[i].rows.len() * self.cells[i].columns.len())
                .sum::<usize>()
                != rows.len() * columns.len()
        {
            return Err(table_error());
        }
        if selected.len() == 1 {
            return Ok(false);
        }
        let mut node = start.node.clone();
        let mut content: Vec<_> = selected
            .iter()
            .flat_map(|&i| children(&self.cells[i].node))
            .filter(|n| ty(n) != "paragraph" || n.get("attrs").is_some() || !children(n).is_empty())
            .cloned()
            .collect();
        if content.is_empty() {
            content.push(markdown::node("paragraph", vec![]));
        }
        set_children(&mut node, content);
        set_widths(&mut node, &self.columns[columns.clone()]);
        let mut merged = Cell {
            rows,
            columns,
            node,
        };
        merged.set_spans();
        for index in selected.into_iter().rev() {
            self.cells.remove(index);
        }
        self.cells.push(merged);
        Ok(true)
    }

    fn split(&mut self, row: usize, column: usize) -> Result<bool, EditError> {
        let i = self
            .cells
            .iter()
            .position(|c| c.contains(row, column))
            .ok_or_else(table_error)?;
        let original = &self.cells[i];
        if original.rows.len() == 1 && original.columns.len() == 1 {
            return Ok(false);
        }
        let original = self.cells.remove(i);
        let mut empty = original.node.clone();
        set_children(&mut empty, vec![markdown::node("paragraph", vec![])]);
        if let Some(attrs) = empty.get_mut("attrs").and_then(Value::as_object_mut) {
            attrs.remove("annotationId");
        }
        for row in original.rows.clone() {
            for column in original.columns.clone() {
                let leading = row == original.rows.start && column == original.columns.start;
                let mut node = if leading {
                    original.node.clone()
                } else {
                    empty.clone()
                };
                set_widths(&mut node, &self.columns[column..=column]);
                let mut cell = Cell {
                    rows: row..row + 1,
                    columns: column..column + 1,
                    node,
                };
                cell.set_spans();
                self.cells.push(cell);
            }
        }
        Ok(true)
    }

    fn write(self, table: &mut Value) -> Result<(), EditError> {
        let width = self.columns.len();
        let size = self
            .rows
            .len()
            .checked_mul(width)
            .filter(|n| *n <= MAX_SLOTS)
            .ok_or_else(table_error)?;
        enum Slot {
            Empty,
            Covered,
            Cell(Value),
        }
        let mut slots: Vec<_> = (0..size).map(|_| Slot::Empty).collect();
        for cell in self.cells {
            for row in cell.rows.clone() {
                for column in cell.columns.clone() {
                    let slot = &mut slots[row * width + column];
                    if !matches!(slot, Slot::Empty) {
                        return Err(table_error());
                    }
                    *slot = Slot::Covered;
                }
            }
            slots[cell.rows.start * width + cell.columns.start] = Slot::Cell(cell.node);
        }
        let mut slots = slots.into_iter();
        let mut rows = self.rows;
        for (index, row) in rows.iter_mut().enumerate() {
            let name = if self.headers[index] {
                "tableHeader"
            } else {
                "tableCell"
            };
            let content = slots
                .by_ref()
                .take(width)
                .zip(&self.columns)
                .filter_map(|(slot, col)| match slot {
                    Slot::Cell(node) => Some(node),
                    Slot::Covered => None,
                    Slot::Empty => {
                        let mut cell =
                            markdown::node(name, vec![markdown::node("paragraph", vec![])]);
                        if !col.align.is_null() {
                            cell["attrs"]["align"] = col.align.clone();
                        }
                        set_widths(&mut cell, std::slice::from_ref(col));
                        Some(cell)
                    }
                })
                .collect();
            set_children(row, content);
        }
        set_children(table, rows);
        Ok(())
    }
}

fn span(node: &Value, key: &str) -> Result<usize, EditError> {
    if node["attrs"][key].is_null() {
        return Ok(1);
    }
    node["attrs"][key]
        .as_u64()
        .and_then(|v| usize::try_from(v).ok())
        .filter(|&n| n > 0)
        .ok_or_else(table_error)
}

fn set_span(node: &mut Value, key: &str, span: usize) {
    if span > 1 || node["attrs"].get(key).is_some() {
        node["attrs"][key] = span.into();
    }
}

fn set_widths(node: &mut Value, columns: &[Column]) {
    if columns.iter().any(|c| !c.width.is_null()) {
        node["attrs"]["colwidth"] = columns
            .iter()
            .map(|c| {
                if c.width.is_null() {
                    0.into()
                } else {
                    c.width.clone()
                }
            })
            .collect::<Vec<_>>()
            .into();
    } else if let Some(attrs) = node.get_mut("attrs").and_then(Value::as_object_mut) {
        attrs.remove("colwidth");
    }
}

fn insert_axis(range: &mut Range<usize>, at: usize) -> bool {
    if at <= range.start {
        range.start += 1;
        range.end += 1;
        false
    } else if at < range.end {
        range.end += 1;
        true
    } else {
        false
    }
}

fn delete_axis(range: &mut Range<usize>, deleted: &Range<usize>) {
    let map = |at: usize| at - at.saturating_sub(deleted.start).min(deleted.len());
    *range = map(range.start)..map(range.end);
}

fn valid_range(range: &Range<usize>, length: usize) -> bool {
    !range.is_empty() && range.end <= length
}

fn clear_attr(node: &mut Value, name: &str) {
    if let Some(attrs) = node.get_mut("attrs").and_then(Value::as_object_mut) {
        attrs.remove(name);
    }
}

fn all_text_has_mark(node: &Value, name: &str) -> bool {
    if ty(node) == "text" {
        return node["marks"]
            .as_array()
            .is_some_and(|marks| marks.iter().any(|mark| ty(mark) == name));
    }
    children(node)
        .iter()
        .all(|child| all_text_has_mark(child, name))
}

fn format_text(node: &mut Value, format: &RichFormat, remove: bool) {
    if ty(node) == "text" {
        let mut marks = node["marks"].as_array().cloned().unwrap_or_default();
        format.apply_text_marks(&mut marks, remove);
        if marks.is_empty() {
            if let Some(node) = node.as_object_mut() {
                node.remove("marks");
            }
        } else {
            node["marks"] = marks.into();
        }
    } else if let Some(content) = node.get_mut("content").and_then(Value::as_array_mut) {
        for child in content {
            format_text(child, format, remove);
        }
    }
}

fn take_content(node: &mut Value) -> Vec<Value> {
    node.get_mut("content")
        .and_then(Value::as_array_mut)
        .map(std::mem::take)
        .unwrap_or_default()
}

fn restore_paragraphs(mut node: Value) -> Vec<Value> {
    match ty(&node) {
        "heading" => {
            node["type"] = "paragraph".into();
            clear_attr(&mut node, "level");
        }
        "blockquote" | "githubAlert" | "disclosure" | "bulletList" | "orderedList" | "taskList"
        | "taskItem" | "listItem" => {
            return crate::containers::restored_body(&node)
                .into_iter()
                .flat_map(restore_paragraphs)
                .collect();
        }
        _ => {}
    }
    vec![node]
}

fn intersects(a: &Range<usize>, b: &Range<usize>) -> bool {
    a.start < b.end && b.start < a.end
}
