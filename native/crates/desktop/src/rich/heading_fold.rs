use crate::palette::Palette;
use crate::shell::disclosure;
use cpui::{Rect, Ui};
use noteboard_document::{BlockKind, Document};
use std::{collections::BTreeMap, ops::Range};

pub(super) const BUTTON_WIDTH: f32 = 22.0;

#[derive(Clone)]
struct Section {
    source: Range<usize>,
    end: usize,
}

/// Per-view state for top-level heading sections. Section bounds always refer
/// to the complete document, including descendants that are not mounted.
#[derive(Clone, Default)]
pub(super) struct Folds {
    revision: u64,
    sections: BTreeMap<usize, Section>,
    hidden: Vec<Range<usize>>,
}

impl Folds {
    pub(super) fn section(&self, index: usize) -> Option<Range<usize>> {
        Some(index..self.sections.get(&index)?.end)
    }

    pub(super) fn is_hidden(&self, index: usize) -> bool {
        let end = self.hidden.partition_point(|range| range.start <= index);
        end > 0 && self.hidden[end - 1].contains(&index)
    }

    pub(super) fn hidden_ranges(&self) -> &[Range<usize>] {
        &self.hidden
    }

    pub(super) fn sync(&mut self, document: &Document) {
        if self.revision == document.revision() {
            return;
        }
        let blocks = document.block_slice();
        let heading_at = |byte, at_start| {
            let byte = document.rebase_source_byte(self.revision, byte)?;
            let index = blocks.partition_point(|block| block.range.start <= byte).checked_sub(1)?;
            let block = &blocks[index];
            let edge = if at_start { block.range.start } else { block.range.end.checked_sub(1)? };
            (byte == edge && matches!(block.kind, BlockKind::Heading(_))).then_some(index)
        };
        let affected = self.sections.values().filter_map(|section| {
            // Inserting a blank before a heading can share its directive prefix.
            // The final byte of the original heading still follows the heading.
            heading_at(section.source.start, true)
                .or_else(|| heading_at(section.source.end.checked_sub(1)?, false))
        });
        self.rebuild(document, affected.collect());
    }

    pub(super) fn rebase_move(&mut self, document: &Document, mapping: &[(usize, usize)]) {
        let indices = mapping
            .iter()
            .filter_map(|(old, new)| self.sections.contains_key(old).then_some(*new))
            .collect();
        self.rebuild(document, indices);
    }

    pub(super) fn toggle(&mut self, document: &Document, heading: usize) {
        let mut indices: Vec<_> = self.sections.keys().copied().collect();
        match indices.binary_search(&heading) {
            Ok(at) => {
                indices.remove(at);
            }
            Err(at) => indices.insert(at, heading),
        }
        self.rebuild(document, indices);
    }

    /// Reveal the target's folded ancestors while retaining unrelated folds.
    pub(super) fn reveal(&mut self, index: usize) -> bool {
        if !self.is_hidden(index) {
            return false;
        }
        self.sections
            .retain(|&heading, section| heading >= index || section.end <= index);
        self.update_hidden();
        true
    }

    fn rebuild(&mut self, document: &Document, mut indices: Vec<usize>) {
        self.revision = document.revision();
        self.sections.clear();
        if !indices.is_empty() {
            indices.sort_unstable();
            indices.dedup();
            let mut indices = indices.into_iter().peekable();
            let blocks = document.block_slice();
            let mut active: Vec<(usize, u8)> = Vec::new();
            for (index, block) in blocks.iter().enumerate() {
                let folded = indices.next_if_eq(&index).is_some();
                let BlockKind::Heading(level) = block.kind else {
                    continue;
                };
                while active
                    .last()
                    .is_some_and(|&(_, previous)| previous >= level)
                {
                    let (heading, _) = active.pop().unwrap();
                    self.sections.insert(
                        heading,
                        Section {
                            source: blocks[heading].range.clone(),
                            end: index,
                        },
                    );
                }
                if folded {
                    active.push((index, level));
                }
            }
            for (heading, _) in active {
                self.sections.insert(
                    heading,
                    Section {
                        source: blocks[heading].range.clone(),
                        end: blocks.len(),
                    },
                );
            }
        }
        self.update_hidden();
    }

    fn update_hidden(&mut self) {
        self.hidden.clear();
        for (&heading, section) in &self.sections {
            let start = heading + 1;
            if start < section.end && self.hidden.last().is_none_or(|range| range.end <= heading) {
                self.hidden.push(start..section.end);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{palette::ThemeName, rich::RichView};
    use cpui::{App, Context, Offscreen};
    use noteboard_document::Format;

    struct Note {
        view: RichView,
        document: Document,
    }

    impl App for Note {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            self.view.show(
                ui,
                &self.document,
                self.document.revision(),
                0,
                0,
                ThemeName::ChenGuang.palette(),
                540.0,
                None,
            );
        }
    }

    #[test]
    fn heading_fold_buttons_keep_nested_state_and_reveal_jump_targets_without_edits() {
        let source = "# Parent\n\nBody\n\n## Child\n\nHidden target\n\n# Peer\n\nElsewhere";
        for format in [Format::Markdown, Format::NoteBoard] {
            let mut document = Document::empty(format);
            document.set_source(source).unwrap();
            document.mark_saved();
            let disk = document.try_serialize().unwrap();
            let mut note = Note {
                view: RichView::new(),
                document,
            };
            let mut ctx = Context::new(ThemeName::ChenGuang.theme());
            let mut target = Offscreen::new(800., 540., 1.).unwrap();
            let frames = |ctx: &mut Context, target: &mut Offscreen, note: &mut Note| {
                for _ in 0..4 {
                    ctx.frame(target, note);
                }
            };
            let click =
                |ctx: &mut Context, target: &mut Offscreen, note: &mut Note, label, index| {
                    let mut controls: Vec<_> = ctx
                        .accessibility()
                        .nodes
                        .iter()
                        .filter(|(_, node)| node.label() == Some(label))
                        .filter_map(|(_, node)| node.bounds())
                        .collect();
                    controls.sort_by(|a, b| a.y0.total_cmp(&b.y0));
                    let rect: cpui::accesskit::Rect = controls[index];
                    ctx.input.pointer = Some((
                        (rect.x0 + rect.x1) as f32 / 2.,
                        (rect.y0 + rect.y1) as f32 / 2.,
                    ));
                    ctx.frame(target, note);
                    ctx.input.pressed = true;
                    ctx.input.down = true;
                    ctx.frame(target, note);
                    ctx.input.down = false;
                    ctx.input.released = true;
                    frames(ctx, target, note);
                };
            frames(&mut ctx, &mut target, &mut note);
            assert_eq!(note.view.visible_blocks, [0, 1, 2, 3, 4, 5]);
            let heading = note
                .document
                .semantic_anchor_at(source.find("Child").unwrap())
                .unwrap();
            let line = note.view.editor.caret_rect(&heading).unwrap();
            let center = line.y + line.h * 0.5;
            assert!(
                ctx.accessibility().nodes.iter().any(|(_, node)| {
                    node.label() == Some("折叠章节")
                        && node.bounds().is_some_and(|rect| {
                            (((rect.y0 + rect.y1) * 0.5) as f32 - center).abs() <= 1.
                        })
                }),
                "the H2 fold target should be centered on its first line at {center}"
            );
            click(&mut ctx, &mut target, &mut note, "折叠章节", 1);
            assert_eq!(note.view.visible_blocks, [0, 1, 2, 4, 5]);
            click(&mut ctx, &mut target, &mut note, "折叠章节", 0);
            assert_eq!(note.view.visible_blocks, [0, 4, 5]);
            click(&mut ctx, &mut target, &mut note, "展开章节", 0);
            assert_eq!(note.view.visible_blocks, [0, 1, 2, 4, 5]);
            click(&mut ctx, &mut target, &mut note, "折叠章节", 0);

            let byte = source.find("Hidden target").unwrap();
            note.view.scroll_to_source(byte);
            frames(&mut ctx, &mut target, &mut note);
            assert_eq!(note.view.visible_blocks, [0, 1, 2, 3, 4, 5]);
            let caret = note.document.semantic_anchor_at(byte).unwrap();
            assert!(note.view.editor.caret_rect(&caret).is_some());

            click(&mut ctx, &mut target, &mut note, "折叠章节", 0);
            let (from, to) = note.view.editor.selection().unwrap();
            assert_eq!(from, to);
            assert_eq!(to.block_index, 0);
            assert_eq!(note.document.source(), source);
            assert_eq!(note.document.try_serialize().unwrap(), disk);
            assert!(!note.document.is_dirty());
        }
    }

    #[test]
    fn folds_follow_unchanged_headings_after_a_source_edit() {
        let source = "# Repeat\n\nFirst body\n\n# Repeat\n\nSecond body";
        let mut document = Document::open(Format::Markdown, source);
        let mut folds = Folds::default();
        folds.toggle(&document, 2);
        document.replace(0..0, "Preamble\n\n").unwrap();
        folds.sync(&document);
        assert_eq!(folds.section(3), Some(3..5));
        assert!(!folds.is_hidden(2));
        assert!(folds.is_hidden(4));
        let title_start = document.block_slice()[3].range.start;
        document
            .replace(title_start + 2..title_start + 8, "Updated")
            .unwrap();
        folds.sync(&document);
        assert_eq!(folds.section(3), Some(3..5));
        let range = document.block_slice()[3].range.clone();
        document.replace(range, "Replaced with prose").unwrap();
        folds.sync(&document);
        assert!(!folds.is_hidden(4));
    }
}

pub(super) fn button(
    ui: &mut Ui<'_>,
    palette: Palette,
    bounds: Rect,
    (line_top, line_height): (f32, f32),
    folded: bool,
) -> bool {
    let label = if folded {
        "展开章节"
    } else {
        "折叠章节"
    };
    let heading_hovered = ui
        .input()
        .pointer
        .is_some_and(|(x, y)| bounds.contains(x, y));
    let height = line_height.clamp(22., 30.);
    ui.key("heading-fold", |ui| {
        ui.stack()
            .size(BUTTON_WIDTH, height)
            .offset(-BUTTON_WIDTH, line_top + (line_height - height) * 0.5)
            .children(|ui| {
                let button = ui
                    .button("")
                    .aria_label(label)
                    .aria_value(if folded { "已折叠" } else { "已展开" })
                    .ghost()
                    .w(BUTTON_WIDTH)
                    .metrics(height, 0., 4., 12., 14.)
                    .colors(
                        palette.paper.alpha(0.),
                        palette.hover,
                        palette.active,
                        palette.muted,
                        palette.ink,
                    )
                    .response();
                let turn = disclosure::turn(ui, !folded);
                let visible = folded || heading_hovered || button.hovered() || button.focused();
                let alpha = ui.animate("heading-fold-opacity", f32::from(visible));
                if alpha > 0. {
                    ui.canvas(BUTTON_WIDTH, height).decorative().paint(|paint| {
                        disclosure::paint(
                            paint,
                            Rect::new(4., (height - 14.) * 0.5, 14., 14.),
                            palette.muted.alpha(alpha),
                            turn,
                            disclosure::ROUND,
                        );
                    });
                }
                button.clicked()
            })
    })
}
