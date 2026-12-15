use super::*;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TableScope {
    Row,
    Column,
    Table,
    Cells,
}

impl Document {
    pub fn table_cell_at(&self, at: &crate::SemanticAnchor) -> Option<(Vec<usize>, TableArea)> {
        let root = self.block_slice().get(at.block_index)?.node.as_ref()?;
        for n in (0..at.path.len().saturating_sub(1)).rev() {
            let path = &at.path[..n];
            let table = crate::node_at(root, path)?;
            if ty(table) != "table" {
                continue;
            }
            let grid = Grid::read(table).ok()?;
            let row = at.path[n];
            let cell = grid
                .cells
                .iter()
                .filter(|cell| cell.rows.start == row)
                .nth(at.path[n + 1])?;
            return Some((
                path.to_vec(),
                TableArea {
                    rows: cell.rows.clone(),
                    columns: cell.columns.clone(),
                },
            ));
        }
        None
    }
    pub fn table_clipboard_slice(
        &self,
        index: usize,
        path: &[usize],
        area: &TableArea,
    ) -> Result<(String, Vec<Value>), EditError> {
        let table = self
            .block_slice()
            .get(index)
            .and_then(|block| block.node.as_ref())
            .and_then(|node| crate::node_at(node, path))
            .filter(|node| ty(node) == "table")
            .ok_or_else(table_error)?;
        let mut grid = Grid::read(table)?;
        if !grid.valid_area(area) {
            return Err(table_error());
        }
        let mut node =
            if area.rows.len() == grid.rows.len() && area.columns.len() == grid.columns.len() {
                table.clone()
            } else {
                markdown::node("table", vec![])
            };
        grid.delete_rows(area.rows.end..grid.rows.len());
        grid.delete_rows(0..area.rows.start);
        grid.delete_columns(area.columns.end..grid.columns.len());
        grid.delete_columns(0..area.columns.start);
        grid.write(&mut node)?;
        let plain = children(&node)
            .iter()
            .map(|row| {
                children(row)
                    .iter()
                    .map(|cell| {
                        children(cell)
                            .iter()
                            .map(plain_content)
                            .collect::<Vec<_>>()
                            .join(" ")
                            .replace(['\t', '\r', '\n'], " ")
                            .trim()
                            .to_owned()
                    })
                    .collect::<Vec<_>>()
                    .join("\t")
            })
            .collect::<Vec<_>>()
            .join("\n");
        Ok((plain, self.with_rich_annotation_bodies(vec![node])))
    }
}

fn plain_content(node: &Value) -> String {
    match ty(node) {
        "text" => node["text"].as_str().unwrap_or("").to_owned(),
        "hardBreak" => " ".into(),
        "mathInline" => format!("${}$", crate::attr(node, "latex")),
        "mathBlock" => format!("$${}$$", crate::attr(node, "latex")),
        "image" => crate::attr(node, "alt").to_owned(),
        _ => children(node)
            .iter()
            .map(plain_content)
            .collect::<Vec<_>>()
            .join(if ty(node) == "paragraph" { "" } else { " " }),
    }
}

impl Grid {
    pub(super) fn paste(
        &mut self,
        area: TableArea,
        scope: TableScope,
        mut part: Self,
    ) -> Result<(), EditError> {
        if !self.valid_area(&area) {
            return Err(table_error());
        }
        let (rows, cols) = (part.rows.len(), part.columns.len());
        let (mut top, mut left) = (area.rows.start, area.columns.start);
        let (height, width) = match scope {
            TableScope::Row => (self.rows.len() + rows, self.columns.len().max(cols)),
            TableScope::Column => (self.rows.len().max(rows), self.columns.len() + cols),
            _ => (
                self.rows.len().max(top + rows),
                self.columns.len().max(left + cols),
            ),
        };
        if height
            .checked_mul(width)
            .is_none_or(|size| size > MAX_SLOTS)
        {
            return Err(table_error());
        }
        match scope {
            TableScope::Row => {
                top = self.safe_start(top, false);
                left = 0;
                self.rows.splice(top..top, part.rows);
                self.headers.splice(top..top, part.headers);
                let existing = self.columns.len();
                for (dest, src) in self.columns.iter_mut().zip(&part.columns) {
                    if dest.width.is_null() {
                        dest.width = src.width.clone();
                    }
                }
                self.columns.extend(part.columns.drain(..).skip(existing));
                for cell in &mut self.cells {
                    if cell.rows.start >= top {
                        cell.rows = cell.rows.start + rows..cell.rows.end + rows;
                    }
                }
            }
            TableScope::Column => {
                left = self.safe_start(left, true);
                top = 0;
                self.columns.splice(left..left, part.columns);
                for cell in &mut self.cells {
                    if cell.columns.start >= left {
                        cell.columns = cell.columns.start + cols..cell.columns.end + cols;
                    }
                }
            }
            _ => {
                let target = TableArea {
                    rows: top..top + rows,
                    columns: left..left + cols,
                };
                // Split only existing cells cut by the incoming rectangle.
                let split: Vec<_> = self
                    .cells
                    .iter()
                    .filter(|cell| {
                        cell.intersects(&target)
                            && !(target.rows.start <= cell.rows.start
                                && target.rows.end >= cell.rows.end
                                && target.columns.start <= cell.columns.start
                                && target.columns.end >= cell.columns.end)
                    })
                    .map(|cell| (cell.rows.start, cell.columns.start))
                    .collect();
                for (row, column) in split {
                    self.split(row, column)?;
                }
                self.cells.retain(|cell| !cell.intersects(&target));
            }
        }
        self.rows
            .resize_with(height, || markdown::node("tableRow", vec![]));
        self.headers.resize(height, false);
        self.columns.resize_with(width, Column::default);
        for mut cell in part.cells {
            cell.rows = cell.rows.start + top..cell.rows.end + top;
            cell.columns = cell.columns.start + left..cell.columns.end + left;
            set_widths(&mut cell.node, &self.columns[cell.columns.clone()]);
            self.cells.push(cell);
        }
        Ok(())
    }

    fn safe_start(&self, boundary: usize, column: bool) -> usize {
        let end = if column {
            self.columns.len()
        } else {
            self.rows.len()
        };
        let mut cuts = vec![true; end + 1];
        for cell in &self.cells {
            let span = if column { &cell.columns } else { &cell.rows };
            cuts[span.start + 1..span.end].fill(false);
        }
        (0..=boundary).rev().find(|&i| cuts[i]).unwrap_or(0)
    }
}
