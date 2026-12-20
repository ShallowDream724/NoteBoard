//! The source diff owns navigation. These two read-only views only project its
//! current byte ranges, so switching modes keeps the same change selected.
use super::{Hunk, Palette, PathBuf, Receiver, TryRecvError, Ui, channel};
use crate::{format::FileFormat, rich::RichView};
use noteboard_document::{Document, Format};
use ropey::Rope;
use std::ops::Range;

enum Load {
    New(Format, [Rope; 2]),
    Waiting(Receiver<[Document; 2]>),
    Ready([Document; 2]),
}

pub(super) struct Preview {
    path: PathBuf,
    load: Load,
    views: [RichView; 2],
    revealed: Option<[Range<usize>; 2]>,
}

impl Preview {
    pub(super) fn new(path: PathBuf, sources: [&Rope; 2]) -> Option<Box<Self>> {
        let format = FileFormat::for_path(&path).kind.note()?;
        // Keep the rope-only comparison for very large files, especially notes
        // containing embedded images. Both full projections would be retained.
        if sources.iter().map(|s| s.len_bytes()).sum::<usize>() > 4 * 1024 * 1024 {
            return None;
        }
        Some(Box::new(Self {
            path,
            load: Load::New(format, sources.map(Clone::clone)),
            views: std::array::from_fn(|_| RichView::read_only()),
            revealed: None,
        }))
    }

    pub(super) fn show(
        &mut self,
        ui: &mut Ui<'_>,
        p: Palette,
        height: f32,
        split: &mut f32,
        max: f32,
        change: Option<&Hunk>,
    ) -> bool {
        match &self.load {
            Load::New(format, sources) => {
                let (send, recv) = channel();
                let wake = ui.waker();
                let format = *format;
                let sources = sources.clone();
                std::thread::spawn(move || {
                    let docs = sources.map(|s| Document::open(format, &s.to_string()));
                    let _ = send.send(docs);
                    wake.wake();
                });
                self.load = Load::Waiting(recv);
            }
            Load::Waiting(recv) => match recv.try_recv() {
                Ok(docs) => self.load = Load::Ready(docs),
                Err(TryRecvError::Empty) => {}
                Err(TryRecvError::Disconnected) => return false,
            },
            Load::Ready(_) => {}
        }
        let Load::Ready(docs) = &self.load else {
            ui.row().h(height).w_fill().center().children(|ui| {
                ui.spinner().size(18);
            });
            return true;
        };
        let ranges: [_; 2] = std::array::from_fn(|i| {
            change.and_then(|h| docs[i].blocks_for_file_range(h.bytes[i].clone()))
        });
        if change.is_some()
            && ranges
                .iter()
                .all(|r| r.as_ref().is_none_or(Range::is_empty))
        {
            return false;
        }
        let navigate = self.revealed.as_ref() != change.map(|h| &h.bytes);
        if navigate {
            self.revealed = change.map(|h| h.bytes.clone());
        }
        let [left, right] = &mut self.views;
        let side = |ui: &mut Ui<'_>, index: usize, view: &mut RichView| {
            let doc = &docs[index];
            let range = ranges[index].clone().unwrap_or_default();
            let title = ["外部更新后的内容", "当前编辑内容"][index];
            let tint = if index == 0 { 0x38966e } else { 0xcb8534 };
            if navigate
                && let Some(block) = doc
                    .block_slice()
                    .get(range.start)
                    .or_else(|| doc.block_slice().last())
            {
                view.scroll_to_source(block.range.start);
            }
            ui.column().w_fill().h(height).children(|ui| {
                ui.row()
                    .w_fill()
                    .h(32.)
                    .px(10)
                    .items_center()
                    .bg(p.bar)
                    .children(|ui| {
                        ui.text(title).text_sm().font_semibold().truncate();
                        if change.is_some() && range.is_empty() {
                            ui.spacer();
                            ui.text("此处无对应内容").text_sm().muted().truncate();
                        }
                    });
                view.compare_blocks(
                    range,
                    cpui::Color::hex(tint).alpha(if p.dark { 0.25 } else { 0.13 }),
                );
                view.show(
                    ui,
                    doc,
                    doc.revision(),
                    0,
                    0,
                    p,
                    (height - 32.).max(1.),
                    Some(&self.path),
                );
            });
        };
        ui.row().w_fill().h(height).children(|ui| {
            ui.resizable(split)
                .min(110)
                .max(max)
                .first(|ui| ui.key("external-layout", |ui| side(ui, 0, left)))
                .second(|ui| ui.key("editing-layout", |ui| side(ui, 1, right)));
        });
        true
    }
}
