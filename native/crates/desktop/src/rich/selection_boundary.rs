use super::{BoundaryNode, Editor, Input, Palette, RichAction};
use cpui::{CursorIcon, Font, Key, Rect, Response, Shortcut, Sizing, Ui};
use noteboard_document::{Block, Document, SemanticAnchor};

impl Editor {
    pub(in crate::rich) fn pointer_on_boundary(&self) -> bool {
        self.boundary_button.is_some()
    }

    pub(super) fn select_boundary(&mut self, boundary: (SemanticAnchor, bool)) {
        self.clear_selection();
        self.boundary = Some(boundary);
        self.focus = true;
        self.selection_changed = true;
    }

    pub(in crate::rich) fn restore_boundary(&mut self, boundary: (SemanticAnchor, bool)) {
        self.pending_boundary = Some(boundary);
    }

    pub(in crate::rich) fn draw_rule(
        &mut self,
        ui: &mut Ui<'_>,
        at: Option<SemanticAnchor>,
        palette: Palette,
    ) {
        let canvas = ui.canvas(Sizing::FILL, 26.0);
        let paint = |p: &mut cpui::Painter<'_>| {
            p.rect(Rect::new(0.0, 12.0, p.size().0, 2.0), palette.border);
        };
        let Some(at) = at else {
            canvas.paint(paint);
            return;
        };
        let response = canvas.ime().shared_history().aria_label("分隔线").paint(paint);
        if response.clicked() {
            self.clear_selection();
            self.boundary_node = Some(BoundaryNode { at: at.clone(), confirmation: None, highlight_rect: None });
            self.focus = true;
            self.selection_changed = true;
        }
        if self.boundary.is_none() && self.selected_boundary_node() == Some(&at)
            && !self.awaiting_boundary_delete()
        {
            self.read_boundary_input(ui, &response, at.block_index);
        }
        if !at.path.is_empty() {
            self.paint_boundary_selection(ui, &at, response.rect(), palette);
        }
    }

    pub(in crate::rich) fn paint_boundary_selection(
        &mut self,
        ui: &mut Ui<'_>,
        at: &SemanticAnchor,
        rect: Rect,
        palette: Palette,
    ) {
        if !self.pane_passive && let Some(node) = &mut self.boundary_node && &node.at == at && rect.h > 0.0 {
            node.highlight_rect = Some(rect);
            if node.confirmation.is_none() {
                Self::paint_boundary_rect(ui, rect, palette, false);
            }
        }
    }

    pub(super) fn pending_boundary_rect(&self, viewport: Rect) -> Option<Rect> {
        let node = self.boundary_node.as_ref()?;
        node.confirmation?;
        let rect = node.highlight_rect?.intersect(viewport);
        (rect.w > 0.0 && rect.h > 0.0).then_some(rect)
    }

    pub(super) fn paint_boundary_rect(ui: &mut Ui<'_>, rect: Rect, palette: Palette, tint: bool) {
        let style = cpui::Style::column()
            .w(rect.w)
            .h(rect.h)
            .border(2., palette.accent)
            .rounded(4);
        let style = if tint { style.bg(palette.accent.alpha(0.10)) } else { style };
        ui.decorative_overlay(cpui::Place::At(rect.x, rect.y), style);
    }

    pub(in crate::rich) fn boundary_row(
        &mut self,
        ui: &mut Ui<'_>,
        index: usize,
        after: bool,
        height: f32,
        has_next: bool,
        palette: Palette,
    ) {
        self.scoped_boundary_row(
            ui,
            SemanticAnchor::block(index),
            after,
            height,
            has_next,
            palette,
        );
    }

    pub(in crate::rich) fn scoped_boundary_row(
        &mut self,
        ui: &mut Ui<'_>,
        at: SemanticAnchor,
        after: bool,
        height: f32,
        has_next: bool,
        palette: Palette,
    ) {
        let index = at.block_index;
        let boundary = (at, after);
        ui.key(
            ("block-boundary", index, boundary.0.path.clone(), after),
            |ui| {
                let canvas = ui.canvas(Sizing::FILL, height);
                if self.pane_passive {
                    canvas.paint(|_| {});
                    return;
                }
                self.boundaries.push(boundary.clone());
                let response = canvas
                    .ime()
                    .shared_history()
                    .aria_label(if boundary.0.path.is_empty() {
                        "块间书写位置"
                    } else {
                        "容器内块间书写位置"
                    })
                    .paint(|p| {
                        if p.response().focused()
                            && self.boundary.as_ref() == Some(&boundary)
                            && self.boundary_node.is_none()
                        {
                            let y = if has_next {
                                (height - 2.0).max(0.0)
                            } else {
                                1.0
                            };
                            if let Some(ime) = p.ime().filter(|ime| !ime.preedit().is_empty()) {
                                // What is being typed becomes document text.
                                let font = Font::new(cpui::FontKind::Custom(0), 14.);
                                p.text(font, (0., 0.), ime.preedit(), palette.ink);
                                let x = p.measure(font, crate::caret::preedit_prefix(ime));
                                let rect = crate::caret::rect(p, font, x, 0., height, 0.0..p.size().0);
                                crate::caret::paint(p, rect, palette, false);
                                p.ime_caret(rect);
                            } else {
                                if p.caret_shown(self.selection_changed) {
                                    p.line((0., y), (20., y), 1.0, palette.ink);
                                }
                                p.ime_caret(Rect::new(0., y, 1., 1.));
                            }
                        }
                    });
                if response.hovered() {
                    ui.set_cursor(CursorIcon::Text);
                }
                let rect = response.rect();
                let button = Rect::new(
                    (rect.x - 38.0).max(4.0),
                    rect.y + (rect.h - 30.0) / 2.0,
                    30.0,
                    30.0,
                );
                let bridge = Rect::new(
                    button.x - 3.0,
                    button.y - 3.0,
                    rect.x - button.x + 6.0,
                    button.h + 6.0,
                );
                if self.dragging.is_none()
                    && (response.hovered()
                        || self.hovered_boundary.as_ref() == Some(&boundary)
                            && ui
                                .input()
                                .pointer
                                .is_some_and(|(x, y)| bridge.contains(x, y)))
                {
                    self.hovered_boundary = Some(boundary.clone());
                    self.boundary_button = Some(button);
                }
                if response.clicked() {
                    self.select_boundary(boundary.clone());
                }
                if self.boundary.as_ref() == Some(&boundary) {
                    self.read_boundary_input(ui, &response, index);
                }
            },
        );
    }

    fn read_boundary_input(&mut self, ui: &mut Ui<'_>, response: &Response, index: usize) {
        if self.focus {
            ui.focus(response);
            self.focus = false;
            ui.request_repaint();
        }
        if let Some(ime) = ui.ime_on(response) {
            self.keyboard_block = Some(index);
            let input = ui.input();
            self.input = Some(Input {
                text: ime.text().to_owned(),
                composing: !ime.preedit().is_empty(),
                shortcuts: input.shortcuts.clone(),
                keys: input.keys.clone(),
                shift: input.shift,
                paste: input.shortcuts.contains(&Shortcut::command('v')),
                ..Input::default()
            });
        }
    }

    pub(super) fn adjacent_gap(
        &self,
        node: &SemanticAnchor,
        after: bool,
    ) -> Option<(SemanticAnchor, bool)> {
        let neighbor = node.sibling(if after { 1 } else { -1 });
        self.boundaries
            .iter()
            .find(|(at, end)| {
                if after == *end {
                    at == node
                } else {
                    neighbor.as_ref() == Some(at)
                }
            })
            .cloned()
    }

    pub(in crate::rich) fn selected_boundary_path(&self) -> Option<&SemanticAnchor> {
        self.boundary.as_ref().map(|(at, _)| at).or(self.selected_boundary_node())
    }

    pub(in crate::rich) fn selected_boundary_node(&self) -> Option<&SemanticAnchor> {
        self.boundary_node.as_ref().map(|node| &node.at)
    }

    pub(super) fn awaiting_boundary_delete(&self) -> bool {
        self.boundary_node.as_ref().is_some_and(|node| node.confirmation.is_some())
    }

    pub(super) fn boundary_from_text(
        &self,
        doc: &Document,
        head: &SemanticAnchor,
        after: bool,
    ) -> Option<(SemanticAnchor, bool)> {
        let mut node = head.clone();
        node.byte_in_value = 0;
        loop {
            if let Some(gap) = self.adjacent_gap(&node, after)
                && let Some((start, end)) = doc.rich_subtree_text_range(&node)
                && head == if after { &end } else { &start }
            {
                return Some(gap);
            }
            node.path.pop()?;
        }
    }

    pub(super) fn boundary_node_input(
        &mut self,
        ui: &mut Ui<'_>,
        document: &Document,
        input: Input,
        node: SemanticAnchor,
    ) -> Option<RichAction> {
        if input.composing {
            return None;
        }
        if [Key::Backspace, Key::Delete].iter().any(|&key| input.keys.contains(&key) && ui.input().has_fresh_key_press(key)) {
            return Some(RichAction::DeleteBoundaryNode { at: node, from: None });
        }
        let direction = input.keys.iter().find_map(|key| match key {
            Key::Left | Key::Up => Some(false),
            Key::Right | Key::Down | Key::Enter => Some(true),
            _ => None,
        });
        if let Some(forward) = direction {
            if let Some(gap) = self.adjacent_gap(&node, forward) {
                if input.keys.contains(&Key::Enter) {
                    return Some(RichAction::WriteAtBoundary {
                        at: gap.0,
                        after: gap.1,
                        text: String::new(),
                        slash: false,
                    });
                }
                self.select_boundary(gap);
            } else if let Some((first, last)) = node
                .sibling(if forward { 1 } else { -1 })
                .and_then(|neighbor| document.rich_subtree_text_range(&neighbor))
            {
                self.set_caret(if forward { first } else { last });
            }
            ui.request_repaint();
        }
        None
    }

    pub(super) fn boundary_input(
        &mut self,
        ui: &mut Ui<'_>,
        document: &Document,
        input: Input,
        at: SemanticAnchor,
        after: bool,
        document_path: Option<&std::path::Path>,
    ) -> Option<RichAction> {
        if input.paste {
            if input.composing {
                return None;
            }
            return super::clipboard::paste_boundary(
                &mut self.pending_paste,
                ui,
                document,
                at,
                after,
                input.text,
                document_path,
            );
        }
        if !input.text.is_empty() || (!input.composing && input.keys.contains(&Key::Enter)) {
            let query = input.slash_query();
            return Some(RichAction::WriteAtBoundary {
                at,
                after,
                slash: query.is_some(),
                text: if let Some(query) = query { query.to_owned() } else { input.text },
            });
        }
        if !input.composing {
            let backwards = input.keys.iter().find_map(|key| match key {
                Key::Left | Key::Up | Key::Backspace => Some(true),
                Key::Right | Key::Down | Key::Delete => Some(false),
                _ => None,
            });
            if let Some(backwards) = backwards {
                let target = match (after, backwards) {
                    (true, true) | (false, false) => Some(at),
                    (true, false) => at.sibling(1),
                    (false, true) => at.sibling(-1),
                };
                if let Some(target) = target.filter(|target| {
                    document
                        .rich_subtree_node(target)
                        .is_some_and(Block::is_structural_node)
                }) {
                    if !input
                        .keys
                        .iter()
                        .any(|key| matches!(key, Key::Backspace | Key::Delete))
                        && let Some((first, last)) = document.rich_subtree_text_range(&target)
                    {
                        self.set_caret(if backwards { last } else { first });
                    } else {
                        self.boundary_node = Some(BoundaryNode { at: target, confirmation: None, highlight_rect: None });
                    }
                    ui.request_repaint();
                }
            }
        }
        None
    }
}
