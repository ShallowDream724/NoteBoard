mod diff;
mod formatted;

use crate::{
    Palette,
    source::{Presentation, SourceEditor},
};
use cpui::{Color, FileDialog, IconName, Ui};
use diff::Hunk;
use std::{
    path::PathBuf,
    sync::mpsc::{Receiver, TryRecvError, channel},
};

const PICKERS: [&str; 2] = ["comparison-left-file", "comparison-right-file"];
const SIDES: [&str; 2] = ["左侧", "右侧"];
const WORKER_BYTES: usize = 128 * 1024;

type ReadResult = Result<String, String>;
type DifferenceResult = ([u64; 2], Vec<Hunk>);

struct Read {
    path: PathBuf,
    revision: u64,
    result: Receiver<ReadResult>,
}

struct Side {
    editor: SourceEditor,
    name: String,
    pending: Option<Read>,
}

impl Side {
    fn new(soft_wrap: bool) -> Self {
        let mut editor = SourceEditor::new("");
        editor.set_language("text");
        editor.set_soft_wrap(soft_wrap);
        Self {
            editor,
            name: String::new(),
            pending: None,
        }
    }

    fn select_file(&mut self, ui: &Ui<'_>, path: PathBuf) {
        let (send, result) = channel();
        let file = path.clone();
        let wake = ui.waker();
        std::thread::spawn(move || {
            let read = noteboard_workspace::open_text(&file)
                .map(|(_, text)| text)
                .map_err(|error| error.to_string());
            let _ = send.send(read);
            wake.wake();
        });
        self.pending = Some(Read {
            path,
            revision: self.editor.revision(),
            result,
        });
    }

    fn finish_reading(&mut self) -> Option<Result<(), String>> {
        let result = match self.pending.as_ref()?.result.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Empty) => return None,
            Err(TryRecvError::Disconnected) => Err("读取线程已退出。".into()),
        };
        let read = self.pending.take().unwrap();
        match result {
            Ok(text) if self.editor.revision() == read.revision => {
                self.editor
                    .replace(0..self.editor.text_rope().len_bytes(), &text);
                self.name = read
                    .path
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned();
                Some(Ok(()))
            }
            Ok(_) => Some(Err("读取期间此侧已编辑，保留当前内容。".into())),
            Err(error) => Some(Err(format!("无法读取 {}：{error}", read.path.display()))),
        }
    }
}

pub(crate) struct Comparison {
    sides: [Side; 2],
    hunks: Vec<Hunk>,
    revision: Option<[u64; 2]>,
    pending: Option<Receiver<DifferenceResult>>,
    current: usize,
    active: usize,
    focus: Option<usize>,
    split: Option<f32>,
    soft_wrap: bool,
    fold: bool,
    error: Option<String>,
    dark: Option<bool>,
    frozen: bool,
    target: Option<crate::app::ConflictTarget>,
    formatted: Option<Box<formatted::Preview>>,
    show_formatted: bool,
    reveal_loaded_difference: bool,
}

impl Comparison {
    pub(crate) fn new(soft_wrap: bool) -> Self {
        Self {
            sides: std::array::from_fn(|_| Side::new(soft_wrap)),
            hunks: Vec::new(),
            revision: None,
            pending: None,
            current: 0,
            active: 0,
            focus: None,
            split: None,
            soft_wrap,
            fold: false,
            error: None,
            dark: None,
            frozen: false,
            target: None,
            formatted: None,
            show_formatted: false,
            reveal_loaded_difference: false,
        }
    }

    pub(crate) fn external_target(&self) -> Option<crate::app::ConflictTarget> {
        self.target
    }

    pub(crate) fn frozen(
        target: crate::app::ConflictTarget, path: Option<PathBuf>,
        disk: ropey::Rope, current: ropey::Rope, soft_wrap: bool,
    ) -> Self {
        let mut comparison = Self::new(soft_wrap);
        comparison.target = Some(target);
        comparison.reveal_loaded_difference = true;
        comparison.formatted = path.and_then(|path| formatted::Preview::new(path, [&disk, &current]));
        comparison.show_formatted = comparison.formatted.is_some();
        for ((side, source), name) in comparison
            .sides
            .iter_mut()
            .zip([disk, current])
            .zip(["外部更新后的内容", "当前编辑内容"])
        {
            side.editor = SourceEditor::read_only_rope(source, "text");
            side.editor.set_soft_wrap(soft_wrap);
            side.name = name.into();
        }
        comparison.frozen = true;
        comparison
    }

    pub(crate) fn history(&mut self, redo: bool) {
        if self.frozen {
            return;
        }
        let editor = &mut self.sides[self.active].editor;
        if redo {
            editor.redo();
        } else {
            editor.undo();
        }
        self.focus = Some(self.active);
    }

    pub(crate) fn show(
        &mut self,
        ui: &mut Ui<'_>,
        palette: Palette,
        width: f32,
        height: f32,
        presentation: Presentation,
        bindings: &crate::preferences::Bindings,
        focus: bool,
    ) {
        for side in 0..2 {
            if let Some(path) = ui
                .file_dialog_result(PICKERS[side])
                .and_then(|paths| paths.first())
                .cloned()
            {
                self.sides[side].select_file(ui, path);
                self.error = None;
            }
            match self.sides[side].finish_reading() {
                Some(Ok(())) => self.reveal_loaded_difference = true,
                Some(Err(error)) => self.error = Some(error),
                None => {}
            }
        }
        self.refresh(ui, palette.dark);
        if self.dark != Some(palette.dark) {
            self.decorate(palette.dark);
        }
        let mut toolbar_height = 38.0;
        ui.row()
            .w_fill()
            .h(toolbar_height)
            .px(8)
            .gap(4)
            .items_center()
            .bg(palette.bar)
            .children(|ui| {
                if !self.frozen && icon(ui, IconName::ArrowLeftRight, "交换两侧内容", false) {
                    self.sides.swap(0, 1);
                    self.revision = None;
                    self.pending = None;
                    self.current = 0;
                }
                if icon(
                    ui,
                    IconName::ChevronUp,
                    "上一处差异",
                    self.current == 0 || self.hunks.is_empty(),
                ) {
                    self.current = self.current.saturating_sub(1);
                    self.reveal();
                }
                if icon(
                    ui,
                    IconName::ChevronDown,
                    "下一处差异",
                    self.current + 1 >= self.hunks.len(),
                ) {
                    self.current += 1;
                    self.reveal();
                }
                let count = if self.pending.is_some() {
                    "计算差异…".into()
                } else if self.hunks.is_empty() {
                    "无差异".into()
                } else {
                    format!("{} / {} 处差异", self.current + 1, self.hunks.len())
                };
                ui.text(count).text_sm().muted();
                ui.spacer();
                if self.formatted.is_some() {
                    if ui.button(if self.show_formatted { "查看源码" } else { "查看排版" })
                        .outline().small().clicked() {
                        self.show_formatted = !self.show_formatted;
                        self.reveal();
                    }
                    if self.show_formatted { return; }
                }
                if !self.frozen && icon(
                    ui,
                    IconName::ArrowLeft,
                    "左侧采用右侧差异",
                    self.hunks.is_empty() || self.frozen,
                ) {
                    self.adopt(0);
                }
                if !self.frozen && icon(
                    ui,
                    IconName::ArrowRight,
                    "右侧采用左侧差异",
                    self.hunks.is_empty() || self.frozen,
                ) {
                    self.adopt(1);
                }
                if ui.button("折叠相同行").ghost().small().clicked() {
                    self.fold = !self.fold;
                    self.decorate(palette.dark);
                }
                if ui.button("自动换行").ghost().small().clicked() {
                    self.soft_wrap = !self.soft_wrap;
                    for side in &mut self.sides {
                        side.editor.set_soft_wrap(self.soft_wrap);
                    }
                }
            });
        if let Some(error) = &self.error {
            ui.row().h(28.0).px(8).items_center().children(|ui| {
                ui.text(error).text_sm().muted().truncate();
            });
            toolbar_height += 28.0;
        }
        let viewport = (height - toolbar_height).max(1.0);
        let focus_side = self.focus.take().or(focus.then_some(self.active));
        let max = (width - 110.0).max(112.0);
        let mut split = self.split.unwrap_or(width * 0.5).clamp(110.0, max);
        if self.show_formatted && let Some(preview) = &mut self.formatted {
            if !preview.show(ui, palette, viewport, &mut split, max, self.hunks.get(self.current)) {
                self.show_formatted = false;
                self.formatted = None;
                ui.request_repaint();
            }
            self.split = Some(split);
            return;
        }
        let left_width = split;
        let right_width = (width - left_width - 5.0).max(1.0);
        let frozen = self.frozen;
        let before = self
            .sides
            .each_ref()
            .map(|side| side.editor.comparison_top_line());
        let [left, right] = &mut self.sides;
        ui.row().w_fill().h(viewport).children(|ui| {
            ui.resizable(&mut split)
                .min(110)
                .max(max)
                .first(|ui| {
                    show_side(
                        ui,
                        left,
                        0,
                        palette,
                        left_width,
                        viewport,
                        presentation,
                        bindings,
                        focus_side == Some(0),
                        frozen,
                    )
                })
                .second(|ui| {
                    show_side(
                        ui,
                        right,
                        1,
                        palette,
                        right_width,
                        viewport,
                        presentation,
                        bindings,
                        focus_side == Some(1),
                        frozen,
                    )
                });
        });
        self.split = Some(split);
        if left.editor.comparison_focused() {
            self.active = 0;
        } else if right.editor.comparison_focused() {
            self.active = 1;
        }
        let after = self
            .sides
            .each_ref()
            .map(|side| side.editor.comparison_top_line());
        let moved = [before[0] != after[0], before[1] != after[1]];
        if focus_side.is_none() && self.revision == Some(self.versions()) && moved[0] != moved[1] {
            let side = usize::from(moved[1]);
            let destination = diff::opposite_line(&self.hunks, side, after[side]);
            self.sides[1 - side]
                .editor
                .comparison_scroll_to(destination);
            ui.request_repaint();
        }
        if self.pending.is_none() && self.revision != Some(self.versions()) {
            ui.request_repaint();
        }
    }

    fn versions(&self) -> [u64; 2] {
        std::array::from_fn(|index| self.sides[index].editor.revision())
    }

    fn refresh(&mut self, ui: &Ui<'_>, dark: bool) {
        let revision = self.versions();
        if let Some(pending) = &self.pending {
            match pending.try_recv() {
                Ok((finished, hunks)) => {
                    self.pending = None;
                    if finished == revision {
                        self.new_hunks(finished, hunks, dark);
                    }
                }
                Err(TryRecvError::Empty) => return,
                Err(TryRecvError::Disconnected) => self.pending = None,
            }
        }
        if self.revision == Some(revision) {
            return;
        }
        let left = self.sides[0].editor.text_rope();
        let right = self.sides[1].editor.text_rope();
        if left.len_bytes() + right.len_bytes() <= WORKER_BYTES {
            let hunks = diff::compare(&left.to_string(), &right.to_string());
            self.new_hunks(revision, hunks, dark);
        } else {
            let (left, right) = (left.clone(), right.clone());
            let (send, result) = channel();
            let wake = ui.waker();
            std::thread::spawn(move || {
                let hunks = diff::compare(&left.to_string(), &right.to_string());
                let _ = send.send((revision, hunks));
                wake.wake();
            });
            self.pending = Some(result);
            self.revision = None;
            self.hunks.clear();
            self.decorate(dark);
        }
    }

    fn new_hunks(&mut self, revision: [u64; 2], hunks: Vec<Hunk>, dark: bool) {
        self.revision = Some(revision);
        self.hunks = hunks;
        self.current = self.current.min(self.hunks.len().saturating_sub(1));
        self.decorate(dark);
        if std::mem::take(&mut self.reveal_loaded_difference) {
            self.current = 0;
            self.reveal();
        }
    }

    fn decorate(&mut self, dark: bool) {
        self.dark = Some(dark);
        let colors = if dark {
            [0x592b37, 0x254638]
        } else {
            [0xffe5e9, 0xe2f5e6]
        };
        for (index, side) in self.sides.iter_mut().enumerate() {
            let changed = self
                .hunks
                .iter()
                .filter_map(|hunk| {
                    let range = hunk.lines[index].clone();
                    (!range.is_empty()).then_some(range)
                })
                .collect();
            let folds = if self.fold && self.revision.is_some() {
                diff::unchanged_folds(&self.hunks, index, side.editor.text_rope().len_lines())
            } else {
                Vec::new()
            };
            side.editor
                .set_comparison_rows(changed, Color::hex(colors[index]), folds);
        }
    }

    fn reveal(&mut self) {
        if let Some(hunk) = self.hunks.get(self.current) {
            for (side, range) in self.sides.iter_mut().zip(hunk.bytes.clone()) {
                side.editor.select_range(range);
            }
            self.focus = Some(self.active);
        }
    }

    fn adopt(&mut self, target: usize) {
        if self.revision != Some(self.versions()) {
            return;
        }
        let Some(change) = self.hunks.get(self.current) else {
            return;
        };
        let source = 1 - target;
        let text = self.sides[source]
            .editor
            .text_rope()
            .byte_slice(change.bytes[source].clone())
            .to_string();
        self.sides[target]
            .editor
            .replace(change.bytes[target].clone(), &text);
        self.active = target;
        self.focus = Some(target);
    }
}

fn show_side(
    ui: &mut Ui<'_>,
    side: &mut Side,
    index: usize,
    palette: Palette,
    width: f32,
    height: f32,
    presentation: Presentation,
    bindings: &crate::preferences::Bindings,
    focus: bool,
    frozen: bool,
) {
    ui.column().w(width).children(|ui| {
        ui.row()
            .w_fill()
            .h(36.0)
            .px(6)
            .gap(4)
            .items_center()
            .bg(palette.bar)
            .children(|ui| {
                if !frozen
                    && ui
                        .button(format!("{}打开文件", SIDES[index]))
                        .small()
                        .outline()
                        .icon(IconName::FolderOpen)
                        .clicked()
                {
                    ui.show_file_dialog(PICKERS[index], FileDialog::open_file());
                }
                if icon(
                    ui,
                    IconName::Copy,
                    if index == 0 {
                        "复制左侧全文"
                    } else {
                        "复制右侧全文"
                    },
                    false,
                ) {
                    ui.copy_text(side.editor.text());
                }
                if !frozen
                    && icon(
                        ui,
                        IconName::Trash,
                        if index == 0 {
                            "清空左侧内容"
                        } else {
                            "清空右侧内容"
                        },
                        false,
                    )
                {
                    side.editor
                        .replace(0..side.editor.text_rope().len_bytes(), "");
                    side.name.clear();
                    side.pending = None;
                }
                if side.pending.is_some() {
                    ui.spinner().size(14);
                }
                if !side.name.is_empty() {
                    ui.text(&side.name).text_sm().truncate().w_fill();
                }
            });
        side.editor.configure(presentation);
        side.editor.set_shortcuts(bindings, false);
        side.editor
            .show(ui, palette, width, (height - 36.0).max(1.0), focus);
    });
}

fn icon(ui: &mut Ui<'_>, icon: IconName, label: &str, disabled: bool) -> bool {
    ui.button(label)
        .icon(icon)
        .icon_only()
        .small()
        .ghost()
        .tooltip(label)
        .disabled(disabled)
        .clicked()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::palette::ThemeName;
    use cpui::{App, Context, Offscreen};
    use std::time::{Duration, Instant};

    struct Tool {
        comparison: Comparison,
        files: Option<[PathBuf; 2]>,
    }

    impl App for Tool {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            if let Some(files) = self.files.take() {
                for (side, path) in self.comparison.sides.iter_mut().zip(files) {
                    side.select_file(ui, path);
                }
            }
            self.comparison.show(
                ui,
                ThemeName::ChenGuang.palette(),
                880.0,
                520.0,
                Presentation::default(),
                &crate::preferences::Bindings::default(),
                false,
            );
        }
    }

    #[test]
    fn comparison_adopts_a_difference_in_memory_without_touching_either_file() {
        let directory = tempfile::tempdir().unwrap();
        let left = directory.path().join("初稿.txt");
        let right = directory.path().join("修改 稿.txt");
        let original = "同一行\r\n左侧正文\r\n末尾";
        let changed = "同一行\r\n右侧正文\r\n末尾";
        std::fs::write(&left, original).unwrap();
        std::fs::write(&right, changed).unwrap();
        let mut tool = Tool {
            comparison: Comparison::new(true),
            files: Some([left.clone(), right.clone()]),
        };
        let mut context = Context::new(ThemeName::ChenGuang.theme());
        let mut surface = Offscreen::new(880.0, 520.0, 1.0).unwrap();
        let deadline = Instant::now() + Duration::from_secs(8);
        while tool
            .comparison
            .sides
            .iter()
            .any(|side| side.name.is_empty())
        {
            context.frame(&mut surface, &mut tool);
            assert!(Instant::now() < deadline, "both files must load");
            std::thread::sleep(Duration::from_millis(3));
        }
        context.frame(&mut surface, &mut tool);
        assert_eq!(tool.comparison.hunks.len(), 1);
        let bounds = context
            .accessibility()
            .nodes
            .iter()
            .find(|(_, node)| node.label() == Some("右侧采用左侧差异"))
            .and_then(|(_, node)| node.bounds())
            .unwrap();
        context.input.pointer = Some((
            ((bounds.x0 + bounds.x1) * 0.5) as f32,
            ((bounds.y0 + bounds.y1) * 0.5) as f32,
        ));
        context.input.pressed = true;
        context.input.down = true;
        context.frame(&mut surface, &mut tool);
        context.input.down = false;
        context.input.released = true;
        context.frame(&mut surface, &mut tool);
        context.frame(&mut surface, &mut tool);
        assert!(tool.comparison.hunks.is_empty());
        assert_eq!(tool.comparison.sides[1].editor.text(), original);
        assert_eq!(std::fs::read_to_string(left).unwrap(), original);
        assert_eq!(std::fs::read_to_string(right).unwrap(), changed);
        tool.comparison.history(false);
        assert_eq!(tool.comparison.sides[1].editor.text(), changed);
    }
}
