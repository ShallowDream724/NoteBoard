mod annotations;
#[cfg(windows)]
pub(crate) mod image_canvas;
mod assets;
mod commands;
mod editing;
mod infographic;
mod diagrams;
mod viewer;
mod inline;
pub(crate) mod links;
mod markers;
mod navigation;
mod numbering;
mod presentation;
mod scroll;
mod selection;
mod table;
pub(crate) mod toolbar;
mod transactions;
mod welcome;
pub(crate) use welcome::first_run_showcase;

use crate::palette::Palette;
pub(crate) use annotations::Target as AnnotationTarget;
pub(crate) use assets::PENDING_BYTES as DIAGRAM_QUEUE_BYTES;
use assets::{Flavor, Key as MediaKey, Preview};
use cpui::{Color, CursorIcon, Font, IconName, Rect, Sizing, Ui};
pub(crate) use diagrams::{DiagramView, standalone_diagram};
pub(crate) use editing::RichAction;
use editing::{FORM_DIALOG, Form};
use noteboard_document::{Block, BlockKind, Document, SemanticAnchor};
pub(crate) use presentation::Presentation;
use serde_json::Value;
use std::{
    hash::{DefaultHasher, Hash, Hasher},
    path::Path,
    sync::{Arc, LazyLock},
};
use syntect::{easy::HighlightLines, highlighting::ThemeSet, parsing::SyntaxSet};
pub(crate) use transactions::handle_rich_action;

const ITEMS_PER_PAGE: usize = 80;

pub(crate) struct RichView {
    presentation: Presentation,
    read_only: bool,
    annotation_body: bool,
    #[cfg(test)]
    test_dpi: Option<u16>,
    version: Option<u64>,
    visible_blocks: Vec<usize>,
    three_line_tables: bool,
    scroll: scroll::Scroll,
    viewer: Option<viewer::Viewer>,
    media_actions: viewer::Actions,
    form: Option<Form>,
    scroll_target: Option<usize>,
    target_end: Option<usize>,
    center: Option<Center>,
    editor: selection::Editor,
    insert: Option<commands::InsertDraft>,
    navigation: navigation::Navigation,
    annotation: Option<annotations::Draft>,
}

struct Center {
    slot: usize,
    anchor: Option<SemanticAnchor>,
    caption_source: Option<usize>,
    pending_head: Option<SemanticAnchor>,
    reveal_disclosure: bool,
    within: Option<f32>,
}

#[derive(Clone, Copy)]
struct Content<'a> {
    #[cfg(windows)]
    edit_images: bool,
    presentation: Presentation,
    read_only: bool,
    dpi: u16,
    palette: Palette,
    path: Option<&'a Path>,
    bookmarks: Option<&'a std::collections::BTreeMap<usize, Vec<navigation::BookmarkMarker>>>,
    three_line_tables: bool,
    viewport: Rect,
}

struct Draw<'a, 'view> {
    content: Content<'a>,
    version: u64,
    index: usize,
    slot: usize,
    block: &'a Block,
    raw: &'a str,
    path: Vec<usize>,
    ordered_level: usize,
    viewer: &'view mut Option<viewer::Viewer>,
    media_actions: &'view mut viewer::Actions,
    form: &'view mut Option<Form>,
    action: &'view mut Option<RichAction>,
    editor: &'view mut selection::Editor,
    disclosures: &'view mut scroll::Disclosures,
    reveal_path: Option<&'view [usize]>,
    caption_source: Option<usize>,
    caption_focus: Option<Rect>,
}

impl RichView {
    pub(crate) fn image_drop_anchor(
        &self,
        point: (f32, f32),
        ui: &Ui<'_>,
    ) -> Option<SemanticAnchor> {
        if self.read_only || self.dialog_open(ui) || self.viewer.is_some() {
            return None;
        }
        self.editor.anchor_on_canvas(point)
    }

    pub fn new() -> Self {
        Self {
            presentation: Presentation::default(),
            read_only: false,
            annotation_body: false,
            #[cfg(test)]
            test_dpi: None,
            version: None,
            visible_blocks: Vec::new(),
            three_line_tables: false,
            scroll: scroll::Scroll::default(),
            viewer: None,
            media_actions: viewer::Actions::default(),
            form: None,
            scroll_target: None,
            target_end: None,
            center: None,
            editor: selection::Editor::default(),
            insert: None,
            navigation: navigation::Navigation::default(),
            annotation: None,
        }
    }

    pub(crate) fn configure(&mut self, presentation: Presentation) {
        self.presentation = presentation;
    }

    pub(crate) fn read_only() -> Self {
        Self {
            read_only: true,
            ..Self::new()
        }
    }

    fn annotation_body() -> Self {
        let mut view = Self {
            annotation_body: true,
            ..Self::new()
        };
        view.editor.set_annotation_body();
        view
    }

    fn device_dpi(&self) -> u16 {
        #[cfg(test)]
        if let Some(dpi) = self.test_dpi {
            return dpi;
        }
        crate::platform::device_dpi()
    }

    pub(crate) fn dialog_open(&self, ui: &Ui<'_>) -> bool {
        self.form.is_some() && ui.is_dialog_open(FORM_DIALOG)
            || self.insert.as_ref().is_some_and(|draft| draft.showing(ui))
            || self
                .annotation
                .as_ref()
                .is_some_and(|draft| draft.showing(ui))
    }

    pub(crate) fn scroll_to_source(&mut self, byte: usize) {
        self.scroll_target = Some(byte);
        self.target_end = None;
        self.viewer = None;
    }

    pub(crate) fn statistics_selection(&self) -> Option<&(SemanticAnchor, SemanticAnchor)> {
        self.editor.selection().filter(|(from, to)| from != to)
    }

    pub(crate) fn transfer_blocked(&self) -> bool {
        self.editor.transfer_blocked()
            || self.form.is_some()
            || self.insert.is_some()
            || self.annotation.is_some()
    }

    pub(crate) fn open_find(&mut self) {
        self.navigation.open_find();
    }

    pub(crate) fn toggle_outline(&mut self, document: &Document) {
        self.navigation
            .command(navigation::NavigationAction::Outline, None, document);
    }

    pub(crate) fn set_shortcuts(&mut self, bindings: &crate::preferences::Bindings) {
        self.editor.bindings = bindings.clone();
        if let Some(annotation) = &mut self.annotation {
            annotation.set_shortcuts(bindings);
        }
    }

    pub(crate) fn open_annotation(
        &mut self,
        document: &Document,
        target: annotations::Target,
    ) -> Result<(), String> {
        if self.annotation_body {
            return Ok(());
        }
        self.annotation = Some(annotations::Draft::new(document, target)?);
        Ok(())
    }

    pub(crate) fn navigate(
        &mut self,
        command: navigation::NavigationAction,
        selection: std::ops::Range<usize>,
        document: &Document,
    ) {
        self.navigation.command(command, Some(selection), document);
    }

    pub(crate) fn restore_selection(
        &mut self,
        version: u64,
        selection: (SemanticAnchor, SemanticAnchor),
    ) {
        self.editor.restore_selection(version, selection);
    }

    pub(crate) fn apply_pending_style(
        &mut self,
        document: &Document,
        head: &SemanticAnchor,
        format: &noteboard_document::RichFormat,
    ) {
        self.editor.apply_style(document, head, format);
    }

    fn authoring_target(
        &self,
        document: &Document,
        head: usize,
    ) -> Option<(SemanticAnchor, SemanticAnchor)> {
        self.editor.selection().cloned().or_else(|| {
            let caret = document.semantic_anchor_at(head).or_else(|| {
                document.block_slice().is_empty().then_some(SemanticAnchor {
                    block_index: 0,
                    path: vec![],
                    byte_in_value: 0,
                })
            })?;
            Some((caret.clone(), caret))
        })
    }

    pub(crate) fn focus_at_source(&mut self, document: &Document, byte: usize) {
        self.editor.focus_at_source(document, byte);
    }

    pub fn show(
        &mut self,
        ui: &mut Ui<'_>,
        document: &Document,
        source_version: u64,
        source_caret: usize,
        source_anchor: usize,
        palette: Palette,
        area_height: f32,
        document_path: Option<&Path>,
    ) -> Option<RichAction> {
        if !self.read_only && !self.annotation_body {
            self.navigation.attach(document_path);
        }
        if !self.navigation.visible() {
            return self.show_body(
                ui,
                document,
                source_version,
                source_caret,
                source_anchor,
                palette,
                area_height,
                document_path,
            );
        }
        if !self.presentation.docked_navigation {
            return ui.stack().w_fill().h(area_height).children(|ui| {
                let action = self.show_body(
                    ui,
                    document,
                    source_version,
                    source_caret,
                    source_anchor,
                    palette,
                    area_height,
                    document_path,
                );
                ui.column().justify_self_end().self_start().children(|ui| {
                    self.show_navigation(ui, document, source_version, area_height, palette);
                });
                action
            });
        }
        ui.row().w_fill().h(area_height).children(|ui| {
            let action = ui.column().w_fill().children(|ui| {
                self.show_body(
                    ui,
                    document,
                    source_version,
                    source_caret,
                    source_anchor,
                    palette,
                    area_height,
                    document_path,
                )
            });
            self.show_navigation(ui, document, source_version, area_height, palette);
            action
        })
    }

    fn show_navigation(
        &mut self,
        ui: &mut Ui<'_>,
        document: &Document,
        version: u64,
        height: f32,
        palette: Palette,
    ) {
        if let Some(range) = self.navigation.show(ui, document, version, height, palette) {
            self.scroll_to_source(range.start);
            self.target_end = Some(range.end);
            ui.request_repaint();
        }
    }

    fn show_body(
        &mut self,
        ui: &mut Ui<'_>,
        document: &Document,
        source_version: u64,
        source_caret: usize,
        source_anchor: usize,
        palette: Palette,
        area_height: f32,
        document_path: Option<&Path>,
    ) -> Option<RichAction> {
        let blocks = document.block_slice();
        let changed = self.version != Some(source_version);
        let keep_open = changed && self.editor.keyboard_block().is_some();
        let previous_focus = if changed {
            None
        } else {
            self.editor.keyboard_block()
        };
        self.editor.begin(
            changed,
            document,
            source_version,
            source_caret,
            source_anchor,
        );
        if changed {
            self.visible_blocks.clear();
            self.three_line_tables = false;
            for (index, block) in blocks.iter().enumerate() {
                if let Some(node) = block
                    .node
                    .as_ref()
                    .filter(|node| kind(node) == "documentPresentation")
                {
                    self.three_line_tables = attr(node, "tableStyle") == "three-line";
                } else if self.read_only
                    || !block
                        .node
                        .as_ref()
                        .is_some_and(|node| kind(node) == "annotationStore")
                {
                    self.visible_blocks.push(index);
                }
            }
            self.version = Some(source_version);
            self.center = None;
            self.viewer = None;
            if self.form.take().is_some() {
                ui.close_dialog(FORM_DIALOG);
            }
        }
        self.media_actions.poll(ui);
        if let Some(viewer) = &mut self.viewer {
            if viewer.show(
                ui,
                palette,
                area_height,
                &mut self.media_actions,
                document_path,
                true,
            ) {
                self.viewer = None;
                ui.request_repaint();
            }
            return None;
        }
        self.update_center(ui, document, source_version);
        let mut action = None;
        let mut presentation = self.presentation;
        presentation.font_revision = ui.font_revision();
        let content = Content {
            #[cfg(windows)]
            edit_images: !self.read_only && !self.annotation_body,
            presentation,
            read_only: self.read_only,
            dpi: self.device_dpi(),
            palette,
            path: document_path,
            bookmarks: (!self.read_only && !self.annotation_body)
                .then(|| self.navigation.markers(document, source_version)),
            three_line_tables: self.three_line_tables,
            viewport: self.scroll.viewport,
        };
        let shown = &self.visible_blocks;
        let retained = previous_focus.and_then(|block| shown.binary_search(&block).ok());
        let focus = self
            .editor
            .focus_block()
            .and_then(|block| shown.binary_search(&block).ok());
        let focus_path = focus
            .filter(|_| keep_open)
            .and_then(|_| self.editor.selection().map(|(_, head)| head.path.clone()));
        let drag = self.editor.drag_scroll_distance(ui, self.scroll.viewport);
        let (scroll_delta, wake) = self.scroll.drag_scroll(drag, std::time::Instant::now());
        if let Some(wake) = wake {
            ui.request_repaint_after(wake);
        }
        let height = area_height.max(1.0);
        let (_, body) = ui
            .column()
            .w_fill()
            .h(height)
            .bg(palette.paper)
            .children_with_response(|ui| {
                ui.key("rich-scroll", |ui| {
                    let available = ui.available_width();
                    let (width, top, bottom) = if self.annotation_body {
                        ((available - 48.0).max(1.0), 38.0, 72.0)
                    } else if self.read_only {
                        let padding = (available * 0.05).clamp(12.0, 32.0) * 2.0;
                        ((presentation.width(available) - padding).max(1.0), 20.0, 48.0)
                    } else {
                        presentation.page(available)
                    };
                    let layout = scroll::Layout {
                        width,
                        top,
                        bottom,
                        font_size: presentation.size,
                        line_height: presentation.line_height,
                        font_revision: presentation.font_revision,
                        flags: (
                            presentation.math,
                            presentation.mermaid,
                            self.three_line_tables,
                        ),
                    };
                    let mut viewport = ui.scroll().w_fill().h(height);
                    let previous = viewport.scroll_offset();
                    let offset = previous.unwrap_or(self.scroll.offset);
                    let (mut position, reflow) = self.scroll.update(
                        offset,
                        layout,
                        source_version,
                        shown,
                        blocks,
                        document.source().len(),
                    );
                    if let Some(center) = &self.center {
                        position = self.scroll.centered(center.slot, center.within, height);
                    } else if drag != 0.0 {
                        position += scroll_delta;
                    } else if let Some(focus) = focus {
                        position = self.scroll.reveal(position, height, focus);
                    }
                    let position = self.scroll.clamp(position, height);
                    self.scroll.offset = position;
                    let window = self.scroll.window(position, height);
                    let mounted = self.scroll.mounted(&window, retained);
                    if previous.is_none_or(|old| (old - position).abs() > 0.25) {
                        viewport = viewport.scroll_to_offset(position);
                    }
                    viewport.children(|ui| {
                        ui.column()
                            .w_fill()
                            .max_w(width)
                            .self_center()
                            .pt(top)
                            .pb(bottom)
                            .text_color(palette.ink)
                            .children(|ui| {
                                if reflow {
                                    ui.request_repaint();
                                }
                                if !self.read_only && blocks.is_empty() {
                                    self.editor.set_band(0);
                                    self.editor.draw(
                                        ui,
                                        source_version,
                                        0,
                                        &[],
                                        &[],
                                        content.dpi,
                                        selection::TextStyle {
                                            base: inline::Style::base(
                                                presentation.size,
                                                false,
                                                palette.ink,
                                            ),
                                            alignment: "",
                                            line_spacing: presentation.line_height,
                                            render_math: presentation.math,
                                            font_revision: presentation.font_revision,
                                        },
                                        palette,
                                    );
                                } else if !self.read_only
                                    && shown.is_empty()
                                    && ui.button("开始写作").outline().clicked()
                                {
                                    let end = document.source().len();
                                    action = Some(RichAction::Edit(end..end));
                                }
                                let mut written = 0;
                                for (band, range) in mounted.into_iter().enumerate() {
                                    if range.is_empty() {
                                        continue;
                                    }
                                    let space = self.scroll.space(written, range.start);
                                    if space > 0.0 {
                                        ui.column().h(space);
                                    }
                                    self.editor.set_band(band);
                                    written = range.end;
                                    for slot in range {
                                        let index = shown[slot];
                                        ui.key(("document-block", index), |ui| {
                                            let block = &blocks[index];
                                            let center = self
                                                .center
                                                .as_mut()
                                                .filter(|center| center.slot == slot);
                                            let reveal_path = center
                                                .as_ref()
                                                .filter(|center| center.reveal_disclosure)
                                                .and_then(|center| center.anchor.as_ref())
                                                .map(|anchor| anchor.path.clone());
                                            let mut draw = Draw {
                                                content,
                                                version: source_version,
                                                index,
                                                slot,
                                                block,
                                                raw: document
                                                    .source()
                                                    .get(block.range.clone())
                                                    .unwrap_or_default(),
                                                path: Vec::new(),
                                                ordered_level: 0,
                                                viewer: &mut self.viewer,
                                                media_actions: &mut self.media_actions,
                                                form: &mut self.form,
                                                action: &mut action,
                                                editor: &mut self.editor,
                                                disclosures: &mut self.scroll.disclosures,
                                                reveal_path: reveal_path.as_deref().or_else(|| {
                                                    focus_path
                                                        .as_deref()
                                                        .filter(|_| focus == Some(slot))
                                                }),
                                                caption_source: center
                                                    .as_ref()
                                                    .and_then(|center| center.caption_source),
                                                caption_focus: None,
                                            };
                                            let gap = scroll::block_gap(shown.get(slot + 1).map(|&i| &blocks[i]));
                                            let rect = ui
                                                .column()
                                                .w_fill()
                                                .pb(gap)
                                                .children(|ui| draw.block(ui));
                                            let caption = draw.caption_focus;
                                            let point = caption
                                                .filter(|target| target.h > 0.0)
                                                .or_else(|| {
                                                    center
                                                        .as_ref()
                                                        .and_then(|center| center.anchor.as_ref())
                                                        .and_then(|anchor| {
                                                            draw.editor.caret_rect(anchor)
                                                        })
                                                });
                                            if let Some(center) = center
                                                && rect.h > 0.0
                                            {
                                                center.reveal_disclosure = false;
                                                if let Some(head) = center.pending_head.take()
                                                    && caption.is_none()
                                                    && let Some(anchor) = &center.anchor
                                                {
                                                    draw.editor.restore_selection(
                                                        source_version,
                                                        (anchor.clone(), head),
                                                    );
                                                    ui.request_repaint();
                                                }
                                                let y = point
                                                    .map_or(rect.h * 0.5, |point| {
                                                        point.y - rect.y + point.h * 0.5
                                                    })
                                                    .clamp(0.0, rect.h);
                                                if center
                                                    .within
                                                    .is_none_or(|old| (old - y).abs() > 0.25)
                                                {
                                                    center.within = Some(y);
                                                    ui.request_repaint();
                                                }
                                            }
                                            if !reflow
                                                && rect.h > 0.0
                                                && self.scroll.measure(&window, slot, rect.h + gap)
                                            {
                                                ui.request_repaint();
                                            }
                                        });
                                    }
                                }
                                let trailing = self.scroll.space(written, shown.len());
                                if trailing > 0.0 {
                                    ui.column().h(trailing);
                                }
                            });
                    });
                });
            });
        self.scroll.viewport = body.rect();
        if let Some(form) = &mut self.form {
            if let Some(patch) = form.show(ui, palette, document_path) {
                action = Some(patch);
            }
            if !ui.is_dialog_open(FORM_DIALOG) {
                self.form = None;
            }
        } else if let Some(draft) = &mut self.insert {
            action = draft.show(ui, document_path);
            if !draft.showing(ui) {
                self.insert = None;
            }
        } else if let Some(draft) = &mut self.annotation {
            draft.configure(self.presentation);
            action = draft.show(ui, palette, document_path);
            if !draft.showing(ui) {
                self.annotation = None;
            }
        } else if !self.read_only && action.is_none() && self.viewer.is_none() {
            action = self
                .editor
                .finish(ui, document, palette, document_path, body.rect());
            if action.is_none() && !self.annotation_body {
                action = self.selected_text_toolbar(ui, document, body.rect(), palette);
            }
        }
        action
    }

    fn update_center(&mut self, ui: &mut Ui<'_>, document: &Document, version: u64) {
        let Some(byte) = self.scroll_target.take() else {
            let input = ui.input();
            if input.pressed
                || input.scroll != 0.0
                || !input.keys.is_empty()
                || !input.text.is_empty()
            {
                self.center = None;
            }
            return;
        };
        let end = self.target_end.take();
        let shown = &self.visible_blocks;
        if shown.is_empty() {
            return;
        }
        let blocks = document.block_slice();
        let anchor = document.semantic_anchor_at(byte);
        let slot = anchor
            .as_ref()
            .and_then(|anchor| shown.binary_search(&anchor.block_index).ok())
            .unwrap_or_else(|| {
                shown
                    .partition_point(|&i| blocks[i].range.end < byte)
                    .min(shown.len() - 1)
            });
        let anchor = anchor.filter(|anchor| anchor.block_index == shown[slot]);
        let caption_source = (anchor.as_ref().and_then(|at| document.source_byte_at(at))
            != Some(byte))
        .then(|| byte.saturating_sub(blocks[shown[slot]].range.start));
        let mut head = anchor.as_ref().map(|anchor| {
            end.filter(|end| *end != byte)
                .and_then(|end| {
                    blocks[anchor.block_index]
                        .semantic_anchor_at(end)
                        .map(|(path, byte_in_value)| SemanticAnchor {
                            block_index: anchor.block_index,
                            path,
                            byte_in_value,
                        })
                        .or_else(|| document.semantic_anchor_at(end))
                })
                .unwrap_or_else(|| anchor.clone())
        });
        if caption_source.is_none()
            && let (Some(anchor), Some(head)) = (&anchor, head.take())
        {
            self.editor
                .restore_selection(version, (anchor.clone(), head));
        } else {
            self.editor.defer_focus();
        }
        self.center = Some(Center {
            slot,
            anchor,
            caption_source,
            pending_head: head,
            reveal_disclosure: true,
            within: None,
        });
    }
}

impl Draw<'_, '_> {
    fn block(&mut self, ui: &mut Ui<'_>) -> Rect {
        let block = self.block;
        let needs_form = !self.content.read_only
            && block.node.as_ref().is_none_or(|node| match kind(node) {
                "paragraph" | "heading" => !selection::supported(children(node)),
                "orderedList" | "bulletList" | "taskList" | "table" | "blockquote"
                | "horizontalRule" | "annotationStore" => false,
                _ => true,
            });
        let show_handle = !self.content.read_only && self.content.presentation.block_handle;
        let tools_visible = ui.local("block-tools-visible", || false);
        let bounds = ui.local("block-bounds", Rect::default);
        let annotations = ui.local(("annotation-markers", self.version), || {
            Arc::new(
                block
                    .node
                    .as_ref()
                    .filter(|_| !self.content.read_only)
                    .map_or_else(Vec::new, |node| annotations::markers(node, self.index)),
            )
        });
        let bookmarks = self
            .content
            .bookmarks
            .and_then(|markers| markers.get(&self.index))
            .map_or(&[][..], Vec::as_slice);
        let (_, response) = ui.stack().w_fill().children_with_response(|ui| {
            ui.column().w_fill().children(|ui| {
                if let Some(node) = block.node.as_ref() {
                    self.node(ui, node, 0);
                } else {
                    self.fallback(ui, block);
                }
            });
            if self.content.bookmarks.is_some() && let BlockKind::Heading(level) = block.kind {
                let palette = self.content.palette;
                let active = self.editor.focus_block() == Some(self.index)
                    || ui.input().pointer.is_some_and(|(x, y)| bounds.contains(x, y));
                let size = heading_size(u64::from(level)) * self.content.presentation.size / 16.0;
                ui.row()
                    .w(22)
                    .justify_end()
                    .offset(if active { -43 } else { -44 }, size * 0.28)
                    .children(|ui| {
                        ui.text(format_args!("H{level}"))
                            .mono()
                            .text_size(11)
                            .font_semibold()
                            .text_color(if active { palette.accent } else { palette.faint.alpha(0.55) });
                    });
            }
            let position = |endpoint: Option<&SemanticAnchor>, slot: usize| {
                let right = bounds.w
                    - (markers::SIZE + 4.0) * (slot + 1) as f32
                    - if needs_form && tools_visible {
                        57.0
                    } else {
                        0.0
                    };
                endpoint
                    .and_then(|anchor| self.editor.caret_rect(anchor))
                    .filter(|_| bounds.w > 0.0)
                    .map_or((right.max(0.0), 0.0), |caret| {
                        (caret.x - bounds.x + 3.0, caret.y - bounds.y)
                    })
            };
            for (slot, badge) in annotations.iter().enumerate() {
                ui.key(("annotation-mark", slot), |ui| {
                    let (x, y) = position(badge.endpoint.as_ref(), slot);
                    if markers::show(ui, markers::Kind::Annotation, x, y, self.content.palette) {
                        *self.action = Some(RichAction::OpenAnnotation(
                            AnnotationTarget::Existing(badge.id.clone()),
                        ));
                    }
                });
            }
            for (slot, badge) in bookmarks.iter().enumerate() {
                ui.key(("bookmark-mark", badge.index), |ui| {
                    let (x, y) = position(badge.endpoint.as_ref(), slot + annotations.len());
                    let x = x + if badge.endpoint.is_some() {
                        markers::SIZE + 2.0
                    } else {
                        0.0
                    };
                    if markers::show(ui, markers::Kind::Bookmark, x, y, self.content.palette) {
                        *self.action = Some(RichAction::Navigate(
                            navigation::NavigationAction::OpenBookmark(badge.index),
                        ));
                    }
                });
            }
            if tools_visible && (needs_form || show_handle) {
                ui.row()
                    .gap(3)
                    .justify_self_end()
                    .self_start()
                    .offset(if needs_form { 0 } else { 22 }, 0)
                    .children(|ui| {
                        if show_handle
                            && ui
                                .button("在下方插入段落")
                                .icon(IconName::Plus)
                                .icon_only()
                                .outline()
                                .small()
                                .tooltip("在下方插入段落")
                                .clicked()
                        {
                            *self.action = Some(RichAction::InsertBelow(SemanticAnchor {
                                block_index: self.index,
                                path: Vec::new(),
                                byte_in_value: 0,
                            }));
                        }
                        if needs_form
                            && ui
                                .button("编辑此块")
                                .icon(IconName::Edit)
                                .icon_only()
                                .outline()
                                .small()
                                .tooltip("编辑此块")
                                .clicked()
                        {
                            self.open_form(ui, Form::for_block(block, self.raw));
                        }
                    });
            }
        });
        let rect = response.rect();
        if bounds != rect {
            ui.local_mut("block-bounds", Rect::default, |bounds| *bounds = rect);
            if !annotations.is_empty() || !bookmarks.is_empty() {
                ui.request_repaint();
            }
        }
        let expanded = Rect::new(rect.x, rect.y, rect.w + 22.0, rect.h);
        let hovered = response.hovered()
            || show_handle
                && tools_visible
                && ui
                    .input()
                    .pointer
                    .is_some_and(|(x, y)| expanded.contains(x, y));
        if (needs_form || show_handle) && hovered != tools_visible {
            ui.local_mut("block-tools-visible", || false, |value| *value = hovered);
            ui.request_repaint();
        }
        rect
    }

    fn open_form(&mut self, ui: &mut Ui<'_>, form: Option<Form>) {
        if self.content.read_only {
            return;
        }
        if let Some(form) = form {
            *self.form = Some(form);
            ui.open_dialog(FORM_DIALOG);
        } else {
            *self.action = Some(RichAction::Edit(self.block.range.clone()));
        }
    }

    fn at_child(&mut self, index: usize, draw: impl FnOnce(&mut Self)) {
        self.path.push(index);
        draw(self);
        self.path.pop();
    }

    fn fallback(&mut self, ui: &mut Ui<'_>, block: &Block) {
        let palette = self.content.palette;
        match &block.kind {
            BlockKind::Heading(level) => {
                ui.text(&block.text)
                    .font(cpui::FontKind::Custom(0))
                    .text_size(
                        heading_size(u64::from(*level)) * self.content.presentation.size / 16.0,
                    )
                    .font_semibold()
                    .text_color(palette.heading)
                    .selectable();
            }
            BlockKind::Code(language) => code_panel(ui, &block.text, language, palette),
            BlockKind::Math => self.math(ui, &block.text, true, "center"),
            BlockKind::Diagram(language) => self.diagram(ui, &block.text, language),
            BlockKind::Rule => rule(ui, palette),
            BlockKind::Error => {
                ui.column()
                    .w_fill()
                    .p(12)
                    .gap(5)
                    .bg(palette.bar)
                    .border(1, palette.border)
                    .rounded(7)
                    .children(|ui| {
                        ui.text("文档记录有误")
                            .font_semibold()
                            .text_color(palette.ink);
                        ui.text(&block.text)
                            .mono()
                            .text_sm()
                            .selectable()
                            .text_color(palette.muted);
                    });
            }
            _ => {
                ui.text(&block.text)
                    .w_fill()
                    .text_size(15)
                    .text_color(palette.ink)
                    .selectable();
            }
        }
    }

    fn node(&mut self, ui: &mut Ui<'_>, node: &Value, depth: usize) {
        if depth > 72 {
            ui.text("此块嵌套较深，可打开块编辑查看内容")
                .text_color(self.content.palette.muted)
                .text_sm();
            return;
        }
        let palette = self.content.palette;
        let name = kind(node);
        if node["attrs"]["concealed"].as_bool() == Some(true) {
            let revealed = self.disclosures.get(self.slot, &self.path).revealed;
            if ui
                .button(if revealed {
                    "隐藏内容"
                } else {
                    "显示隐藏内容"
                })
                .ghost()
                .small()
                .clicked()
            {
                self.disclosures.edit(self.slot, &self.path).revealed = !revealed;
                ui.request_repaint();
            }
            if !revealed {
                return;
            }
        }
        match name {
            "paragraph" | "heading" => {
                let level = (name == "heading")
                    .then(|| node["attrs"]["level"].as_u64().unwrap_or(1));
                let size = self.content.presentation.size;
                let indent =
                    node["attrs"]["indent"].as_u64().unwrap_or_default().min(8) as f32 * 14.0;
                ui.column()
                    .w_fill()
                    .pl(indent)
                    .children(|ui| {
                        let alignment = attr(node, "textAlign");
                        if let Some(level) = level {
                            let heading_size = heading_size(level) * size / 16.0;
                            self.heading(ui, children(node), heading_size, alignment);
                            if level <= 2 {
                                let width = ui.available_width();
                                let padding = heading_size * 0.3;
                                ui.canvas(width, padding + 1.0).paint(|p| {
                                    p.rect(Rect::new(0.0, padding, width, 1.0), palette.border);
                                });
                            }
                        } else {
                            self.paragraph(ui, children(node), size, false, alignment);
                        }
                    });
            }
            "blockquote" | "githubAlert" => self.quote(ui, node, depth),
            "bulletList" | "orderedList" | "taskList" => self.list(ui, node, depth),
            "table" => self.table(ui, node, depth),
            "image" => self.photo(ui, node, false),
            "imageCollection" => self.collection(ui, node, depth),
            "disclosure" => self.disclosure(ui, node, depth),
            "codeBlock" => code_panel(ui, &text_of(node), attr(node, "language"), palette),
            "mathBlock" => self.math(ui, attr(node, "latex"), true, attr(node, "textAlign")),
            "mermaidBlock" => self.diagram(ui, attr(node, "code"), "mermaid"),
            "plantumlBlock" => self.diagram(ui, attr(node, "code"), "plantuml"),
            "infographicBlock" => self.diagram(ui, attr(node, "code"), "infographic"),
            "horizontalRule" => rule(ui, palette),
            "annotationStore" => self.annotation_store(ui, node, depth),
            "annotationBody" => self.disclosure(ui, node, depth),
            "authoringRaw" => {
                ui.text(&self.block.text)
                    .w_fill()
                    .mono()
                    .text_size(13)
                    .text_color(palette.muted)
                    .selectable();
            }
            "nativeError" => {
                placeholder(ui, "文档记录有误", attr(node, "message"), palette);
            }
            "text" => {
                ui.text(node["text"].as_str().unwrap_or_default())
                    .text_size(15)
                    .selectable();
            }
            _ => {
                ui.column()
                    .w_fill()
                    .gap(6)
                    .p(8)
                    .bg(palette.bar)
                    .rounded(6)
                    .children(|ui| {
                        ui.text(format!("未识别的块 · {name}"))
                            .text_sm()
                            .text_color(palette.muted);
                        self.nested(ui, node, depth);
                    });
            }
        }
    }

    fn nested(&mut self, ui: &mut Ui<'_>, node: &Value, depth: usize) {
        for (i, child) in children(node).iter().enumerate() {
            ui.key(i, |ui| {
                self.at_child(i, |view| view.node(ui, child, depth + 1))
            });
        }
    }

    fn quote(&mut self, ui: &mut Ui<'_>, node: &Value, depth: usize) {
        let palette = self.content.palette;
        let alert = kind(node) == "githubAlert";
        let (title, stripe) = match attr(node, "kind") {
            "tip" => ("提示", Color::hex(0x279b74)),
            "warning" => ("警告", Color::hex(0xaf731a)),
            "caution" => ("注意", Color::hex(0xc75d58)),
            "important" => ("重要", Color::hex(0x8566c7)),
            _ => ("备注", palette.accent),
        };
        let stripe = parse_color(attr(node, "borderColor")).unwrap_or(if alert {
            stripe
        } else {
            palette.border
        });
        let paper = parse_color(attr(node, "backgroundColor")).unwrap_or(palette.bar);
        let title = node["attrs"]["title"].as_str().unwrap_or(title);
        ui.row().w_fill().items_stretch().children(|ui| {
            ui.column().w(3).bg(stripe).rounded(2).children(|_| {});
            ui.column()
                .w_fill()
                .p(12)
                .gap(8)
                .bg(paper)
                .rounded(6)
                .children(|ui| {
                    if alert && !title.is_empty() {
                        let icon = attr(node, "icon");
                        ui.text(if icon.is_empty() || icon.is_ascii() {
                            title.to_owned()
                        } else {
                            format!("{icon}  {title}")
                        })
                        .font_semibold()
                        .text_size(14)
                        .text_color(parse_color(attr(node, "textColor")).unwrap_or(stripe));
                    }
                    self.nested(ui, node, depth);
                });
        });
    }

    fn disclosure(&mut self, ui: &mut Ui<'_>, node: &Value, depth: usize) {
        let palette = self.content.palette;
        let initial = node["attrs"]["open"].as_bool().unwrap_or(true);
        let label = if kind(node) == "annotationBody" {
            attr(node, "id")
        } else {
            node["attrs"]["title"].as_str().unwrap_or("更多内容")
        };
        let reveal = self
            .reveal_path
            .is_some_and(|path| path.len() > self.path.len() && path.starts_with(&self.path));
        if reveal {
            self.disclosures.edit(self.slot, &self.path).expanded = Some(true);
        }
        let open = self
            .disclosures
            .get(self.slot, &self.path)
            .expanded
            .unwrap_or(initial);
        ui.column()
            .w_fill()
            .bg(palette.bar)
            .border(1, palette.border)
            .rounded(7)
            .children(|ui| {
                let icon = if open {
                    IconName::ChevronDown
                } else {
                    IconName::ChevronRight
                };
                if ui.button(label).icon(icon).ghost().clicked() {
                    self.disclosures.edit(self.slot, &self.path).expanded = Some(!open);
                    ui.request_repaint();
                }
                if open {
                    ui.column()
                        .w_fill()
                        .px(12)
                        .pb(12)
                        .gap(8)
                        .children(|ui| self.nested(ui, node, depth));
                }
            });
    }

    fn annotation_store(&mut self, ui: &mut Ui<'_>, node: &Value, depth: usize) {
        let open = self
            .disclosures
            .get(self.slot, &self.path)
            .expanded
            .unwrap_or(false);
        if ui
            .button("补充说明")
            .icon(if open {
                IconName::ChevronDown
            } else {
                IconName::ChevronRight
            })
            .ghost()
            .clicked()
        {
            self.disclosures.edit(self.slot, &self.path).expanded = Some(!open);
            ui.request_repaint();
        }
        if open {
            self.nested(ui, node, depth);
        }
    }

    fn list(&mut self, ui: &mut Ui<'_>, node: &Value, depth: usize) {
        let palette = self.content.palette;
        let items = children(node);
        let start = node["attrs"]["start"].as_u64().unwrap_or(1);
        let ordered = kind(node) == "orderedList";
        self.ordered_level += usize::from(ordered);
        let number_style = noteboard_document::NumberingStyle::for_level(
            attr(node, "numberStyle"),
            self.ordered_level,
        );
        let page = paginated(ui, "list-page", items.len(), ITEMS_PER_PAGE, "项", palette);
        let marker_width = if ordered {
            let first = page * ITEMS_PER_PAGE;
            (first..(first + ITEMS_PER_PAGE).min(items.len()))
                .map(|i| numbering::marker_width(number_style, start.saturating_add(i as u64)))
                .fold(22.0, f32::max)
        } else {
            20.0
        };
        ui.column().w_fill().pl(10).gap(4).children(|ui| {
            for (i, item) in items
                .iter()
                .enumerate()
                .skip(page * ITEMS_PER_PAGE)
                .take(ITEMS_PER_PAGE)
            {
                ui.key(i, |ui| {
                    ui.row().w_fill().items_start().gap(5).children(|ui| {
                        if let Some(mut checked) = item["attrs"]["checked"].as_bool() {
                            if ui
                                .checkbox(&mut checked, "")
                                .disabled(self.content.read_only)
                                .tooltip("切换完成状态")
                                .changed()
                            {
                                let mut path = self.path.clone();
                                path.push(i);
                                *self.action = editing::task(self.block, self.raw, &path, checked);
                            }
                        } else if ordered {
                            numbering::marker(
                                ui,
                                number_style,
                                start.saturating_add(i as u64),
                                marker_width,
                                palette,
                            );
                        } else {
                            ui.text("•")
                                .w(marker_width)
                                .text_size(16)
                                .text_color(palette.muted);
                        }
                        ui.column()
                            .w_fill()
                            .gap(4)
                            .children(|ui| self.at_child(i, |view| view.nested(ui, item, depth)));
                    });
                });
            }
        });
        self.ordered_level -= usize::from(ordered);
    }

    fn caption(&mut self, ui: &mut Ui<'_>, node: &Value) {
        let palette = self.content.palette;
        let size = self.content.presentation.caption_size();
        let runs = node["attrs"]["captionContent"]
            .as_array()
            .filter(|children| !children.is_empty());
        let text = node["attrs"]["caption"]
            .as_str()
            .filter(|text| !text.is_empty());
        if runs.is_none() && text.is_none() {
            return;
        }
        let (_, response) = ui.column().w_fill().children_with_response(|ui| {
            if let Some(runs) = runs {
                self.inlines(ui, runs, size, false, "center", palette.muted);
            } else if let Some(text) = text {
                ui.text(text)
                    .w_fill()
                    .font(cpui::FontKind::Custom(0))
                    .text_size(size)
                    .text_align(cpui::Align::Center)
                    .selectable()
                    .text_color(palette.muted);
            }
        });
        if self.caption_source.is_some_and(|offset| {
            text.into_iter()
                .chain(
                    runs.into_iter()
                        .flatten()
                        .filter_map(|node| node["text"].as_str()),
                )
                .any(|part| caption_contains_source(self.raw, offset, part))
        }) {
            self.caption_focus = Some(response.rect());
        }
    }

    fn photo(&mut self, ui: &mut Ui<'_>, node: &Value, in_grid: bool) {
        let palette = self.content.palette;
        let src = attr(node, "src");
        let alt = attr(node, "alt");
        let available = ui.available_width().max(1.0);
        let width = if in_grid {
            available
        } else if let Some(width) = node["attrs"]["width"].as_f64() {
            (width as f32).clamp(1.0, available)
        } else {
            authored_width(attr(node, "width"), available)
        };
        let label = if alt.is_empty() { "图片" } else { alt };
        let preview = MediaKey::photo(src, self.content.path);
        let format = aligned(
            ui.column().w(width).max_w(available).gap(5),
            attr(node, "align"),
        );
        format.children(|ui| {
            match preview {
                Ok(key) => {
                    let result = assets::request(ui, key.clone(), true);
                    #[cfg(windows)]
                    if self.content.edit_images && matches!(&result, assets::Preview::Ready(_))
                        && ui.button("编辑图片").small().ghost().clicked()
                    {
                        *self.action = Some(RichAction::EditImage(crate::app::image_edit::Target {
                            index: self.index, path: self.path.clone(), source: src.into(),
                        }));
                    }
                    self.preview(
                        ui,
                        result,
                        &key,
                        label,
                        width,
                        if in_grid { 250.0 } else { 520.0 },
                        None,
                    );
                }
                Err(message) => placeholder(ui, label, message, palette),
            }
            self.caption(ui, node);
        });
    }

    fn collection(&mut self, ui: &mut Ui<'_>, node: &Value, depth: usize) {
        let palette = self.content.palette;
        let slots = children(node);
        if slots.is_empty() {
            return;
        }
        let available = ui.available_width().max(1.0);
        let width = authored_width(attr(node, "width"), available);
        aligned(ui.column().w(width).gap(6), attr(node, "align")).children(|ui| {
            if attr(node, "layout") == "carousel" {
                let i = paginated(ui, "carousel-slide", slots.len(), 1, "张", palette);
                ui.key(i, |ui| {
                    self.at_child(i, |view| view.slot(ui, &slots[i], false, depth))
                });
            } else {
                let requested =
                    node["attrs"]["columns"].as_u64().unwrap_or(2).clamp(1, 32) as usize;
                let columns = requested
                    .min(slots.len())
                    .min(((width + 6.0) / 70.0).floor().max(1.0) as usize);
                let per_page = columns * 8;
                let page = paginated(ui, "collection-page", slots.len(), per_page, "格", palette);
                ui.grid_cols(columns as u32).w_fill().gap(6).children(|ui| {
                    for (i, slot) in slots
                        .iter()
                        .enumerate()
                        .skip(page * per_page)
                        .take(per_page)
                    {
                        ui.key(i, |ui| {
                            self.at_child(i, |view| view.slot(ui, slot, true, depth))
                        });
                    }
                });
            }
            self.caption(ui, node);
        });
    }

    fn slot(&mut self, ui: &mut Ui<'_>, slot: &Value, in_grid: bool, depth: usize) {
        let palette = self.content.palette;
        ui.column()
            .w_fill()
            .min_h(65)
            .gap(4)
            .p(4)
            .rounded(7)
            .border(1, palette.border)
            .children(|ui| {
                if !self.content.read_only
                    && !children(slot).iter().any(|node| kind(node) == "image")
                {
                    ui.column().w_fill().h(62).center().children(|ui| {
                        if ui
                            .button("")
                            .icon(IconName::Image)
                            .icon_only()
                            .ghost()
                            .tooltip("添加图片")
                            .clicked()
                        {
                            self.open_form(
                                ui,
                                Form::image(self.block, self.raw, self.path.clone(), true),
                            );
                        }
                    });
                }
                for (i, node) in children(slot).iter().enumerate() {
                    ui.key(i, |ui| {
                        self.at_child(i, |view| match kind(node) {
                            "image" => {
                                let controls = ui.local("slot-image-controls", || false);
                                let (_, surface) =
                                    ui.stack().w_fill().children_with_response(|ui| {
                                        view.photo(ui, node, in_grid);
                                        if controls && !view.content.read_only {
                                            ui.row().self_start().justify_self_end().children(
                                                |ui| {
                                                    if ui
                                                        .button("编辑图片")
                                                        .icon(IconName::Edit)
                                                        .icon_only()
                                                        .small()
                                                        .outline()
                                                        .tooltip("编辑槽位图片")
                                                        .clicked()
                                                    {
                                                        view.open_form(
                                                            ui,
                                                            Form::image(
                                                                view.block,
                                                                view.raw,
                                                                view.path.clone(),
                                                                false,
                                                            ),
                                                        );
                                                    }
                                                },
                                            );
                                        }
                                    });
                                if !view.content.read_only && controls != surface.hovered() {
                                    ui.local_mut(
                                        "slot-image-controls",
                                        || false,
                                        |value| *value = surface.hovered(),
                                    );
                                    ui.request_repaint();
                                }
                            }
                            "paragraph" => {
                                view.paragraph(
                                    ui,
                                    children(node),
                                    view.content.presentation.caption_size(),
                                    false,
                                    "center",
                                );
                            }
                            _ => view.node(ui, node, depth + 1),
                        })
                    });
                }
            });
    }

    fn preview(
        &mut self,
        ui: &mut Ui<'_>,
        preview: Preview,
        key: &MediaKey,
        label: &str,
        width: f32,
        height: f32,
        alignment: Option<&str>,
    ) {
        let palette = self.content.palette;
        match preview {
            Preview::Ready(bitmap) => {
                let (w, h) = bitmap.logical_size;
                let scale = (width / w).min(height / h);
                let scale = if alignment.is_some() {
                    scale.min(0.75)
                } else {
                    scale.min(1.0)
                };
                let host = ui.column().w_fill();
                let host = match alignment.unwrap_or("center") {
                    "left" => host.items_start(),
                    "right" => host.items_end(),
                    _ => host.items_center(),
                };
                host.children(|ui| {
                    let image = ui
                        .image(&bitmap.bitmap)
                        .size(w * scale, h * scale)
                        .alt(label)
                        .response();
                    if image.hovered() {
                        ui.set_cursor(CursorIcon::Pointer);
                        ui.tooltip(&image, "点击查看大图");
                    }
                    let open = key.diagram_stem().is_some_and(|stem| self.media_tools(ui, &bitmap, stem));
                    if open || image.clicked() {
                        *self.viewer = Some(viewer::Viewer::new(
                            bitmap,
                            label,
                            key.diagram_stem().unwrap_or("图片"),
                        ));
                        ui.request_repaint();
                    }
                });
            }
            Preview::Pending => placeholder(ui, label, "正在加载…", palette),
            Preview::Error(message) => {
                placeholder(ui, label, &message, palette);
                if ui.button("重试").ghost().small().clicked() {
                    assets::retry(key);
                    ui.request_repaint();
                }
            }
            Preview::Disabled => {}
        }
    }

    fn media_tools(
        &mut self,
        ui: &mut Ui<'_>,
        bitmap: &Arc<assets::Rendition>,
        stem: &str,
    ) -> bool {
        ui.row().gap(4).items_center().children(|ui| {
            let open = viewer::enlarge(ui);
            self.media_actions.buttons(ui, bitmap, stem, self.content.path);
            open
        })
    }

    fn math(&mut self, ui: &mut Ui<'_>, formula: &str, display: bool, alignment: &str) {
        if !self.content.presentation.math {
            code_panel(ui, formula, "latex", self.content.palette);
            return;
        }
        let key = MediaKey::Diagram(
            formula.into(),
            Flavor::Math,
            display,
            theme(self.content.palette),
            self.content.dpi,
        );
        let bitmap = assets::request(ui, key.clone(), true);
        let width = ui.available_width().max(1.0);
        if matches!(bitmap, Preview::Error(_)) {
            ui.text(formula)
                .text_color(self.content.palette.muted)
                .mono()
                .selectable();
        }
        self.preview(ui, bitmap, &key, "公式", width, 420.0, Some(alignment));
    }

    fn diagram(&mut self, ui: &mut Ui<'_>, source: &str, language: &str) {
        let palette = self.content.palette;
        let language = language.to_ascii_lowercase();
        if matches!(language.as_str(), "mermaid" | "mmd") && !self.content.presentation.mermaid {
            code_panel(ui, source, "mermaid", palette);
            return;
        }
        if matches!(language.as_str(), "infographic" | "ig") {
            if let Some((key, label)) = diagrams::key(&language, source, palette, self.content.dpi) {
                match diagrams::request(ui, &key) {
                    Preview::Ready(bitmap) => {
                        if self.media_tools(ui, &bitmap, "infographic") {
                            *self.viewer = Some(viewer::Viewer::new(bitmap, label, "infographic"));
                            ui.request_repaint();
                        }
                    }
                    Preview::Error(error) => {
                        ui.text(format_args!("无法生成整图：{error}")).text_sm().muted();
                    }
                    _ => {}
                }
            }
            infographic::show(ui, source, palette);
            return;
        }
        let Some((key, label)) = diagrams::key(&language, source, palette, self.content.dpi) else {
            code_panel(ui, source, &language, palette);
            return;
        };
        let result = diagrams::request(ui, &key);
        if matches!(result, Preview::Error(_) | Preview::Disabled) {
            code_panel(ui, source, &language, palette);
        }
        let available = ui.available_width().max(1.0);
        self.preview(ui, result, &key, label, available, 520.0, Some("center"));
    }
}

fn kind(node: &Value) -> &str {
    node["type"].as_str().unwrap_or_default()
}

fn caption_contains_source(raw: &str, offset: usize, value: &str) -> bool {
    if value.is_empty() {
        return false;
    }
    let contains = |part: &str| {
        raw.match_indices(part)
            .any(|(start, _)| (start..=start + part.len()).contains(&offset))
    };
    contains(value)
        || serde_json::to_string(value)
            .ok()
            .and_then(|encoded| encoded.get(1..encoded.len() - 1).map(contains))
            .unwrap_or(false)
}
fn attr<'a>(node: &'a Value, name: &str) -> &'a str {
    node["attrs"][name].as_str().unwrap_or_default()
}
fn children(node: &Value) -> &[Value] {
    node["content"].as_array().map_or(&[], Vec::as_slice)
}

fn text_of(node: &Value) -> String {
    fn collect(node: &Value, text: &mut String) {
        if kind(node) == "hardBreak" {
            text.push('\n');
        }
        if let Some(value) = node["text"].as_str() {
            text.push_str(value);
        }
        for child in children(node) {
            collect(child, text);
        }
    }
    let mut text = String::new();
    collect(node, &mut text);
    text
}

fn heading_size(level: u64) -> f32 {
    match level {
        1 => 28.0,
        2 => 24.8,
        3 => 22.08,
        4 => 20.0,
        5 => 18.08,
        _ => 16.0,
    }
}

fn authored_width(width: &str, available: f32) -> f32 {
    let width = width.trim();
    let resolved = if let Some(value) = width.strip_suffix('%') {
        value
            .parse::<f32>()
            .ok()
            .map(|percent| percent * available / 100.0)
    } else {
        width
            .strip_suffix("px")
            .unwrap_or(width)
            .parse::<f32>()
            .ok()
    };
    resolved
        .filter(|value| value.is_finite())
        .unwrap_or(available)
        .clamp(1.0, available)
}

fn aligned<'u, 'a>(container: cpui::Container<'u, 'a>, alignment: &str) -> cpui::Container<'u, 'a> {
    match alignment {
        "left" => container.self_start(),
        "right" => container.self_end(),
        _ => container.self_center(),
    }
}

fn theme(palette: Palette) -> u8 {
    if palette.dark {
        1
    } else if palette.amber {
        2
    } else {
        0
    }
}

fn parse_color(input: &str) -> Option<Color> {
    let hex = input.strip_prefix('#')?;
    match hex.len() {
        6 => Some(Color::hex(u32::from_str_radix(hex, 16).ok()?)),
        8 => {
            let color = u32::from_str_radix(hex, 16).ok()?;
            Some(Color::hex(color >> 8).alpha((color & 255) as f32 / 255.0))
        }
        _ => None,
    }
}

fn rule(ui: &mut Ui<'_>, palette: Palette) {
    ui.column().w_fill().py(4).children(|ui| {
        ui.column()
            .w_fill()
            .h(1)
            .bg(palette.border)
            .children(|_| {});
    });
}

fn placeholder(ui: &mut Ui<'_>, title: &str, message: &str, palette: Palette) {
    ui.column()
        .w_fill()
        .gap(4)
        .p(10)
        .bg(palette.bar)
        .border(1, palette.border)
        .rounded(6)
        .children(|ui| {
            ui.text(title)
                .text_size(13)
                .font_semibold()
                .text_color(palette.ink);
            ui.text(message)
                .text_size(12)
                .text_color(palette.muted)
                .selectable();
        });
}

fn page_controls(
    ui: &mut Ui<'_>,
    page: usize,
    len: usize,
    size: usize,
    unit: &str,
    palette: Palette,
) -> usize {
    let pages = len.div_ceil(size).max(1);
    let page = page.min(pages - 1);
    ui.row()
        .w_fill()
        .h(42)
        .px(4)
        .gap(6)
        .items_center()
        .justify_end()
        .children(|ui| {
            let from = page * size;
            let end = (from + size).min(len);
            ui.text(if size == 1 {
                format!("{} / {len}", from + 1)
            } else {
                format!("{}–{end} / {len} {unit}", from + 1)
            })
            .text_size(12)
            .text_color(palette.muted);
            let previous = ui
                .button("")
                .icon(IconName::ChevronLeft)
                .ghost()
                .small()
                .tooltip("上一页")
                .disabled(page == 0)
                .clicked();
            let next = ui
                .button("")
                .icon(IconName::ChevronRight)
                .ghost()
                .small()
                .tooltip("下一页")
                .disabled(page + 1 == pages)
                .clicked();
            let selected = if previous {
                page.saturating_sub(1)
            } else if next {
                (page + 1).min(pages - 1)
            } else {
                page
            };
            if selected != page {
                ui.request_repaint();
            }
            selected
        })
}

fn paginated(
    ui: &mut Ui<'_>,
    id: &'static str,
    count: usize,
    size: usize,
    unit: &str,
    palette: Palette,
) -> usize {
    if count <= size {
        return 0;
    }
    let page = ui.local(id, || 0usize);
    let selected = page_controls(ui, page, count, size, unit, palette);
    ui.local_mut(id, || 0usize, |page| *page = selected);
    selected
}

type CodeLine = Vec<(Color, String)>;
fn code_panel(ui: &mut Ui<'_>, code: &str, language: &str, palette: Palette) {
    let mut hasher = DefaultHasher::new();
    (code, language, palette.dark).hash(&mut hasher);
    let hash = hasher.finish();
    ui.column()
        .w_fill()
        .bg(palette.code)
        .border(1, palette.border)
        .rounded(7)
        .children(|ui| {
            ui.row()
                .w_fill()
                .items_center()
                .px(9)
                .gap(6)
                .children(|ui| {
                    if !language.is_empty() {
                        ui.text(language).mono().text_sm().text_color(palette.muted);
                    }
                    ui.spacer();
                    if ui.button("复制代码").ghost().small().clicked() {
                        ui.copy_text(code);
                    }
                });
            let count = code.lines().count().max(1);
            let page = paginated(ui, "code-page", count, 60, "行", palette);
            let lines = ui.local(("code-style", hash, page), || {
                Arc::new(highlight(code, language, palette, page))
            });
            let available = (ui.available_width() - 26.0).max(1.0);
            ui.column().w_fill().px(12).pb(10).gap(1).children(|ui| {
                for line in lines.iter() {
                    let estimated =
                        line.iter().map(|(_, s)| s.chars().count()).sum::<usize>() as f32 * 8.0;
                    if estimated > available {
                        let content: String =
                            line.iter().map(|(_, token)| token.as_str()).collect();
                        ui.text(content)
                            .text_size(13)
                            .mono()
                            .text_color(palette.ink)
                            .selectable()
                            .w_fill();
                    } else {
                        ui.canvas(Sizing::FILL, 19).paint(|painter| {
                            let font = Font::mono(13.0);
                            let mut x = 0.0;
                            for (color, text) in line {
                                painter.text(font, (x, 0.0), text, *color);
                                x += painter.measure(font, text);
                            }
                        });
                    }
                }
            });
        });
}

fn highlight(code: &str, language: &str, palette: Palette, page: usize) -> Vec<CodeLine> {
    static SYNTAX: LazyLock<SyntaxSet> = LazyLock::new(SyntaxSet::load_defaults_newlines);
    static THEMES: LazyLock<ThemeSet> = LazyLock::new(ThemeSet::load_defaults);
    let (start, end) = (page * 60, (page + 1) * 60);
    let plain = || {
        code.lines()
            .skip(start)
            .take(60)
            .map(|s| vec![(palette.ink, s.replace('\t', "    "))])
            .collect()
    };
    if language.is_empty() || code.len() > 384 * 1024 {
        return plain();
    }
    let Some(syntax) = SYNTAX.find_syntax_by_token(language) else {
        return plain();
    };
    let theme = if palette.dark {
        "base16-ocean.dark"
    } else {
        "InspiredGitHub"
    };
    let Some(theme) = THEMES.themes.get(theme) else {
        return plain();
    };
    let mut highlighter = HighlightLines::new(syntax, theme);
    code.split_inclusive('\n')
        .take(end)
        .enumerate()
        .filter_map(|(i, line)| {
            if line.len() > 4096 {
                return (i >= start).then(|| {
                    vec![(
                        palette.ink,
                        line.trim_end_matches(['\n', '\r']).replace('\t', "    "),
                    )]
                });
            }
            let spans = highlighter.highlight_line(line, &SYNTAX);
            (i >= start).then(|| match spans {
                Ok(spans) => spans
                    .into_iter()
                    .filter_map(|(style, text)| {
                        let text = text.trim_end_matches(['\n', '\r']);
                        (!text.is_empty()).then(|| {
                            let c = style.foreground;
                            let color = Color::hex(
                                (u32::from(c.r) << 16) | (u32::from(c.g) << 8) | u32::from(c.b),
                            );
                            (color, text.replace('\t', "    "))
                        })
                    })
                    .collect(),
                Err(_) => vec![(
                    palette.ink,
                    line.trim_end_matches(['\n', '\r']).replace('\t', "    "),
                )],
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::palette::ThemeName;
    use cpui::{App, Context, Offscreen};
    use noteboard_document::Format;

    #[test]
    fn long_notes_mount_a_small_window_and_keep_the_source_target_centered_on_reflow() {
        let mut rows: Vec<_> = (0..900)
            .map(|row| format!("Paragraph {row:04} of the notebook."))
            .collect();
        rows[57] = noteboard_document::authored_block(&serde_json::json!({
            "type":"disclosure", "attrs":{"title":"Folded passage","open":false},
            "content":[{"type":"paragraph","content":[{"type":"text","text":"Inside the folded passage."}]}]
        }));
        let source = rows.join("\n\n");
        let theme = ThemeName::ChenGuang;
        let mut app = Example {
            view: RichView::new(),
            document: Document::open(Format::Markdown, &source),
            theme,
            height: 420.0,
        };
        let mut cx = Context::new(theme.theme());
        let mut target = Offscreen::new(740.0, 420.0, 1.0).unwrap();
        fn frames(cx: &mut Context, target: &mut Offscreen, app: &mut Example) {
            for _ in 0..6 {
                cx.frame(target, app);
            }
        }
        frames(&mut cx, &mut target, &mut app);
        let count = |cx: &Context| {
            cx.accessibility()
                .nodes
                .iter()
                .filter(|(_, node)| node.label() == Some("正文段落"))
                .count()
        };
        assert!((8..65).contains(&count(&cx)));
        let folded = source.find("Inside the folded passage").unwrap() + 7;
        app.view.scroll_to_source(folded);
        frames(&mut cx, &mut target, &mut app);
        assert_eq!(
            app.view.scroll.disclosures.get(57, &[]).expanded,
            Some(true)
        );
        let byte = source.find("Paragraph 0810").unwrap() + 4;
        app.view.scroll_to_source(byte);
        frames(&mut cx, &mut target, &mut app);
        let anchor = app.document.semantic_anchor_at(byte).unwrap();
        let center = |app: &Example| {
            app.view
                .editor
                .caret_rect(&anchor)
                .expect("jump target mounted in the rich viewport")
                .y
        };
        assert!(app.view.scroll.offset > 20_000.0);
        assert!((center(&app) - 210.0).abs() < 25.0);
        assert!((8..65).contains(&count(&cx)));
        assert_eq!(
            app.view.scroll.disclosures.get(57, &[]).expanded,
            Some(true)
        );

        let mut settings = noteboard_settings::Settings::default();
        settings.typography.content_font_size = 24;
        settings.typography.content_width = "65%".into();
        app.view.configure(Presentation::new(&settings));
        frames(&mut cx, &mut target, &mut app);
        assert!((center(&app) - 210.0).abs() < 30.0);
    }

    #[test]
    fn switching_from_figure_caption_source_centers_the_caption() {
        use base64::Engine;
        use std::time::{Duration, Instant};

        let vector = r#"<svg xmlns="http://www.w3.org/2000/svg" width="160" height="360"><rect width="160" height="360" fill="crimson"/></svg>"#;
        let uri = format!(
            "data:image/svg+xml;base64,{}",
            base64::engine::general_purpose::STANDARD.encode(vector)
        );
        let picture = serde_json::json!({"type":"image","attrs":{
            "src":uri, "alt":"测试插图", "caption":"定位图注位置"
        }});
        let source = format!(
            "{}{}\n\n{}",
            "上文\n\n".repeat(14),
            noteboard_document::authored_block(&picture),
            "下文\n\n".repeat(18)
        );
        let byte = source.find("定位图注位置").unwrap() + "定位".len();
        let appearance = ThemeName::ChenGuang;
        let mut app = Example {
            view: RichView::new(),
            document: Document::open(Format::Markdown, &source),
            theme: appearance,
            height: 420.0,
        };
        let mut context = Context::new(appearance.theme());
        let mut target = Offscreen::new(760.0, 420.0, 1.0).unwrap();
        let key = MediaKey::photo(&uri, None).unwrap();
        let deadline = Instant::now() + Duration::from_secs(3);
        loop {
            context.frame(&mut target, &mut app);
            if assets::ready(&key) {
                break;
            }
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(10));
        }
        for _ in 0..3 {
            context.frame(&mut target, &mut app);
        }
        app.view.scroll_to_source(byte);
        for _ in 0..5 {
            context.frame(&mut target, &mut app);
        }
        let palette = appearance.palette();
        let rgb = ((palette.muted.r * 255.0).round() as u32) << 16
            | ((palette.muted.g * 255.0).round() as u32) << 8
            | (palette.muted.b * 255.0).round() as u32;
        let snapshot = target.snapshot();
        let (row, count) = snapshot
            .pixels
            .chunks_exact(snapshot.width as usize)
            .enumerate()
            .map(|(row, pixels)| {
                (
                    row,
                    pixels
                        .iter()
                        .filter(|pixel| **pixel & 0xffffff == rgb)
                        .count(),
                )
            })
            .max_by_key(|&(_, count)| count)
            .unwrap();
        assert!(count > 3, "the centered figure caption must be visible");
        assert!(row.abs_diff(210) < 22, "caption at row {row}");
    }

    #[test]
    fn heading_markers_follow_text_edges_at_large_sizes() {
        let mut document = Document::open(Format::Markdown, "# 大号正文标题\n\n补充正文");
        let offset = document.source().find("大号").unwrap();
        let begin = document.semantic_anchor_at(offset).unwrap();
        let end = SemanticAnchor {
            byte_in_value: "大号".len(),
            ..begin.clone()
        };
        document
            .create_rich_annotation(&begin, &end, "说明")
            .unwrap();
        let at = document.source().find("标题").unwrap();
        let palette = ThemeName::ChenGuang.palette();
        let mut view = RichView::new();
        view.navigate(
            navigation::NavigationAction::Bookmark,
            at..at + "标题".len(),
            &document,
        );
        let mut app = Example {
            view,
            document,
            theme: ThemeName::ChenGuang,
            height: 270.0,
        };
        let mut context = Context::new(ThemeName::ChenGuang.theme());
        let mut image = Offscreen::new(820.0, 270.0, 2.0).unwrap();
        for _ in 0..4 {
            context.frame(&mut image, &mut app);
        }
        let heading = app
            .document
            .block_slice()
            .iter()
            .position(|block| matches!(block.kind, BlockKind::Heading(1)))
            .unwrap();
        let marks = annotations::markers(
            app.document.block_slice()[heading].node.as_ref().unwrap(),
            heading,
        );
        let caret = app
            .view
            .editor
            .caret_rect(marks[0].endpoint.as_ref().unwrap())
            .unwrap();
        let body = Presentation::default();
        assert!(caret.h > body.size * body.line_height);
        let snapshot = image.snapshot();
        let tinted = |x: usize, y: usize| {
            let paper = palette.paper;
            let rgb = ((paper.r * 255.0).round() as u32) << 16
                | ((paper.g * 255.0).round() as u32) << 8
                | (paper.b * 255.0).round() as u32;
            snapshot.pixels[y * snapshot.width as usize + x] & 0x00ffffff != rgb
        };
        let x = ((caret.x + 10.0) * 2.0).round() as usize;
        let y = ((caret.y + 8.0) * 2.0).round() as usize;
        assert!(
            tinted(x, y),
            "the note marker must be within the large heading's first line"
        );
        if let Some(path) = std::env::var_os("NOTEBOARD_RICH_MARKER_IMAGE") {
            let samples: Vec<_> = snapshot
                .pixels
                .iter()
                .flat_map(|pixel| {
                    let [a, r, g, b] = pixel.to_be_bytes();
                    [r, g, b, a]
                })
                .collect();
            image::save_buffer(path, &samples, 1640, 540, image::ColorType::Rgba8).unwrap();
        }
    }

    struct Example {
        view: RichView,
        document: Document,
        theme: ThemeName,
        height: f32,
    }

    impl App for Example {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            self.view.show(
                ui,
                &self.document,
                0,
                0,
                0,
                self.theme.palette(),
                self.height,
                None,
            );
        }
    }

    #[test]
    fn turning_off_formula_and_mermaid_rendering_preserves_editable_source() {
        let source = r#"行内 $a^2$

$$
a^2
$$

```mermaid
flowchart LR
A --> B
```
"#;
        let mut example = Example {
            view: RichView::new(),
            document: Document::open(Format::Markdown, source),
            theme: ThemeName::ChenGuang,
            height: 500.0,
        };
        let mut settings = noteboard_settings::Settings::default();
        settings.editor.enable_math = false;
        settings.editor.enable_mermaid = false;
        example.view.configure(Presentation::new(&settings));
        let mut target = Offscreen::new(760.0, 500.0, 2.0).unwrap();
        let mut context = Context::new(example.theme.theme());
        for _ in 0..4 {
            context.frame(&mut target, &mut example);
        }
        for label in ["latex", "mermaid"] {
            assert!(
                context
                    .accessibility()
                    .nodes
                    .iter()
                    .any(|(_, node)| node.value() == Some(label))
            );
        }
        assert_eq!(example.document.source(), source);
        assert_eq!(
            context
                .accessibility()
                .nodes
                .iter()
                .filter(|(_, node)| node.label() == Some("复制代码"))
                .count(),
            2
        );
    }

    #[test]
    fn rich_page_draws_native_widgets_and_canvas_together() {
        let source = r#"# 记录

中文与 **粗体**、*斜体*、$x^2$。

- [ ] 第一项
- [x] 第二项

| 指标 | 状态 |
| --- | --- |
| 延时 | **正常** |

::: fold title="细节"

这里是折叠内容。

:::

```infographic
 type: chart
 title: 使用频次
 chart:
   chartType: bar
   categories: [A, B]
   series:
     - name: 访问量
       data: [84, 35]
       color: emerald
```

```rust
fn main() { println!("hello"); }
```
"#;
        let document = Document::open(Format::Markdown, source);
        let mut app = Example {
            view: RichView::new(),
            document,
            theme: ThemeName::ChenGuang,
            height: 950.0,
        };
        let mut ctx = Context::new(ThemeName::ChenGuang.theme());
        let mut target = Offscreen::new(740.0, 950.0, 1.0).unwrap();
        for _ in 0..4 {
            ctx.frame(&mut target, &mut app);
        }
        let snapshot = target.snapshot();
        assert_eq!((snapshot.width, snapshot.height), (740, 950));
        let green = snapshot
            .pixels
            .iter()
            .filter(|pixel| (**pixel & 0x00ff_ffff) == 0x002b_9d75)
            .count();
        assert!(green > 100, "the native chart bars must paint {green}");
        if let Some(path) = std::env::var_os("NOTEBOARD_RICH_TEST_IMAGE") {
            let bytes: Vec<_> = snapshot
                .pixels
                .iter()
                .flat_map(|pixel| {
                    let [a, r, g, b] = pixel.to_be_bytes();
                    [r, g, b, a]
                })
                .collect();
            let width = snapshot.width as u32;
            let height = snapshot.height as u32;
            image::save_buffer(path, &bytes, width, height, image::ColorType::Rgba8).unwrap();
        }
    }

    #[test]
    fn high_dpi_previews_use_scaled_bitmaps_in_all_themes() {
        use std::time::{Duration, Instant};

        const INLINE: &str = r"\sqrt{x^2+1}";
        const BLOCK: &str = r"\int_0^1 x^2\,dx = \frac{1}{3}";
        const GRAPH: &str = "flowchart LR\n  A[采集] --> B[检查] --> C[记录]";
        let src = format!(
            "# 原生图文阅读\n\n行内公式 \\({INLINE}\\)\n\n~~~mermaid\n{GRAPH}\n~~~\n\n$$\n{BLOCK}\n$$",
        );
        for (name, appearance) in [
            ("morning", ThemeName::ChenGuang),
            ("amber", ThemeName::HuPo),
            ("night", ThemeName::MoYe),
        ] {
            let mut view = RichView::new();
            view.test_dpi = Some(192);
            let mut app = Example {
                view,
                document: Document::open(Format::Markdown, &src),
                theme: appearance,
                height: 470.0,
            };
            let palette = theme(appearance.palette());
            let keys = [
                MediaKey::Diagram(INLINE.into(), Flavor::Math, false, palette, 192),
                MediaKey::Diagram(BLOCK.into(), Flavor::Math, true, palette, 192),
                MediaKey::Diagram(GRAPH.into(), Flavor::Mermaid, true, palette, 192),
            ];
            let mut ctx = Context::new(appearance.theme());
            let mut target = Offscreen::new(720.0, 470.0, 2.0).unwrap();
            let deadline = Instant::now() + Duration::from_secs(12);
            loop {
                ctx.frame(&mut target, &mut app);
                if keys.iter().all(assets::ready) {
                    break;
                }
                assert!(Instant::now() < deadline, "preview incomplete in {name}");
                std::thread::sleep(Duration::from_millis(12));
            }
            for _ in 0..3 {
                ctx.frame(&mut target, &mut app);
            }
            let snapshot = target.snapshot();
            assert_eq!((snapshot.width, snapshot.height), (1440, 940));
            if let Some(dir) = std::env::var_os("NOTEBOARD_HIDPI_TEST_DIR") {
                let samples: Vec<_> = snapshot
                    .pixels
                    .iter()
                    .flat_map(|pixel| {
                        let [a, r, g, b] = pixel.to_be_bytes();
                        [r, g, b, a]
                    })
                    .collect();
                let path = std::path::PathBuf::from(dir).join(format!("{name}.png"));
                image::save_buffer(path, &samples, 1440, 940, image::ColorType::Rgba8).unwrap();
            }
        }
    }
}
