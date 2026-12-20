mod annotations;
#[cfg(windows)]
pub(crate) mod image_canvas;
mod assets;
mod code;
mod block_controls;
mod block_handle_view;
#[cfg(test)]
mod blur_tests;
mod callout_completion;
mod captions;
mod commands;
mod containers;
pub(crate) use containers::color_hex;
mod editing;
use crate::glyphs;
mod heading_fold;
mod infographic;
mod diagram_look;
mod diagrams;
mod viewer;
mod inline;
pub(crate) mod links;
mod list_layout;
mod media;
mod markers;
mod navigation;
mod numbering;
pub(crate) mod placement;
mod presentation;
mod rendered_blocks;
mod scroll;
mod selection;
#[cfg(test)]
pub(crate) use selection::clipboard::OFFSCREEN_PASTE;
mod table;
pub(crate) mod toolbar;
mod transactions;
mod virtual_rows;
mod welcome;
pub(crate) use welcome::first_run_showcase;

use crate::palette::Palette;
pub(crate) use annotations::Target as AnnotationTarget;
pub(crate) use assets::{ImageDependencies, PENDING_BYTES as DIAGRAM_QUEUE_BYTES};
use cpui::{Color, IconName, Rect, Ui};
pub(crate) use diagrams::{DiagramView, standalone_diagram};
pub(crate) use editing::RichAction;
use editing::{FORM_DIALOG, Form};
use noteboard_document::{Block, BlockKind, Document, SemanticAnchor, TableStyle};
pub(crate) use presentation::Presentation;
use serde_json::Value;
use std::{
    path::Path,
    sync::Arc,
};
pub(crate) use transactions::handle_rich_action;
#[cfg(windows)]
pub(crate) use transactions::switch_block;

pub(crate) fn callout_menu_icon(
    kind: noteboard_document::CalloutKind,
    palette: Palette,
) -> (glyphs::Glyph, Color) {
    (
        containers::callout_icon_name(kind),
        containers::preset_color(kind, palette),
    )
}

pub(crate) struct RichView {
    presentation: Presentation,
    top_format_menu_open: std::cell::Cell<bool>,
    read_only: bool,
    pane_passive: bool,
    annotation_body: bool,
    #[cfg(test)]
    test_dpi: Option<u16>,
    version: Option<u64>,
    history_revision: Option<u64>,
    visible_blocks: Vec<usize>,
    heading_folds: heading_fold::Folds,
    table_style: TableStyle,
    scroll: scroll::Scroll,
    virtual_rows: virtual_rows::Cache,
    table_cell_drag: bool,
    viewer: Option<viewer::Viewer>,
    media_actions: viewer::Actions,
    form: Option<Form>,
    caption_draft: Option<Box<captions::Draft>>,
    source_draft: Option<rendered_blocks::Draft>,
    leaving_source: bool,
    scroll_target: Option<usize>,
    target_end: Option<usize>,
    center: Option<Center>,
    revealed_focus: Option<usize>,
    comparison: Option<(std::ops::Range<usize>, cpui::Color)>,
    editor: selection::Editor,
    block_controls: block_controls::Controls,
    placement: placement::State,
    numbering_preview: numbering::Preview,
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
    document: &'a Document,
    #[cfg(windows)]
    edit_images: bool,
    presentation: Presentation,
    /// Use the note's editing layout even when this pane is passive.
    note_layout: bool,
    read_only: bool,
    dpi: u16,
    palette: Palette,
    path: Option<&'a Path>,
    bookmarks: Option<&'a std::collections::BTreeMap<usize, Vec<navigation::BookmarkMarker>>>,
    table_style: TableStyle,
    active_block_control: Option<usize>,
    numbering_preview: &'a numbering::Preview,
    viewport: Rect,
    heading_folds: &'a heading_fold::Folds,
    /// Media is being dragged over the note.
    placing: bool,
}

struct Draw<'a, 'view> {
    content: Content<'a>,
    version: u64,
    index: usize,
    block: &'a Block,
    raw: &'a str,
    path: Vec<usize>,
    ordered_level: usize,
    bullet_level: usize,
    checked_paragraph: bool,
    viewer: &'view mut Option<viewer::Viewer>,
    media_actions: &'view mut viewer::Actions,
    form: &'view mut Option<Form>,
    caption_draft: &'view mut Option<Box<captions::Draft>>,
    source_draft: &'view mut Option<rendered_blocks::Draft>,
    block_markers: markers::BlockMarkers,
    action: &'view mut Option<RichAction>,
    editor: &'view mut selection::Editor,
    disclosures: &'view mut scroll::Disclosures,
    virtual_rows: &'view mut virtual_rows::Cache,
    block_view_top: f32,
    viewport_height: f32,
    block_bounds: Rect,
    row_inset: f32,
    row_correction: f64,
    table_cell_drag: &'view mut bool,
    row_target: Option<&'view [usize]>,
    reveal_path: Option<&'view [usize]>,
    caption_source: Option<usize>,
    caption_focus: Option<Rect>,
    nested_regions: Option<&'view mut Vec<(SemanticAnchor, Rect)>>,
    blocked_handle_regions: Option<&'view mut Vec<Rect>>,
    handle_anchors: Option<&'view mut Vec<(SemanticAnchor, block_handle_view::Anchor)>>,
    placement: Option<&'view mut placement::State>,
}

impl RichView {
    pub fn new() -> Self {
        Self {
            presentation: Presentation::default(),
            top_format_menu_open: std::cell::Cell::new(false),
            read_only: false,
            pane_passive: false,
            annotation_body: false,
            #[cfg(test)]
            test_dpi: None,
            version: None,
            history_revision: None,
            visible_blocks: Vec::new(),
            heading_folds: heading_fold::Folds::default(),
            table_style: TableStyle::Standard,
            scroll: scroll::Scroll::default(),
            virtual_rows: virtual_rows::Cache::default(),
            table_cell_drag: false,
            viewer: None,
            media_actions: viewer::Actions::default(),
            form: None,
            caption_draft: None,
            source_draft: None,
            leaving_source: false,
            scroll_target: None,
            target_end: None,
            center: None,
            revealed_focus: None,
            comparison: None,
            editor: selection::Editor::default(),
            block_controls: block_controls::Controls::default(),
            placement: placement::State::default(),
            numbering_preview: numbering::Preview::default(),
            insert: None,
            navigation: navigation::Navigation::document(),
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

    pub(crate) fn set_pane_passive(&mut self, passive: bool) {
        self.pane_passive = passive;
        self.editor.set_pane_passive(passive);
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

    #[cfg(windows)]
    pub(crate) fn viewing_editable_photo(&self) -> bool {
        self.viewer.as_ref().and_then(|v| v.photo.as_ref()).is_some_and(|p| p.editable())
    }

    pub(crate) fn dialog_open(&self, ui: &Ui<'_>) -> bool {
        self.viewer.as_ref().is_some_and(|viewer| viewer.photo.is_some())
            || self.form.is_some() && ui.is_dialog_open(FORM_DIALOG)
            || self.confirming(ui)
            || self.insert.as_ref().is_some_and(|draft| draft.showing(ui))
            || self.caption_draft.as_ref().is_some_and(|draft| draft.link.is_some())
            || self
                .annotation
                .as_ref()
                .is_some_and(|draft| draft.showing(ui))
    }

    pub(crate) fn mode_position(&self, document: &Document) -> Option<crate::source::ModePosition> {
        self.editor.mode_position(document, self.scroll.viewport)
    }

    pub(crate) fn align_mode(&mut self, position: crate::source::ModePosition) {
        self.scroll_to_source(position.byte);
        self.navigation.placement = navigation::Placement::Mode(position);
    }

    pub(crate) fn scroll_to_source(&mut self, byte: usize) {
        self.navigation.placement = navigation::Placement::Center;
        self.scroll_target = Some(byte);
        self.target_end = None;
        self.viewer = None;
    }

    pub(crate) fn compare_blocks(&mut self, blocks: std::ops::Range<usize>, fill: cpui::Color) {
        self.comparison = Some((blocks, fill));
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

    pub(crate) fn external_input_pending(&self) -> bool {
        self.editor.transfer_blocked() || self.form.is_some() || self.insert.is_some() || self.caption_draft.is_some()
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
            let caret = selection::anchor_at(document, head)?;
            Some((caret.clone(), caret))
        })
    }

    pub(crate) fn focus_at_source(&mut self, document: &Document, byte: usize) {
        self.editor.focus_at_source(document, byte);
    }

    pub(crate) fn restore_keyboard_focus(&mut self, document: &Document, byte: usize) {
        self.editor.focus_at_source(document, byte);
        self.editor.restoring_focus = self.editor.focus_block().is_some()
            && (self.version.is_some() || self.scroll.has_reading_position());
    }

    pub(super) fn rebase_heading_move(&mut self, document: &Document, mapping: &[(usize, usize)]) {
        self.heading_folds.rebase_move(document, mapping);
    }

    fn refresh_visible_blocks(&mut self, blocks: &[Block]) {
        self.visible_blocks.clear();
        self.table_style = TableStyle::Standard;
        let mut hidden = self.heading_folds.hidden_ranges().iter().peekable();
        for (index, block) in blocks.iter().enumerate() {
            hidden.next_if(|range| range.end <= index);
            let name = block.node.as_ref().map(kind);
            if name == Some("documentPresentation") {
                self.table_style = block
                    .node
                    .as_ref()
                    .and_then(|node| TableStyle::from_attr(attr(node, "tableStyle")))
                    .unwrap_or_default();
            } else if (self.read_only || name != Some("annotationStore")) && !hidden.peek().is_some_and(|range| range.contains(&index)) {
                self.visible_blocks.push(index);
            }
        }
        self.scroll.invalidate_visibility();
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
        let width = ui.available_width();
        self.show_in_pane(ui, document, source_version, source_caret, source_anchor,
            palette, (width, area_height), document_path)
    }

    pub(crate) fn show_in_pane(
        &mut self,
        ui: &mut Ui<'_>,
        document: &Document,
        source_version: u64,
        source_caret: usize,
        source_anchor: usize,
        palette: Palette,
        size: (f32, f32),
        document_path: Option<&Path>,
    ) -> Option<RichAction> {
        let (pane_width, area_height) = size;
        let navigation = !self.read_only && !self.annotation_body;
        if navigation {
            self.navigation.attach(document_path);
            self.navigation.fit_pane(document, source_version, pane_width);
        }
        let docked = navigation && self.navigation.pinned()
            && (self.presentation.docked_navigation || pane_width <= 720.);
        if !docked {
            // Document navigation floats over prose. Selection tools and their
            // menus are declared later so they retain hit priority on overlap.
            let navigation = if !navigation || self.viewer.is_some() || self.dialog_open(ui) || self.navigation.find_open {
                None
            } else {
                ui.key("floating-document-navigation", |ui| self.draw_document_navigation(ui, document, source_version, source_caret, palette, false, pane_width, area_height))
            };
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
            return navigation.or(action);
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
            self.draw_document_navigation(ui, document, source_version, source_caret, palette, true, pane_width, area_height).or(action)
        })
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
        let editing = !self.read_only && !self.pane_passive;
        if self.navigation.find_open && editing && !self.annotation_body
            && self.viewer.is_none() && !self.dialog_open(ui)
        {
            self.draw_document_find(ui, document, source_version, source_caret, palette);
        }
        let blocks = document.block_slice();
        let changed = self.version != Some(source_version);
        self.numbering_preview.invalidate(document.revision());
        // Block rectangles serve both handle drags and media drops.
        let regions = editing && !self.annotation_body;
        let block_controls = regions && self.presentation.block_handle;
        if changed || !block_controls || self.dialog_open(ui) || self.viewer.is_some() {
            self.block_controls.reset();
        }
        self.block_controls.mounted.clear();
        self.block_controls.nested.clear();
        self.block_controls.blocked.clear();
        self.block_controls.visual_anchors.clear();
        self.placement.zones.clear();
        let replay = changed && self.history_revision.take() == Some(source_version);
        let keep_open = changed && (replay || self.editor.keyboard_block().is_some());
        let previous_focus = if changed || !editing {
            None
        } else {
            // A restored offscreen canvas gets the keyboard on the next layout
            // pass. Keep it mounted until it has observed that focus transfer.
            self.editor.keyboard_block().or(self.revealed_focus)
        };
        if let Some(caption) = &mut self.caption_draft {
            caption.mounted = false;
            if changed && !caption.sync(document) {
                self.caption_draft = None;
            }
        }
        if changed {
            self.heading_folds.sync(document);
            self.scroll.disclosures.sync(document);
            self.virtual_rows.sync(document);
            self.refresh_visible_blocks(blocks);
            self.version = Some(source_version);
            self.center = None;
            self.viewer = None;
            if !self.source_draft.as_mut().is_some_and(|draft| draft.acknowledge(blocks)) {
                self.source_draft = None;
            }
            if self.form.take().is_some() {
                ui.close_dialog(FORM_DIALOG);
            }
        }
        self.editor.begin(
            changed,
            document,
            source_version,
            source_caret,
            source_anchor,
            replay && self.source_draft.is_none() && self.caption_draft.is_none(),
        );
        if let Some((from, to)) = self.editor.selection()
            && self.heading_folds.reveal(from.block_index.min(to.block_index))
        {
            self.refresh_visible_blocks(blocks);
            self.center = None;
        }
        self.media_actions.poll(ui);
        if let Some(viewer) = &mut self.viewer && viewer.photo.is_none() {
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
        self.update_find_hit(source_version, document);
        let mut action = None;
        let mut heading_toggle = None;
        let placement_speed = self.placement_scroll_speed();
        let mut presentation = self.presentation;
        let navigation_placement = self.navigation.placement;
        presentation.font_revision = ui.font_revision();
        let content = Content {
            document,
            #[cfg(windows)]
            edit_images: editing && !self.annotation_body,
            presentation,
            note_layout: !self.read_only,
            read_only: !editing,
            dpi: self.device_dpi(),
            palette,
            path: document_path,
            bookmarks: (!self.read_only && !self.annotation_body)
                .then(|| self.navigation.markers(document, source_version)),
            table_style: self.table_style,
            active_block_control: self.block_controls.active_index(),
            numbering_preview: &self.numbering_preview,
            viewport: self.scroll.viewport,
            heading_folds: &self.heading_folds,
            placing: self.placement.active,
        };
        let shown = &self.visible_blocks;
        let landing = self.placement.begin_frame(ui.input(), source_version, shown, self.center.is_some());
        if landing.is_some() {
            self.editor.restoring_focus = true;
        }
        let retained = editing.then(|| {
            self.source_draft.as_ref().map(|draft| draft.block)
                .or_else(|| self.caption_draft.as_ref().map(|draft| draft.block()))
                .or(previous_focus)
                .and_then(|block| shown.binary_search(&block).ok())
        }).flatten()
            .or(landing);
        let focus_block = self.editor.focus_block();
        let focus = focus_block.and_then(|block| shown.binary_search(&block).ok());
        // Scroll the caret's block into view once per focus change. A caret on
        // a node with no visible text (an empty carousel page, a new grid row)
        // keeps `focus` set, and revealing it every frame would pull the view
        // back whenever the user scrolls away.
        let reveal = focus.filter(|_| !self.editor.restoring_focus && focus_block != self.revealed_focus);
        self.revealed_focus = focus_block;
        let focus_path = focus
            .filter(|_| keep_open)
            .and_then(|_| self.editor.selection().map(|(_, head)| &head.path)
                .or_else(|| self.editor.selected_boundary_path().map(|at| &at.path)).cloned());
        let table_drag = std::mem::take(&mut self.table_cell_drag);
        let drag = self.editor.drag_scroll_distance(ui, self.scroll.viewport)
            + if table_drag {
                table::drag_scroll_distance(ui, self.scroll.viewport)
            } else {
                0.0
            };
        let speed = self.block_controls.drag_scroll_speed(ui, self.scroll.viewport)
            + placement_speed;
        let (scroll_delta, wake) = self.scroll.drag_scroll(drag, speed, std::time::Instant::now());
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
                    let scrollbar = !self.read_only && !self.annotation_body
                        && ui.local("document-overflows", || false);
                    let gutter = if scrollbar { 10.0 } else { 0.0 };
                    let available = (ui.available_width() - gutter).max(1.0);
                    let (width, top, bottom) = if self.annotation_body && self.read_only {
                        ((available - 28.).max(1.), 10., 14.)
                    } else if self.annotation_body {
                        ((available - 48.0).max(1.0), 38.0, 72.0)
                    } else if self.read_only {
                        let padding = (available * 0.05).clamp(12.0, 32.0) * 2.0;
                        ((presentation.width(available) - padding).max(1.0), 20.0, 48.0)
                    } else {
                        presentation.page(available)
                    };
                    let top = top + scroll::leading_margin(blocks, shown.first().copied(), presentation.size, presentation.line_height, !self.read_only);
                    let has_boundary = |slot: usize| !self.read_only && shown.get(slot)
                        .is_some_and(|&index| blocks[index].is_structural_block());
                    let first_gap = if has_boundary(0) { top.min(20.0) } else { 0.0 };
                    let end_gap = if has_boundary(shown.len().saturating_sub(1)) { bottom.min(20.0) } else { 0.0 };
                    let layout = scroll::Layout {
                        width,
                        top,
                        bottom,
                        font_size: presentation.size,
                        line_height: presentation.line_height,
                        font_revision: presentation.font_revision,
                        editing: !self.read_only,
                        flags: (
                            presentation.math,
                            presentation.mermaid,
                            self.table_style.three_line(),
                        ),
                    };
                    let mut viewport = ui.scroll().w_fill().h(height).pr(gutter);
                    if !self.read_only && !self.annotation_body {
                        viewport = viewport.scrollbar(cpui::Scrollbar::Auto);
                    }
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
                        position = match navigation_placement {
                            navigation::Placement::Center => self.scroll.centered(center.slot, center.within, height),
                            navigation::Placement::Heading => self.scroll.centered(center.slot, Some(center.within.unwrap_or(0.)), 0.) - 40.0_f32.min(height / 6.),
                            navigation::Placement::ReadingOffset(offset) => offset,
                            navigation::Placement::Mode(at) => {
                                let y = (at.screen_y - self.scroll.viewport.y).clamp(0., height);
                                self.scroll.centered(center.slot, center.within, 0.) - y
                            }
                        };
                    } else if landing.is_some() {
                        // Mount the destination now. Its actual widget, not
                        // the virtual height estimate, owns this scroll offset.
                        position = offset;
                    } else if scroll_delta != 0.0 {
                        position += scroll_delta;
                    } else if let Some(focus) = reveal {
                        position = self.scroll.reveal(position, height, focus);
                    }
                    let position = if landing.is_some() { position } else { self.scroll.clamp(position, height) };
                    self.scroll.offset = position;
                    let window = self.scroll.window(position, height);
                    let mounted = self.scroll.mounted(&window, retained.or(focus));
                    if previous.is_none_or(|old| (old - position).abs() > 0.25) {
                        viewport = viewport.scroll_to_offset(position);
                    }
                    let (_, area) = viewport.children_with_response(|ui| {
                        ui.column()
                            .w_fill()
                            .max_w(width)
                            .self_center()
                            .pt(top - first_gap)
                            .pb(bottom - end_gap)
                            .text_color(palette.ink)
                            .children(|ui| {
                                if first_gap > 0.0 {
                                    self.editor.boundary_row(ui, shown[0], false, first_gap, true, palette);
                                }
                                if reflow {
                                    ui.request_repaint();
                                }
                                if content.note_layout && blocks.is_empty() {
                                    self.editor.set_band(0);
                                    let (_, row) = ui.column().w_fill().children_with_response(|ui| {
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
                                    });
                                    if regions && row.rect().h > 0.0 {
                                        self.block_controls.mounted.push((0, row.rect()));
                                    }
                                } else if editing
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
                                            let row_target = center.as_ref().and_then(|center| center.anchor.as_ref())
                                                .map(|anchor| anchor.path.clone());
                                            let reveal_path = center
                                                .as_ref()
                                                .filter(|center| center.reveal_disclosure)
                                                .and_then(|center| center.anchor.as_ref())
                                                .map(|anchor| anchor.path.clone())
                                                .or_else(|| self.placement.landing.as_ref()
                                                    .filter(|drop| drop.image.block_index == index)
                                                    .map(|drop| drop.image.path.clone()));
                                            let block_view_top = position - top - self.scroll.space(0, slot);
                                            let mut draw = Draw {
                                                content,
                                                version: source_version,
                                                index,
                                                block,
                                                raw: document
                                                    .source()
                                                    .get(block.range.clone())
                                                    .unwrap_or_default(),
                                                path: Vec::new(),
                                                ordered_level: 0,
                                                bullet_level: 0,
                                                checked_paragraph: false,
                                                viewer: &mut self.viewer,
                                                media_actions: &mut self.media_actions,
                                                form: &mut self.form,
                                                caption_draft: &mut self.caption_draft,
                                                source_draft: &mut self.source_draft,
                                                block_markers: markers::BlockMarkers::default(),
                                                action: &mut action,
                                                editor: &mut self.editor,
                                                disclosures: &mut self.scroll.disclosures,
                                                virtual_rows: &mut self.virtual_rows,
                                                block_view_top,
                                                viewport_height: height,
                                                block_bounds: Rect::default(),
                                                row_inset: 0.0,
                                                row_correction: 0.0,
                                                table_cell_drag: &mut self.table_cell_drag,
                                                row_target: row_target.as_deref(),
                                                reveal_path: reveal_path.as_deref().or_else(|| {
                                                    focus_path
                                                        .as_deref()
                                                        .filter(|_| focus == Some(slot))
                                                }),
                                                caption_source: center
                                                    .as_ref()
                                                    .and_then(|center| center.caption_source),
                                                caption_focus: None,
                                                nested_regions: regions.then_some(&mut self.block_controls.nested),
                                                blocked_handle_regions: block_controls.then_some(&mut self.block_controls.blocked),
                                                handle_anchors: block_controls.then_some(&mut self.block_controls.visual_anchors),
                                                placement: regions.then_some(&mut self.placement),
                                            };
                                            let gap = scroll::block_gap(block, shown.get(slot + 1).map(|&i| &blocks[i]), layout);
                                            let gap = if self.annotation_body && self.read_only {
                                                gap.min(presentation.size * 0.7)
                                            } else { gap };
                                            let boundary = has_boundary(slot) && has_boundary(slot + 1);
                                            let row = ui.column().w_fill();
                                            let row = match &self.comparison {
                                                Some((blocks, fill)) if blocks.contains(&index) => row.bg(*fill),
                                                _ => row,
                                            };
                                            let rect = row
                                                .pb(if boundary { 0.0 } else { gap })
                                                .children(|ui| {
                                                    let fold = (!self.read_only && !self.annotation_body)
                                                        .then(|| content.heading_folds.section(index).is_some());
                                                    let (rect, toggled) = draw.block(ui, fold);
                                                    if boundary {
                                                        draw.editor.boundary_row(ui, index, true, gap, true, palette);
                                                    }
                                                    if toggled {
                                                        heading_toggle = Some(index);
                                                    }
                                                    rect
                                                });
                                            draw.editor.paint_boundary_selection(ui, &SemanticAnchor::block(index), rect, palette);
                                            if regions && rect.h > 0.0
                                                && block.node.as_ref().is_some_and(|node| kind(node) != "nativeError")
                                            {
                                                self.block_controls.mounted.push((index, rect));
                                            }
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
                                            let correction = draw.row_correction;
                                            if !reflow && self.center.is_none() {
                                                self.scroll.correct_inside(&window, slot, correction);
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
                                if end_gap > 0.0 {
                                    self.editor.boundary_row(ui, *shown.last().unwrap(), true, end_gap, false, palette);
                                }
                            });
                    });
                    self.placement.anchor_viewport(ui, &area);
                    if !self.read_only && !self.annotation_body && !reflow
                        && let Some(metrics) = ui.scroll_metrics(&area)
                    {
                        let overflows = metrics.max_offset() > 0.5;
                        if metrics.viewport > 0.0 && overflows != scrollbar {
                            ui.local_mut("document-overflows", || false, |state| *state = overflows);
                            ui.request_repaint();
                        }
                    }
                });
            });
        self.scroll.viewport = body.rect();
        self.editor.restoring_focus = false;
        if self.pane_passive {
            return None;
        }
        let mut returning_to_caret = false;
        if !self.read_only && !self.annotation_body && self.source_draft.is_none()
            && self.caption_draft.is_none() && self.viewer.is_none()
            && self.form.is_none() && self.annotation.is_none() && self.insert.is_none()
        {
            let at = self.editor.selection()
                .filter(|(_, head)| self.editor.keyboard_block() == Some(head.block_index))
                .map(|(_, head)| head);
            let insertion = at.and_then(|head| self.editor.caret_rect(head))
                .map(|rect| (rect.x + rect.w * 0.5, rect.y + rect.h * 0.5));
            if crate::caret::guide(ui, palette, body.rect(), insertion)
                && let Some(at) = at
                && let Ok(slot) = self.visible_blocks.binary_search(&at.block_index)
            {
                // Keep the exact semantic anchor, even in a nested table cell.
                returning_to_caret = true;
                self.center = Some(Center {
                    slot,
                    anchor: Some(at.clone()),
                    caption_source: None,
                    pending_head: None,
                    reveal_disclosure: false,
                    within: None,
                });
            }
        }
        if let Some(viewer) = &mut self.viewer && viewer.photo.is_some() {
            let (closed, action) = viewer.show_photo(ui, &mut self.media_actions, document_path);
            if closed {
                self.viewer = None;
                ui.request_repaint();
            }
            return action;
        }
        if !self.read_only && !self.annotation_body && self.annotation.is_none() && self.form.is_none() && self.insert.is_none() {
            let panel = self.editor.readers.show(ui, document, body.rect(), palette, document_path, self.presentation);
            if panel.is_some() {
                action = panel;
            }
        }
        if self.caption_draft.as_ref().is_some_and(|draft| !draft.mounted) {
            self.caption_draft = None;
        }
        if self.placement.confirm_pending() {
            action = self.show_confirm(ui, document, palette, document_path);
        } else if let Some(form) = &mut self.form {
            if let Some(patch) = form.show(ui, palette, document_path) {
                action = Some(patch);
            }
            if !ui.is_dialog_open(FORM_DIALOG) {
                self.form = None;
            }
        } else if let Some(draft) = &mut self.insert {
            action = draft.show(ui, document_path, palette);
            if !draft.showing(ui) {
                self.insert = None;
            }
        } else if let Some(draft) = &mut self.annotation {
            draft.configure(self.presentation);
            action = draft.show(ui, palette, document_path);
            if !draft.showing(ui) {
                self.annotation = None;
            }
        } else if !self.read_only && action.is_none() && self.viewer.is_none() && self.caption_draft.is_none() {
            if self.placement.active {
                self.block_controls.reset();
            } else if block_controls {
                action = self.block_controls.show(ui, document, &self.editor, body.rect(), content);
            }
            if action.is_none() {
                action = self.drag_image(ui, document, palette);
            }
            if action.is_none() && self.form.is_none() {
                self.capture_paste_position();
                action = self
                    .hover_paste(ui)
                    .or_else(|| self.editor.finish(ui, document, palette, document_path, body.rect()));
            }
            if action.is_none() && self.form.is_none() && !self.annotation_body && !self.block_controls.obscures_selection_toolbar() {
                action = self.selected_text_toolbar(ui, document, body.rect(), palette);
            }
        }
        if returning_to_caret {
            self.navigation.placement = navigation::Placement::Center;
        }
        if self.caption_draft.is_some() && action.is_none() {
            action = self.caption_tools(ui, document, body.rect(), palette);
        }
        if let Some(heading) = heading_toggle {
            self.heading_folds.toggle(document, heading);
            if let Some(section) = self.heading_folds.section(heading)
                && let Some((from, to)) = self.editor.selection()
                && from.block_index.max(to.block_index) > heading
                && from.block_index.min(to.block_index) < section.end
                && let Some((at, _)) = document.rich_block_text_range(heading)
            {
                self.editor.set_caret(at);
            }
            self.refresh_visible_blocks(blocks);
            self.center = None;
            self.block_controls.reset();
            ui.request_repaint();
        }
        let option = self.placement_options(ui, source_version, palette);
        action = action.or(option);
        let restart = self.numbering_preview.finish_if_closed(ui, document.revision());
        // Pressing an inline formula first moves the prose caret. Don't reflow its
        // paragraph until the release has decided which editor should get focus.
        let input = ui.input();
        if input.cancel || input.pressed {
            self.leaving_source = false;
        }
        if !input.down && input.preedit.is_empty() && action.is_none()
            && (self.leaving_source || input.released && self.source_draft.is_some()
                && self.editor.keyboard_block().is_some())
        {
            action = Some(RichAction::FinishSource);
        }
        action.or(restart)
    }

    fn open_caption(&mut self, document: &Document, at: SemanticAnchor) {
        if let Some(draft) = captions::Draft::new(document, at) {
            self.editor.clear_selection();
            self.caption_draft = Some(Box::new(draft));
        }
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
        let reveal_start = document.anchor_at(byte)
            .is_some_and(|anchor| self.heading_folds.reveal(anchor.block_index));
        let reveal_end = end.and_then(|byte| document.anchor_at(byte))
            .is_some_and(|anchor| self.heading_folds.reveal(anchor.block_index));
        if reveal_start || reveal_end {
            self.refresh_visible_blocks(document.block_slice());
        }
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
        let reading = matches!(self.navigation.placement, navigation::Placement::Mode(at) if at.reading);
        if reading {
            head = None;
            self.editor.restoring_focus = true;
        } else if caption_source.is_none()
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
            reveal_disclosure: !reading,
            within: None,
        });
    }
}

impl Draw<'_, '_> {
    fn corner_inset(&self) -> f32 {
        if self.path.is_empty() { self.block_markers.width() } else { 0. }
    }

    fn container_corner_inset(&self, frame: Rect) -> f32 {
        if self.path.is_empty() {
            self.block_markers.width()
        } else {
            self.block_markers.overlap(self.block_bounds, frame)
        }
    }

    fn block(&mut self, ui: &mut Ui<'_>, fold: Option<bool>) -> (Rect, bool) {
        let block = self.block;
        let needs_form = !self.content.read_only
            && !matches!(block.kind, BlockKind::Code(_) | BlockKind::Math | BlockKind::Diagram(_) | BlockKind::Rule)
            && block.node.as_ref().is_none_or(|node| match kind(node) {
                "paragraph" | "heading" => !selection::supported(children(node)),
                "orderedList" | "bulletList" | "taskList" | "table" | "blockquote"
                | "horizontalRule" | "annotationStore" | "image" | "imageCollection" | "codeBlock"
                | "mathBlock" | "mermaidBlock" | "plantumlBlock" | "infographicBlock"
                | "githubAlert" | "disclosure" => false,
                _ => true,
            });
        let tools_visible = ui.local("block-tools-visible", || false);
        let bounds = ui.local("block-bounds", Rect::default);
        let annotations = ui.local(("annotation-markers", self.version), || {
            Arc::new(
                block
                    .node
                    .as_ref()
                    .filter(|_| self.content.note_layout)
                    .map_or_else(Vec::new, |node| annotations::markers(node, self.index)),
            )
        });
        let bookmarks = self
            .content
            .bookmarks
            .and_then(|markers| markers.get(&self.index))
            .map_or(&[][..], Vec::as_slice);
        self.block_markers = markers::BlockMarkers::new(&annotations, bookmarks, ui);
        self.editor.markers.set(&annotations, bookmarks);
        let node_kind = block.node.as_ref().map_or("", kind);
        // Text and grids need a real gutter. Framed blocks reserve the corner
        // inside their own header, so their borders and media stay full width.
        let gutter = match node_kind {
            "paragraph" | "heading" | "orderedList" | "bulletList" | "taskList"
            | "horizontalRule" | "table" => self.block_markers.width(),
            _ => 0.,
        };
        let (toggled, response) = ui.stack().w_fill().children_with_response(|ui| {
            self.block_bounds = ui.container_rect().unwrap_or_default();
            ui.column().w_fill().pr(gutter).min_h(self.block_markers.height()).children(|ui| {
                if let Some(node) = block.node.as_ref() {
                    self.node(ui, node, 0);
                } else {
                    self.fallback(ui, block);
                }
            });
            // Use the same measured first line as the adjacent drag handle.
            // The heading block can include wrapped lines and a bottom rule.
            let heading_line = if let BlockKind::Heading(level) = block.kind {
                let line = self.editor.last_first_line(self.index, &self.path)
                    .filter(|line| line.h > 0. && self.block_bounds.w > 0.);
                let fallback = heading_size(u64::from(level)) * self.content.presentation.size / 16. * 1.25;
                Some(line.map_or((0., fallback), |line| (line.y - self.block_bounds.y, line.h)))
            } else {
                None
            };
            if gutter > 0. && matches!(node_kind, "paragraph" | "heading")
                && let Some(line) = self.editor.last_first_line(self.index, &self.path)
            {
                self.block_markers.align(self.block_bounds.right(), line.y + line.h * 0.5);
            }
            if self.content.bookmarks.is_some()
                && self.content.active_block_control != Some(self.index)
                && let BlockKind::Heading(level) = block.kind
                && let Some((top, height)) = heading_line
            {
                let palette = self.content.palette;
                let active = self.editor.focus_block() == Some(self.index)
                    || ui.input().pointer.is_some_and(|(x, y)| bounds.contains(x, y));
                ui.row()
                    .size(22, height)
                    .items_center()
                    .justify_end()
                    .offset(if active { -43 } else { -44 }, top)
                    .children(|ui| {
                        ui.text(format_args!("H{level}"))
                            .mono()
                            .text_size(11)
                            .font_semibold()
                            .text_color(if active { palette.accent } else { palette.faint.alpha(0.55) });
                    });
            }
            let mut next_slot = 0;
            let mut position = |editor: &selection::Editor, endpoint: Option<&SemanticAnchor>, kind: markers::Kind| {
                let size = kind.size();
                let Some(anchor) = endpoint else {
                    let slot = next_slot;
                    next_slot += 1;
                    return Some(self.block_markers.position(self.block_bounds, slot, size));
                };
                // A folded or virtualized text run has no visible anchor.
                let caret = editor.caret_rect(anchor)?;
                let top = caret.y - self.block_bounds.y + ((caret.h - size) * 0.2).max(0.);
                Some((caret.x - self.block_bounds.x, top))
            };
            for (slot, badge) in annotations.iter().enumerate() {
                ui.key(("annotation-mark", slot), |ui| {
                    let kind = markers::Kind::Annotation { table: badge.endpoint.is_none() && block.node.as_ref().is_some_and(|n| kind(n) == "table") };
                    let Some((x, y)) = position(self.editor, badge.endpoint.as_ref(), kind) else { return };
                    let x = if badge.endpoint.is_some() {
                        let previous = annotations[..slot].iter().filter(|a| a.endpoint == badge.endpoint).count();
                        x + previous as f32 * markers::NOTE_GAP + (markers::NOTE_GAP - kind.size()) * 0.5
                    } else { x };
                    let (response, clicked) = markers::show(
                        ui, kind, x, y, self.content.palette, !self.content.read_only,
                    );
                    if !self.content.read_only && (response.hovered() || clicked) {
                        self.editor.readers.trigger(&badge.id, response, response.rect(), clicked, clicked && !response.clicked());
                    }
                });
            }
            for (slot, badge) in bookmarks.iter().enumerate() {
                ui.key(("bookmark-mark", badge.index), |ui| {
                    let kind = markers::Kind::Bookmark { inline: badge.endpoint.is_some() };
                    let Some((x, y)) = position(self.editor, badge.endpoint.as_ref(), kind) else { return };
                    let x = x + if badge.endpoint.is_some() {
                        let notes = annotations.iter().filter(|a| a.endpoint == badge.endpoint).count();
                        let previous = bookmarks[..slot].iter().filter(|b| b.endpoint == badge.endpoint).count();
                        notes as f32 * markers::NOTE_GAP + previous as f32 * markers::BOOKMARK_GAP
                            + (markers::BOOKMARK_GAP - kind.size()) * 0.5
                    } else {
                        0.0
                    };
                    if markers::show(
                        ui, kind, x, y, Palette { accent: badge.color, ..self.content.palette },
                        !self.content.read_only,
                    ).1 {
                        *self.action = Some(RichAction::Navigate(
                            navigation::NavigationAction::OpenBookmark(badge.index),
                        ));
                    }
                });
            }
            if tools_visible && needs_form {
                ui.row()
                    .gap(3)
                    .pr(self.corner_inset())
                    .justify_self_end()
                    .self_start()
                    .children(|ui| {
                        if ui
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
            if let (Some(folded), Some(line)) = (fold, heading_line) {
                heading_fold::button(ui, self.content.palette, bounds, line, folded)
            } else {
                false
            }
        });
        if !self.content.read_only {
            self.bookmark_context_menu(ui, &response);
        }
        let rect = response.rect();
        if bounds != rect {
            ui.local_mut("block-bounds", Rect::default, |bounds| *bounds = rect);
            if !annotations.is_empty() || !bookmarks.is_empty() {
                ui.request_repaint();
            }
        }
        let hovered = response.hovered();
        if needs_form && hovered != tools_visible {
            ui.local_mut("block-tools-visible", || false, |value| *value = hovered);
            ui.request_repaint();
        }
        (rect, toggled)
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
            BlockKind::Code(language) => self.fenced_code(ui, &block.text, language, self.content.read_only),
            BlockKind::Math => self.math(ui, &block.text, None),
            BlockKind::Diagram(language) => self.diagram(ui, &block.text, language),
            BlockKind::Rule => self.editor.draw_rule(ui, None, palette),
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
                    .font(cpui::FontKind::Custom(0))
                    .text_size(self.content.presentation.size)
                    .text_color(palette.ink)
                    .selectable();
            }
        }
    }

    fn node(&mut self, ui: &mut Ui<'_>, node: &Value, depth: usize) {
        if !self.path.is_empty() && kind(node) != "horizontalRule"
            && self.editor.selected_boundary_node().is_some_and(|at| at.block_index == self.index && at.path == self.path)
        {
            let (_, row) = ui.column().w_fill().children_with_response(|ui| self.bounded_node(ui, node, depth));
            let at = SemanticAnchor { block_index: self.index, path: self.path.clone(), byte_in_value: 0 };
            self.editor.paint_boundary_selection(ui, &at, row.rect(), self.content.palette);
            return;
        }
        self.bounded_node(ui, node, depth);
    }

    fn bounded_node(&mut self, ui: &mut Ui<'_>, node: &Value, depth: usize) {
        if depth > 72 {
            ui.text("此块嵌套较深，可打开块编辑查看内容")
                .text_color(self.content.palette.muted)
                .text_sm();
            return;
        }
        let inherited = self.editor.mask_search_context;
        if !inherited && node["attrs"]["concealed"].as_bool() != Some(true) {
            self.styled_node(ui, node, depth);
            return;
        }
        // Only the matching branch needs a finer mask. Sibling blocks keep
        // their ordinary container filter, including non-text content.
        let on_path = self.editor.find_hit.as_ref().is_some_and(|(start, _)|
            start.block_index == self.index && start.path.starts_with(&self.path));
        self.editor.mask_search_context = on_path;
        ui.column().w_fill().blur(if on_path { 0. } else { 4. }).children(|ui| {
            self.styled_node(ui, node, depth);
        });
        self.editor.mask_search_context = inherited;
    }

    fn styled_node(&mut self, ui: &mut Ui<'_>, node: &Value, depth: usize) {
        let name = kind(node);
        if matches!(name, "paragraph" | "heading" | "orderedList" | "bulletList" | "taskList") {
            let foreground = parse_color(attr(node, "blockTextColor"));
            let background = parse_color(attr(node, "blockBackground"))
                .map(|color| toolbar::screen_fill(color, self.content.palette));
            if foreground.is_some() || background.is_some() {
                let original = self.content.palette;
                let ink = containers::authored_ink(foreground, background, original)
                    .unwrap_or(original.ink);
                self.content.palette.ink = ink;
                self.content.palette.heading = ink;
                if let Some(background) = background {
                    // Equal space on all four sides as seen: the line box already adds half its
                    // leading above and below the text, so the sides get that much more.
                    let presentation = self.content.presentation;
                    let size = presentation.size;
                    let vertical = (size * 0.45).round();
                    let leading = size * (presentation.line_height - 1.).max(0.) / 2.;
                    let side = (vertical + leading).round();
                    // A paragraph or heading on one line is filled only behind its text, as
                    // print does with `width: fit-content`. The text keeps the full width, so
                    // its wrapping never depends on the fill, which follows the line laid out
                    // in the previous frame.
                    let fit = ui.local(("fill-fit", self.index, self.path.clone()), || {
                        std::rc::Rc::new(std::cell::Cell::new(None::<(f32, f32)>))
                    });
                    let mut fill = None;
                    ui.stack().w_fill().children(|ui| {
                        let backdrop = ui.column().bg(background).rounded(8).self_stretch();
                        match fit.get() {
                            Some((left, width)) => backdrop.w(width).ml(left).justify_self_start(),
                            None => backdrop.w_fill(),
                        }
                        .children(|_| {});
                        let (_, response) = ui.column()
                            .w_fill()
                            .px(side)
                            .py(vertical)
                            .children_with_response(|ui| {
                                self.node_contents(ui, node, depth);
                            });
                        fill = Some(response.rect());
                    });
                    let fill = fill.unwrap_or_default();
                    let line = matches!(name, "paragraph" | "heading")
                        .then(|| self.editor.last_single_line(self.index, &self.path))
                        .flatten()
                        .filter(|line| line.w >= 1.);
                    fit.set(line.map(|line| {
                        let left = (line.x - fill.x - side).max(0.);
                        (left, (line.w + 2. * side).min(fill.w - left))
                    }));
                    // The drag handle stands left of the first line of text.
                    // Measure from the fill's edge instead, so that it stays
                    // outside the fill rather than over its padding.
                    if let Some(anchors) = &mut self.handle_anchors
                        && let Some((at, anchor)) = anchors.last_mut()
                        && at.block_index == self.index
                        && at.path == self.path
                    {
                        let edge = fill.x + fit.get().map_or(0., |(left, _)| left);
                        anchor.left = anchor.left.min(edge);
                    }
                } else {
                    self.node_contents(ui, node, depth);
                }
                self.content.palette = original;
                return;
            }
        }
        self.node_contents(ui, node, depth);
    }

    fn node_contents(&mut self, ui: &mut Ui<'_>, node: &Value, depth: usize) {
        let palette = self.content.palette;
        let name = kind(node);
        match name {
            "paragraph" | "heading" => {
                let presentation = self.content.presentation;
                let metrics = inline::TextMetrics::new(node, presentation.size, presentation.line_height);
                let indent =
                    node["attrs"]["indent"].as_u64().unwrap_or_default().min(8) as f32 * 14.0;
                ui.column()
                    .w_fill()
                    .pl(indent)
                    .children(|ui| {
                        let alignment = attr(node, "textAlign");
                        if metrics.level.is_some() {
                            self.heading(ui, children(node), metrics, alignment);
                            let rule = metrics.rule_height();
                            if rule > 0.0 {
                                let width = ui.available_width();
                                ui.canvas(width, rule).paint(|p| {
                                    p.rect(Rect::new(0.0, rule - 1.0, width, 1.0), palette.border);
                                });
                            }
                        } else {
                            self.paragraph(ui, children(node), metrics.size, false, alignment);
                        }
                    });
                if let Some(line) = self.editor.last_first_line(self.index, &self.path) {
                    self.mount_handle_anchor(block_handle_view::Anchor {
                        left: line.x,
                        top: line.y,
                        first_line_height: Some(line.h),
                    });
                }
            }
            "blockquote" => self.quote(ui, node, depth),
            "githubAlert" => self.callout(ui, node, depth),
            "bulletList" | "orderedList" | "taskList" => self.list(ui, node, depth),
            "table" => self.table(ui, node, depth),
            "image" => self.photo(ui, node),
            "imageCollection" => self.collection(ui, node, depth),
            "disclosure" => self.disclosure(ui, node, depth),
            "codeBlock" => {
                let text = match children(node) {
                    [child] if kind(child) == "text" => std::borrow::Cow::Borrowed(child["text"].as_str().unwrap_or_default()),
                    _ => std::borrow::Cow::Owned(text_of(node)),
                };
                self.fenced_code(ui, &text, attr(node, "language"), self.content.read_only);
            }
            "mathBlock" => self.math(ui, attr(node, "latex"), Some(node)),
            "mermaidBlock" => self.diagram(ui, attr(node, "code"), "mermaid"),
            "plantumlBlock" => self.diagram(ui, attr(node, "code"), "plantuml"),
            "infographicBlock" => self.diagram(ui, attr(node, "code"), "infographic"),
            "horizontalRule" => {
                let at = (!self.content.read_only).then(|| SemanticAnchor {
                    block_index: self.index,
                    path: self.path.clone(),
                    byte_in_value: 0,
                });
                self.editor.draw_rule(ui, at, palette);
            }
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
                    .font(cpui::FontKind::Custom(0))
                    .text_size(self.content.presentation.size)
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
        // Placement also needs the children of containers without block handles.
        let register_children = self.content.bookmarks.is_some()
            && matches!(kind(node), "blockquote" | "githubAlert" | "disclosure");
        let scoped = matches!(kind(node), "blockquote" | "githubAlert" | "disclosure" | "annotationBody");
        for (i, child) in children(node).iter().enumerate() {
            if scoped { self.nested_gap(ui, children(node), i, true); }
            ui.key(i, |ui| {
                if register_children {
                    let (_, region) = ui.column().w_fill().children_with_response(|ui| {
                        self.at_child(i, |view| view.node(ui, child, depth + 1));
                    });
                    self.mount_nested(i, region.rect());
                } else {
                    self.at_child(i, |view| view.node(ui, child, depth + 1));
                }
            });
        }
        if scoped { self.nested_gap(ui, children(node), children(node).len(), true); }
    }

    fn nested_gap(&mut self, ui: &mut Ui<'_>, nodes: &[Value], slot: usize, paragraph_spacing: bool) {
        let left = slot.checked_sub(1).and_then(|index| nodes.get(index));
        let right = nodes.get(slot);
        let presentation = self.content.presentation;
        let gap = match (left, right) {
            (Some(a), Some(b)) if paragraph_spacing => scroll::Flow::node(a).gap(Some(scroll::Flow::node(b)),
                presentation.size, presentation.line_height, self.content.note_layout),
            _ => 0.0,
        };
        if !self.content.note_layout || nodes.is_empty() || left.is_some_and(|n| !Block::is_structural_node(n))
            || right.is_some_and(|n| !Block::is_structural_node(n)) {
            if gap > 0.0 { ui.column().h(gap); }
            return;
        }
        let after = left.is_some();
        let mut path = self.path.clone();
        path.push(slot - usize::from(after));
        let at = SemanticAnchor { block_index: self.index, path, byte_in_value: 0 };
        self.editor.scoped_boundary_row(ui, at, after, gap.max(8.0), right.is_some(), self.content.palette);
    }

    fn mount_nested(&mut self, slot: usize, rect: Rect) {
        if rect.h > 0.0 && let Some(regions) = &mut self.nested_regions {
            let mut path = self.path.clone();
            path.push(slot);
            regions.push((SemanticAnchor { block_index: self.index, path, byte_in_value: 0 }, rect));
        }
    }

    fn has_disclosure_ancestor(&self) -> bool {
        let Some(mut node) = self.block.node.as_ref() else { return false };
        for &slot in &self.path {
            if kind(node) == "disclosure" {
                return true;
            }
            let Some(child) = children(node).get(slot) else { return false };
            node = child;
        }
        false
    }

    fn mount_handle_anchor(&mut self, anchor: block_handle_view::Anchor) {
        if let Some(anchors) = &mut self.handle_anchors {
            // Only the document row and direct disclosure children have block
            // controls. Lists mount their own rows outside their text regions.
            let direct_disclosure_child = self.path.len() == 1
                && self.block.node.as_ref().is_some_and(|node| kind(node) == "disclosure");
            if self.path.is_empty() || direct_disclosure_child {
                anchors.push((SemanticAnchor {
                    block_index: self.index,
                    path: self.path.clone(),
                    byte_in_value: 0,
                }, anchor));
            }
        }
    }


    fn annotation_store(&mut self, ui: &mut Ui<'_>, node: &Value, depth: usize) {
        let open = self
            .disclosures
            .get(self.block.range.start, &self.path)
            .expanded
            .unwrap_or(false);
        if crate::shell::disclosure::button(ui, open, self.content.palette.ink, "补充说明", true) {
            self.disclosures.edit(self.block.range.start, &self.path).expanded = Some(!open);
            ui.request_repaint();
        }
        if open {
            self.nested(ui, node, depth);
        }
    }

    fn list(&mut self, ui: &mut Ui<'_>, node: &Value, depth: usize) {
        let items = children(node);
        let ordered = kind(node) == "orderedList";
        let bullet = kind(node) == "bulletList";
        let presentation = self.content.presentation;
        let size = presentation.size;
        self.bullet_level += usize::from(bullet);
        self.ordered_level += usize::from(ordered);
        let markers = list_layout::Markers::new(ui, self, node);
        let gap = |i| if i + 1 < items.len() { size * 0.25 } else { 0.0 };
        let width = ui.available_width();
        let mut rows = self.windowed_rows(width, items.len(), markers.width.to_bits().into(), "list", |i| {
            virtual_rows::list_item_height(&items[i], size, presentation.line_height) + gap(i)
        });
        let window = rows.as_ref().map(|rows| self.row_window(rows, 0.0, self.retained_row()));
        let ranges = window.as_ref().map_or([0..items.len(), 0..0], |window| window.ranges.clone());
        let (_, bounds) = ui.column().w_fill().children_with_response(|ui| {
            let mut written = 0;
            let mut inset = self.row_inset;
            for range in ranges.into_iter().filter(|range| !range.is_empty()) {
                if let Some(rows) = &rows {
                    let space = rows.space(written, range.start);
                    if space > 0.0 {
                        ui.column().h(space);
                    }
                }
                written = range.end;
                for i in range {
                    let item = &items[i];
                    if let (Some(rows), Some(window)) = (&rows, &window) {
                        inset = window.inset + rows.space(0, i);
                    }
                    let height = self.with_row_inset(inset, |view| {
                        ui.key(i, |ui| {
                            let (_, region) = ui.row().w_fill().items_start().gap(size * 0.45)
                                .children_with_response(|ui| {
                                    if let Some(checked) = markers.draw(ui, view, item, i) {
                                        let mut path = view.path.clone();
                                        path.push(i);
                                        *view.action = editing::task(view.block, &path, checked);
                                    }
                                    ui.column().w_fill().children(|ui| {
                                        view.at_child(i, |view| {
                                            let complete = item["attrs"]["checked"].as_bool() == Some(true);
                                            let start = noteboard_document::list_item_body_start(item);
                                            for (child_index, child) in children(item).iter().enumerate().skip(start) {
                                                view.nested_gap(ui, children(item), child_index, false);
                                                ui.key(child_index, |ui| view.at_child(child_index, |view| {
                                                    let old = std::mem::replace(
                                                        &mut view.checked_paragraph,
                                                        complete && matches!(kind(child), "paragraph" | "heading"),
                                                    );
                                                    if matches!(kind(child), "taskList" | "orderedList" | "bulletList") {
                                                        ui.column().w_fill().py(size * 0.15).children(|ui| {
                                                            view.node(ui, child, depth + 1);
                                                        });
                                                    } else {
                                                        view.node(ui, child, depth + 1);
                                                    }
                                                    view.checked_paragraph = old;
                                                }));
                                            }
                                            view.nested_gap(ui, children(item), children(item).len(), false);
                                        });
                                    });
                                });
                            view.mount_nested(i, region.rect());
                            region.rect().h
                        })
                    });
                    let gap = gap(i);
                    if gap > 0.0 {
                        ui.column().h(gap);
                    }
                    if height > 0.0
                        && let (Some(rows), Some(window)) = (&mut rows, &window)
                    {
                        self.measure_row(ui, rows, window, i, height + gap);
                    }
                }
            }
            if let Some(rows) = &rows {
                let trailing = rows.space(written, items.len());
                if trailing > 0.0 {
                    ui.column().h(trailing);
                }
            }
        });
        if let Some(rows) = rows {
            self.cache_rows(ui, rows, bounds.rect());
        }
        self.ordered_level -= usize::from(ordered);
        self.bullet_level -= usize::from(bullet);
    }

    fn caption(&mut self, ui: &mut Ui<'_>, node: &Value) {
        if self.editing_caption() {
            self.draw_caption_editor(ui);
            return;
        }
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
            if self.draw_caption_preview(ui, node) {
                return;
            }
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
        if !self.content.read_only && response.hovered() && !ui.input().command {
            ui.set_cursor(cpui::CursorIcon::Text);
            if ui.input().pressed || response.clicked() {
                self.begin_caption();
            }
        }
    }

}

// CPUI may release the field during Escape dispatch. A cancellation must
// still take precedence over the ordinary commit-on-blur path in this frame.
fn cancelled_input(ui: &cpui::Ui<'_>, field: &cpui::Response) -> bool {
    (field.focused() || field.lost_focus())
        && ui.input().preedit.is_empty()
        && ui.input().keys.contains(&cpui::Key::Escape)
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

pub(crate) fn parse_color(input: &str) -> Option<Color> {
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

#[cfg(test)]
mod tests {
    use super::*;
    use super::assets::Key as MediaKey;
    use crate::palette::ThemeName;
    use cpui::{App, Context, Offscreen};
    use noteboard_document::Format;

    #[test]
    fn ctrl_location_does_not_pull_the_document_until_a_quick_second_release() {
        use std::time::{Duration, Instant};
        let source = (0..300).map(|i| format!("第 {i} 段")).collect::<Vec<_>>().join("\n\n");
        let mut app = Example {
            view: RichView::new(),
            document: Document::open(Format::Markdown, &source),
            theme: ThemeName::ChenGuang,
            height: 420.,
        };
        let mut cx = Context::new(app.theme.theme());
        let mut target = Offscreen::new(720., 420., 1.).unwrap();
        let start = Instant::now();
        let byte = source.find("第 180 段").unwrap() + 3;
        let anchor = app.document.semantic_anchor_at(byte).unwrap();
        app.view.scroll_to_source(byte);
        let mut frames = |app: &mut Example, ms: u64, release, scroll| {
            cx.input.pointer = Some((300., 250.));
            cx.input.scroll = scroll;
            cx.input.control_released_alone = release;
            for i in 0..6 {
                cx.input.time = Some(start + Duration::from_millis(ms + i * 16));
                cx.frame(&mut target, app);
            }
        };
        frames(&mut app, 0, false, 0.);
        frames(&mut app, 200, false, -3800.);
        let y = |app: &Example| app.view.editor.caret_rect(&anchor).unwrap().y;
        assert!(y(&app) > 420.);
        let before = app.view.scroll.offset;
        for ms in [500, 1300, 2100] {
            frames(&mut app, ms, true, 0.);
            assert!((app.view.scroll.offset - before).abs() < 1.);
        }
        frames(&mut app, 2310, true, 0.);
        assert!((y(&app) - 210.).abs() < 25., "caret y = {}", y(&app));
        assert_eq!(app.view.editor.selection().unwrap().1, anchor);
    }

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
            app.view.scroll.disclosures.get(app.document.block_slice()[57].range.start, &[]).expanded,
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
            app.view.scroll.disclosures.get(app.document.block_slice()[57].range.start, &[]).expanded,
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
        let caption = context.accessibility().nodes.iter()
            .find(|(_, node)| node.value() == Some("定位图注位置") || node.label() == Some("定位图注位置"))
            .and_then(|(_, node)| node.bounds())
            .expect("the centered figure caption must be mounted");
        let center = (caption.y0 + caption.y1) * 0.5;
        assert!((center - 210.0).abs() < 22.0, "caption at row {center}");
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
        for value in ["$$\na^2\n$$", "Mermaid", "flowchart LR\nA --> B"] {
            assert!(
                context
                    .accessibility()
                    .nodes
                    .iter()
                    .any(|(_, node)| node.value() == Some(value)),
                "missing visible text {value:?}"
            );
        }
        assert_eq!(example.document.source(), source);
        assert!(
            context
                .accessibility()
                .nodes
                .iter()
                .any(|(_, node)| node.label() == Some("编辑 Mermaid 图表源码"))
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
                MediaKey::Math(INLINE.into(), false, palette, 192),
                MediaKey::Math(BLOCK.into(), true, palette, 192),
                MediaKey::Mermaid(GRAPH.into(), Presentation::default().diagram_font, palette, 192),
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
