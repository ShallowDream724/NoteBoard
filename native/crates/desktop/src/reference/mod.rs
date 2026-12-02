use crate::{
    Palette,
    file_preview::FilePreview,
    format::FileKind,
    rich::{RichAction, RichView},
    tab::{Tab, TabContent, TabId},
};
use cpui::{IconName, Sizing, Style, Ui};
use ropey::Rope;
use std::collections::VecDeque;

#[cfg(test)]
mod tests;

const HISTORY: usize = 24;
const HEADER: f32 = 36.;
const IMAGE_TOOLS: f32 = 33.;

pub(crate) struct ReferencePane {
    target: Option<TabId>,
    width: f32,
    media: Option<FilePreview>,
    recent: VecDeque<(TabId, FilePreview)>,
    note: Option<Box<RichView>>,
    retry: Option<TabId>,
    link: Option<String>,
}

impl Default for ReferencePane {
    fn default() -> Self {
        Self {
            target: None,
            width: 370.,
            media: None,
            recent: VecDeque::new(),
            note: None,
            retry: None,
            link: None,
        }
    }
}

impl ReferencePane {
    pub(crate) fn supports(tab: &Tab) -> bool {
        if tab.parked {
            return false;
        }
        match tab.format.kind {
            FileKind::Markdown
            | FileKind::NoteBoard
            | FileKind::Source
            | FileKind::Delimited
            | FileKind::Html => true,
            FileKind::External => tab.path.as_deref().and_then(FilePreview::open).is_some(),
            _ => false,
        }
    }

    pub(crate) fn active(&self) -> Option<TabId> {
        self.target
    }

    pub(crate) fn open(&mut self, id: TabId) {
        if self.target == Some(id) {
            return;
        }
        self.close();
        self.target = Some(id);
        if let Some(index) = self.recent.iter().position(|(tab, _)| *tab == id) {
            self.media = self.recent.remove(index).map(|(_, preview)| preview);
        }
    }

    pub(crate) fn close(&mut self) {
        let target = self.target.take();
        if let (Some(id), Some(mut preview)) = (target, self.media.take()) {
            preview.suspend();
            self.recent.push_back((id, preview));
            if self.recent.len() > HISTORY {
                self.recent.pop_front();
            }
        }
        self.note = None;
        self.retry = None;
        self.link = None;
    }

    pub(crate) fn forget(&mut self, id: TabId) {
        if self.target == Some(id) {
            self.close();
        }
        self.recent.retain(|(tab, _)| *tab != id);
    }

    pub(crate) fn width(&self) -> f32 {
        self.width
    }

    pub(crate) fn set_width(&mut self, width: f32) {
        self.width = width;
    }

    pub(crate) fn take_retry(&mut self) -> Option<TabId> {
        self.retry.take()
    }

    pub(crate) fn take_link(&mut self) -> Option<String> {
        self.link.take()
    }

    pub(crate) fn scroll_to_source(&mut self, offset: usize) {
        if let Some(view) = &mut self.note {
            view.scroll_to_source(offset);
        }
    }

    /// Pass the loaded tab after its note model has synchronized with the current source.
    /// Returns true when the user closes the pane.
    pub(crate) fn ui(
        &mut self,
        ui: &mut Ui<'_>,
        tab: &Tab,
        width: f32,
        height: f32,
        palette: Palette,
    ) -> bool {
        if self.target != Some(tab.id) || !Self::supports(tab) {
            return true;
        }
        ui.key(("reference", tab.id), |ui| {
            ui.container(Style::column().size(width, height).overflow_hidden())
                .children(|ui| {
                    let close = self.header(ui, tab, palette);
                    if close {
                        return true;
                    }
                    let body = (height - HEADER).max(1.);
                    if tab.format.kind == FileKind::External {
                        self.show_media(ui, tab, width, body);
                    } else {
                        self.show_text(ui, tab, body, palette);
                    }
                    false
                })
        })
    }

    fn header(&self, ui: &mut Ui<'_>, tab: &Tab, palette: Palette) -> bool {
        ui.row()
            .w_fill()
            .h(HEADER)
            .px(8.)
            .gap(7.)
            .items_center()
            .bg(palette.sidebar)
            .children(|ui| {
                ui.icon(tab.format.kind.icon())
                    .size(15)
                    .text_color(palette.muted);
                ui.text(&tab.title)
                    .font_semibold()
                    .w(Sizing::FILL)
                    .truncate()
                    .tooltip(
                        tab.path
                            .as_ref()
                            .map_or(tab.title.as_str().into(), |path| path.to_string_lossy()),
                    );
                ui.text("只读").text_sm().muted();
                ui.button("")
                    .icon(IconName::Close)
                    .ghost()
                    .small()
                    .aria_label("关闭右侧预览")
                    .tooltip("关闭右侧预览")
                    .clicked()
            })
    }

    fn show_media(&mut self, ui: &mut Ui<'_>, tab: &Tab, width: f32, height: f32) {
        let Some(path) = &tab.path else { return };
        if self
            .media
            .as_ref()
            .is_none_or(|preview| preview.path() != path)
        {
            self.media = FilePreview::open(path);
        }
        let Some(preview) = &mut self.media else {
            return;
        };
        let image = preview.is_image();
        let body = if image {
            (height - IMAGE_TOOLS).max(1.)
        } else {
            height
        };
        preview.ui_in(ui, width, body);
        if image {
            ui.row()
                .h(IMAGE_TOOLS)
                .w_fill()
                .px(6.)
                .items_center()
                .gap(4.)
                .children(|ui| {
                    if ui
                        .button("")
                        .icon(IconName::Minus)
                        .ghost()
                        .small()
                        .aria_label("缩小")
                        .clicked()
                    {
                        preview.zoom_by(1. / 1.25);
                        ui.request_repaint();
                    }
                    if ui
                        .button("")
                        .icon(IconName::Plus)
                        .ghost()
                        .small()
                        .aria_label("放大")
                        .clicked()
                    {
                        preview.zoom_by(1.25);
                        ui.request_repaint();
                    }
                    if ui
                        .button("适应")
                        .ghost()
                        .small()
                        .aria_label("适应窗口")
                        .clicked()
                    {
                        preview.reset_zoom();
                        ui.request_repaint();
                    }
                    ui.text(preview.status_text())
                        .text_sm()
                        .muted()
                        .w(Sizing::FILL)
                        .truncate();
                });
        }
    }

    fn show_text(&mut self, ui: &mut Ui<'_>, tab: &Tab, height: f32, palette: Palette) {
        match &tab.content {
            TabContent::Comparison(_) => {
                ui.text("请在文本对比标签中查看。").muted();
            }
            TabContent::Dormant | TabContent::Loading => {
                self.note = None;
                ui.text("正在加载预览…").muted();
            }
            TabContent::Failed(error) => {
                ui.text(error);
                if ui.button("重试").outline().clicked() {
                    self.retry = Some(tab.id);
                }
            }
            TabContent::Ready(loaded) => {
                let version = loaded.source.revision();
                if let Some(note) = &loaded.note {
                    let view = self
                        .note
                        .get_or_insert_with(|| Box::new(RichView::read_only()));
                    if let Some(RichAction::FollowLink(href)) = view.show(
                        ui,
                        &note.document,
                        version,
                        0,
                        0,
                        palette,
                        height,
                        tab.resource_path(),
                    ) {
                        self.link = Some(href);
                    }
                } else {
                    show_source(ui, loaded.source.text_rope(), height);
                }
            }
        }
    }
}

fn show_source(ui: &mut Ui<'_>, text: &Rope, height: f32) {
    let response = ui
        .list(text.len_lines())
        .row_height(23.)
        .w(Sizing::FILL)
        .h(height)
        .show(|ui, i| {
            let line = text.line(i);
            // Limit shaping in the viewport for minified single-line buffers.
            let text: String = line.chars().take(1000).collect();
            ui.row().w_fill().px(10.).children(|ui| {
                ui.text(text.trim_end_matches(['\r', '\n']))
                    .mono()
                    .w(Sizing::FILL)
                    .truncate()
                    .selectable();
            });
        });
    ui.context_menu(&response).children(|ui| {
        if ui.menu_item("复制正文").clicked() {
            ui.copy_text(text);
        }
    });
}
