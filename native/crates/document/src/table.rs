use crate::{Document, EditError, children, markdown, node_at_mut, set_children, ty};
use serde_json::Value;
use std::ops::Range;

/// Zero-based coordinates in the visual grid, in which a spanning cell occupies
/// every coordinate it covers. Insertion takes a boundary between rows or columns.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TableEdit {
    InsertRow(usize),
    DeleteRow(usize),
    InsertColumn(usize),
    DeleteColumn(usize),
    ResizeColumns(Vec<u16>),
    Merge {
        rows: Range<usize>,
        columns: Range<usize>,
    },
    Split {
        row: usize,
        column: usize,
    },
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
        let mut grid = Grid::read(table)?;
        if !grid.edit(operation)? {
            return Ok(());
        }
        grid.write(table)?;
        crate::rich_edit::project_change(self, range, &[root])?.commit(self)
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
                self.rows.remove(row);
                self.headers.remove(row);
                self.cells.retain_mut(|cell| {
                    if delete_axis(&mut cell.rows, row) {
                        cell.set_spans();
                    }
                    !cell.rows.is_empty()
                });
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
                self.columns.remove(column);
                self.cells.retain_mut(|cell| {
                    let old_columns = cell.columns.clone();
                    if delete_axis(&mut cell.columns, column) {
                        if let Some(widths) = cell.node["attrs"]["colwidth"].as_array_mut() {
                            widths.resize(old_columns.len(), 0.into());
                            widths.remove(column - old_columns.start);
                        }
                        cell.set_spans();
                    }
                    !cell.columns.is_empty()
                });
            }
            TableEdit::ResizeColumns(widths)
                if widths.len() == width
                    && widths.iter().all(|width| (20..=1800).contains(width)) =>
            {
                for (column, width) in self.columns.iter_mut().zip(widths) {
                    column.width = width.into();
                }
                for cell in &mut self.cells {
                    set_widths(&mut cell.node, &self.columns[cell.columns.clone()]);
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

fn delete_axis(range: &mut Range<usize>, at: usize) -> bool {
    if at < range.start {
        range.start -= 1;
        range.end -= 1;
        false
    } else if at < range.end {
        range.end -= 1;
        true
    } else {
        false
    }
}

fn intersects(a: &Range<usize>, b: &Range<usize>) -> bool {
    a.start < b.end && b.start < a.end
}
