use cpui::{Sizing, Ui};
use noteboard_office::{DelimitedTable, Delimiter, column_label, parse_address};
use std::{ops::Range, sync::mpsc};

mod grid;

use grid::Grid;

pub(crate) struct DelimitedPreview {
    delimiter: Delimiter,
    revision: Option<u64>,
    load: Load,
    grid: Grid,
    selection: Option<(usize, usize)>,
    detail: Option<CellDetail>,
    address: String,
    address_error: Option<&'static str>,
}

enum Load {
    Idle,
    Reading(mpsc::Receiver<Result<DelimitedTable, String>>),
    Ready(DelimitedTable),
    Failed(String),
}

struct CellDetail {
    value: String,
    missing: bool,
    copied: bool,
    pages: Vec<Range<usize>>,
    page: usize,
    visible: String,
}

impl DelimitedPreview {
    pub(crate) fn new(delimiter: Delimiter) -> Self {
        Self {
            delimiter,
            revision: None,
            load: Load::Idle,
            grid: Grid::default(),
            selection: None,
            detail: None,
            address: String::new(),
            address_error: None,
        }
    }

    pub(crate) fn suspend(&mut self) {
        self.revision = None;
        self.load = Load::Idle;
        self.detail = None;
        self.grid.invalidate();
    }

    pub(crate) fn ui(
        &mut self,
        ui: &mut Ui<'_>,
        height: f32,
        revision: u64,
        snapshot: impl FnOnce() -> String,
    ) {
        if self.revision != Some(revision) {
            self.revision = Some(revision);
            self.grid.invalidate();
            self.address_error = None;
            self.detail = None;
            self.load = start_indexing(self.delimiter, snapshot(), ui);
        }
        if let Load::Reading(reader) = &self.load {
            match reader.try_recv() {
                Ok(Ok(table)) => self.load = Load::Ready(table),
                Ok(Err(error)) => self.load = Load::Failed(error),
                Err(mpsc::TryRecvError::Empty) => {}
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.load = Load::Failed("无法打开表格视图。请查看源码。".into());
                }
            }
        }
        let table = match &self.load {
            Load::Ready(table) => table,
            Load::Failed(error) => {
                ui.text(error);
                return;
            }
            _ => {
                ui.text("正在打开表格…").muted();
                return;
            }
        };
        let summary = table.summary();
        if self.detail.is_none()
            && let Some((row, column)) = self.selection
        {
            self.detail = CellDetail::new(table, row, column);
            if self.detail.is_none() {
                self.selection = None;
            }
        }
        let mut jump = None;
        ui.row()
            .w_fill()
            .h(40.)
            .px(10.)
            .gap(8.)
            .items_center()
            .children(|ui| {
                ui.text(format_args!("{} 行 · {} 列", summary.rows, summary.columns))
                    .muted();
                if summary.ragged_rows > 0 {
                    ui.text("各行列数不同").muted();
                }
                if summary.rows > 0 {
                    let input = ui
                        .text_input(&mut self.address)
                        .placeholder("A1")
                        .aria_label("单元格位置")
                        .max_length(16)
                        .w(105.)
                        .small()
                        .response();
                    if input.changed() {
                        self.address_error = None;
                    }
                    if ui.button("定位").small().clicked() || input.submitted() {
                        match parse_address(&self.address) {
                            Some((row, column))
                                if row < summary.rows && column < summary.columns =>
                            {
                                jump = Some((row, column));
                                self.address_error = None;
                            }
                            Some(_) => self.address_error = Some("位置超出表格范围。"),
                            None => self.address_error = Some("请输入 A1 这样的单元格位置。"),
                        }
                    }
                }
            });
        let error_height = if let Some(error) = self.address_error {
            ui.row().w_fill().h(24.).px(10.).children(|ui| {
                ui.text(error);
            });
            24.
        } else {
            0.
        };
        if summary.rows == 0 {
            ui.text("文件为空").muted();
            return;
        }
        let detail_height = if self.detail.is_some() || jump.is_some() {
            (height * 0.32).clamp(55., 132.)
        } else {
            0.
        };
        let grid_height = (height - 40. - error_height - detail_height).max(1.);
        let previous = self.selection;
        self.selection = self.grid.ui(ui, table, grid_height, previous, jump);
        if self.selection != previous {
            self.address_error = None;
            self.detail = self.selection.and_then(|(row, column)| {
                self.address =
                    format!("{}{row_number}", column_label(column), row_number = row + 1);
                CellDetail::new(table, row, column)
            });
            if detail_height == 0. {
                self.grid.reveal_next_frame(self.selection);
            }
            ui.request_repaint();
        }
        if detail_height > 0.
            && let (Some((row, column)), Some(detail)) = (self.selection, &mut self.detail)
        {
            let mut close = false;
            ui.column()
                .w_fill()
                .h(detail_height.max(55.))
                .px(10.)
                .children(|ui| {
                    ui.row()
                        .w_fill()
                        .h(32.)
                        .gap(8.)
                        .items_center()
                        .children(|ui| {
                            ui.text(format_args!("{}{}", column_label(column), row + 1))
                                .font_semibold();
                            if let Some(line) = table.source_line(row) {
                                ui.text(format_args!("源码第 {line} 行")).muted();
                            }
                            close = ui.button("关闭").small().clicked();
                            let label = if detail.copied { "已复制" } else { "复制" };
                            if ui
                                .button(label)
                                .aria_label("复制单元格完整内容")
                                .small()
                                .disabled(detail.missing)
                                .clicked()
                            {
                                ui.copy_text(&detail.value);
                                detail.copied = true;
                            }
                            if detail.pages.len() > 1 {
                                detail.paging_ui(ui);
                            }
                        });
                    if detail.missing {
                        ui.text("此行没有该列").muted();
                    } else {
                        let lines = ((detail_height - 40.).max(16.) / 18.) as u32;
                        ui.textarea(&mut detail.visible)
                            .multiline(lines.max(1))
                            .read_only()
                            .aria_label("单元格内容")
                            .w(Sizing::FILL);
                    }
                });
            if close {
                self.selection = None;
                self.detail = None;
                self.grid.focus_next_frame();
                ui.request_repaint();
            }
        }
    }
}

fn start_indexing(delimiter: Delimiter, text: String, ui: &Ui<'_>) -> Load {
    let (send, receive) = mpsc::channel();
    let wake = ui.waker();
    let worker = std::thread::Builder::new()
        .name("NoteBoard delimited".into())
        .spawn(move || {
            let result = DelimitedTable::open(text, delimiter).map_err(|error| error.to_string());
            if send.send(result).is_ok() {
                wake.wake();
            }
        });
    match worker {
        Ok(_) => Load::Reading(receive),
        Err(error) => Load::Failed(format!("无法打开表格视图：{error}")),
    }
}

impl CellDetail {
    fn new(table: &DelimitedTable, row: usize, column: usize) -> Option<Self> {
        let cell = table.cell(row, column)?;
        let value = cell.text.into_owned();
        let mut pages = Vec::new();
        let mut start = 0;
        // Limit text shaping for unusually large fields while keeping every byte available.
        while start < value.len() {
            let mut end = (start + 8 * 1024).min(value.len());
            while !value.is_char_boundary(end) {
                end -= 1;
            }
            if value.as_bytes().get(end) == Some(&b'\n') && value.as_bytes()[end - 1] == b'\r' {
                end += 1;
            }
            pages.push(start..end);
            start = end;
        }
        let visible = pages
            .first()
            .map_or("", |range| &value[range.clone()])
            .to_owned();
        Some(Self {
            value,
            missing: cell.missing,
            copied: false,
            pages,
            page: 0,
            visible,
        })
    }

    fn paging_ui(&mut self, ui: &mut Ui<'_>) {
        let page = self.page;
        if ui.button("上一段").small().disabled(page == 0).clicked() {
            self.page -= 1;
        }
        ui.text(format_args!("{} / {}", page + 1, self.pages.len()))
            .muted();
        if ui
            .button("下一段")
            .small()
            .disabled(page + 1 == self.pages.len())
            .clicked()
        {
            self.page += 1;
        }
        if self.page != page {
            self.visible = self.value[self.pages[self.page].clone()].to_owned();
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::source::SourceEditor;
    use noteboard_workspace::open_text;
    use std::fs;

    #[test]
    fn csv_source_edit_preserves_bom_mixed_endings_and_conflicting_disk_bytes() {
        let temporary = tempfile::tempdir().unwrap();
        let path = temporary.path().join("records.csv");
        let original = "\u{feff}Name,Value\r\nA,\"first\nsecond\"\r\nB,tail\r".as_bytes();
        fs::write(&path, original).unwrap();
        let (mut file, text) = open_text(&path).unwrap();
        let mut source = SourceEditor::new(&text);
        let tail = text.find("tail").unwrap();
        assert!(source.replace(tail..tail + 4, "新"));
        file.save(&source.text()).unwrap();
        assert_eq!(
            fs::read(&path).unwrap(),
            "\u{feff}Name,Value\r\nA,\"first\nsecond\"\r\nB,新\r".as_bytes()
        );
        fs::write(&path, b"external,version\r\n").unwrap();
        assert!(file.save(&source.text()).is_err());
        assert_eq!(fs::read(&path).unwrap(), b"external,version\r\n");
        assert!(source.text().contains("B,新"));
    }
}
