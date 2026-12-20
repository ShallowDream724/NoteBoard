use super::RichAction;
use crate::palette::Palette;
use crate::source::ColorHint;
use crate::source::{CompletionIcon, VisualHint, paint_completion_number, visual_hints_at};
use cpui::{CursorIcon, Font, Key, Place, Rect, Scrollbar, Sizing, Ui};
use noteboard_document::{CalloutKind, Document, SemanticAnchor};
use std::ops::Range;

const ROW_HEIGHT: f32 = 42.;

#[derive(Default)]
pub(super) struct Completion {
    marker: Option<Marker>,
    color: Option<(ColorHint, SemanticAnchor, SemanticAnchor)>,
    checked: Option<(u64, SemanticAnchor)>,
}

enum Candidate {
    Callout(CalloutKind),
    Declaration(VisualHint),
}

struct Marker {
    caret: SemanticAnchor,
    replace: Option<(SemanticAnchor, SemanticAnchor)>,
    choices: Vec<Candidate>,
    selected: Option<usize>,
    pointer: Option<(f32, f32)>,
    offset: f32,
    reveal: bool,
    popup: Rect,
    viewport: Rect,
    numbered: Range<usize>,
}

pub(super) enum KeyAction {
    Continue,
    Choose(RichAction),
}

impl Completion {
    pub(super) fn under_pointer(&self, pointer: Option<(f32, f32)>) -> bool {
        self.color
            .as_ref()
            .is_some_and(|(hint, ..)| hint.engaged(pointer))
            || self.marker.as_ref().is_some_and(|marker| {
                marker.selected.is_some()
                    && pointer.is_some_and(|(x, y)| marker.popup.contains(x, y))
            })
    }

    pub(super) fn sync(&mut self, document: &Document, caret: Option<&SemanticAnchor>) {
        let Some(caret) = caret else {
            self.marker = None;
            self.color = None;
            self.checked = None;
            return;
        };
        let revision = document.revision();
        if self
            .checked
            .as_ref()
            .is_some_and(|(v, at)| *v == revision && at == caret)
        {
            return;
        }
        self.checked = Some((revision, caret.clone()));
        let mut choices: Vec<_> = document
            .callout_marker_choices(caret)
            .into_iter()
            .map(Candidate::Callout)
            .collect();
        let mut replace = None;
        self.color = None;
        if choices.is_empty()
            && let Some(run) = document.writing_text(caret, 1024, 1024)
        {
            self.color = ColorHint::at(&run.text, run.cursor, run.starts_paragraph()).map(|hint| {
                let from = run.anchor(hint.range.start);
                let to = run.anchor(hint.range.end);
                (hint, from, to)
            });
            if let Some((range, hints)) =
                visual_hints_at(&run.text, run.cursor, run.starts_paragraph())
            {
                replace = Some((run.anchor(range.start), run.anchor(range.end)));
                choices.extend(hints.into_iter().map(Candidate::Declaration));
            }
        }
        self.marker = (!choices.is_empty()).then(|| Marker {
            replace,
            caret: caret.clone(),
            choices,
            selected: Some(0),
            pointer: None,
            offset: 0.,
            reveal: true,
            popup: Rect::default(),
            viewport: Rect::default(),
            numbered: 0..0,
        });
    }

    pub(super) fn choose_number(&mut self, slot: usize) -> Option<RichAction> {
        let marker = self.marker.as_mut()?;
        marker.selected?;
        let index = marker.numbered.clone().nth(slot)?;
        Some(marker.choose(index))
    }

    pub(super) fn key(&mut self, key: Key) -> Option<KeyAction> {
        let marker = self.marker.as_mut()?;
        let selected = marker.selected?;
        match key {
            Key::Enter | Key::Tab => return Some(KeyAction::Choose(marker.choose(selected))),
            Key::Escape => marker.selected = None,
            Key::Up => {
                marker.selected = Some((selected + marker.choices.len() - 1) % marker.choices.len())
            }
            Key::Down => marker.selected = Some((selected + 1) % marker.choices.len()),
            _ => return None,
        }
        marker.reveal = marker.selected.is_some();
        Some(KeyAction::Continue)
    }

    pub(super) fn show(
        &mut self,
        ui: &mut Ui<'_>,
        caret: Rect,
        palette: Palette,
        focus: &mut bool,
    ) -> Option<RichAction> {
        if let Some((hint, from, to)) = &mut self.color {
            let (change, refocus) = hint.show(ui, caret);
            if refocus {
                *focus = true;
                ui.request_repaint();
            }
            if hint.open || change.is_some() {
                self.marker = None;
                return change.map(|text| RichAction::ReplaceSelection {
                    from: from.clone(),
                    to: to.clone(),
                    text,
                });
            }
        }
        let marker = self.marker.as_mut()?;
        let selected = marker.selected?;
        let mut clicked = None;
        let count = marker.choices.len();
        let (window_width, window_height) = ui.window_size();
        let available = ((window_height - 78.) / ROW_HEIGHT).floor().clamp(1., 6.) as usize;
        let visible = available.min(count);
        let height = visible as f32 * ROW_HEIGHT;
        let width = (window_width - 16.).clamp(1., 280.);
        let reveal = std::mem::take(&mut marker.reveal);
        let pointer = ui.pointer();
        let moved = pointer != marker.pointer;
        marker.pointer = pointer;
        let (_, popup) = ui.key("callout-completion", |ui| {
            ui.overlay(Place::Below(caret))
                .w(width)
                .p(6)
                .bg(palette.paper)
                .border(1, palette.border)
                .rounded(10)
                .children_with_response(|ui| {
                    let header = if marker.replace.is_some() {
                        "语法补全"
                    } else {
                        "提示块"
                    };
                    ui.text(if count > available {
                        format!("{header}    {} / {count}", selected + 1)
                    } else {
                        header.to_owned()
                    })
                    .text_sm()
                    .text_color(palette.muted);
                    let wheel = ui.input().scroll;
                    let mut scroll = ui
                        .scroll()
                        .w_fill()
                        .h(height)
                        .scrollbar(Scrollbar::Auto)
                        .scrollbar_gutter();
                    let max_offset = (count - visible) as f32 * ROW_HEIGHT;
                    let offset = scroll.scroll_offset().unwrap_or_default().clamp(0., max_offset);
                    let target = if reveal {
                        let top = selected as f32 * ROW_HEIGHT;
                        offset.clamp((top + ROW_HEIGHT - height).max(0.), top)
                    } else if pointer.is_some_and(|(x, y)| {
                        marker.popup.contains(x, y) && !marker.viewport.contains(x, y)
                    }) {
                        (offset + wheel).clamp(0., max_offset)
                    } else {
                        offset
                    };
                    if matches!(marker.choices.first(), Some(Candidate::Declaration(hint)) if hint.numbered) {
                        let first = (target / ROW_HEIGHT).round() as usize;
                        marker.numbered = first..first + visible;
                    }
                    let (_, viewport) = scroll.children_with_response(|ui| {
                            for (index, choice) in marker.choices.iter().enumerate() {
                                let response = ui.key(index, |ui| {
                                    let slot = marker.numbered.contains(&index)
                                        .then(|| index - marker.numbered.start);
                                    draw_row(ui, choice, index == selected, slot, palette)
                                });
                                if response.hovered() {
                                    ui.set_cursor(CursorIcon::Pointer);
                                }
                                if response.clicked() {
                                    clicked = Some(index);
                                }
                            }
                        });
                    let bounds = viewport.rect();
                    marker.viewport = bounds;
                    if target != offset {
                        ui.set_scroll_offset(&viewport, target);
                    }
                    if !reveal && (target != marker.offset || moved) {
                            let first = (target / ROW_HEIGHT).floor() as usize;
                            let last = (((target + height) / ROW_HEIGHT).ceil() as usize)
                                .saturating_sub(1)
                                .min(count - 1);
                            let next = pointer.filter(|&(x, y)| bounds.contains(x, y)).map_or(
                                selected.clamp(first, last),
                                |(_, y)| {
                                    (((target + y - bounds.y) / ROW_HEIGHT) as usize).min(count - 1)
                                },
                            );
                            if next != selected {
                                marker.selected = Some(next);
                                ui.request_repaint();
                            }
                    }
                    marker.offset = target;
                })
        });
        let popup = popup.rect();
        if popup != marker.popup {
            marker.popup = popup;
            ui.request_repaint();
        }
        clicked.map(|index| marker.choose(index))
    }
}

fn draw_row(
    ui: &mut Ui<'_>,
    choice: &Candidate,
    selected: bool,
    number: Option<usize>,
    palette: Palette,
) -> cpui::Response {
    let (label, detail, icon) = match choice {
        Candidate::Callout(kind) => (
            kind.title(),
            description(*kind),
            CompletionIcon::Callout(*kind),
        ),
        Candidate::Declaration(hint) => (hint.label.as_str(), hint.detail, hint.icon),
    };
    ui.canvas(Sizing::FILL, ROW_HEIGHT)
        .aria_role(cpui::accesskit::Role::Button)
        .aria_label(label)
        .paint(|p| {
            let (width, _) = p.size();
            if selected {
                p.rounded(Rect::new(0., 0., width, ROW_HEIGHT), 6., palette.selected);
            }
            p.rounded(Rect::new(5., 6., 30., 30.), 6., palette.border);
            p.rounded(
                Rect::new(6., 7., 28., 28.),
                5.,
                if selected { palette.bar } else { palette.paper },
            );
            icon.paint(p, Rect::new(11.5, 12.5, 17., 17.), palette, selected);
            let end = if number.is_some() {
                width - 25.
            } else {
                width - 6.
            };
            if end > 43. {
                p.text_clipped_x(
                    Font::ui(13.).bold(),
                    (43., 4.),
                    label,
                    palette.ink,
                    43.0..end,
                );
                p.text_clipped_x(Font::ui(12.), (43., 22.), detail, palette.muted, 43.0..end);
            }
            if let Some(slot) = number {
                paint_completion_number(p, width - 21., 13., slot, palette);
            }
        })
}

impl Marker {
    fn choose(&mut self, index: usize) -> RichAction {
        self.selected = None;
        match &self.choices[index] {
            Candidate::Callout(kind) => RichAction::CompleteCallout {
                anchor: self.caret.clone(),
                kind: *kind,
            },
            Candidate::Declaration(hint) => {
                let (from, to) = self.replace.clone().expect("declaration replacement");
                RichAction::WriteText {
                    from,
                    to,
                    text: hint.text.clone(),
                    continuing: false,
                }
            }
        }
    }
}

fn description(kind: CalloutKind) -> &'static str {
    match kind {
        CalloutKind::Note => "备注与补充信息",
        CalloutKind::Tip => "建议与小技巧",
        CalloutKind::Important => "重要信息",
        CalloutKind::Warning => "需要注意的风险",
        CalloutKind::Caution => "谨慎操作",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::palette::ThemeName;
    use crate::source::visual_hints;
    use cpui::{App, Context, Offscreen};

    #[test]
    fn visual_menu_keeps_wheel_input_inside_its_viewport_at_high_dpi() {
        struct Page {
            completion: Completion,
            document_scroll: f32,
            choice: Option<RichAction>,
        }

        impl App for Page {
            fn ui(&mut self, ui: &mut Ui<'_>) {
                let (_, document) = ui.scroll().w_fill().h(480.).children_with_response(|ui| {
                    ui.column().h(1600.).children(|_| {});
                });
                self.document_scroll = ui.scroll_offset(&document);
                for key in ui.input().keys.clone() {
                    if let Some(KeyAction::Choose(action)) = self.completion.key(key) {
                        self.choice = Some(action);
                    }
                }
                let caret = Rect::new(50., 40., 1., 20.);
                if let Some(action) =
                    self.completion
                        .show(ui, caret, ThemeName::ChenGuang.palette(), &mut false)
                {
                    self.choice = Some(action);
                }
            }
        }

        let anchor = SemanticAnchor::block(0);
        let (_, hints) = visual_hints(":::", true).unwrap();
        let mut page = Page {
            completion: Completion {
                marker: Some(Marker {
                    caret: anchor.clone(),
                    replace: Some((anchor.clone(), anchor)),
                    choices: hints.into_iter().map(Candidate::Declaration).collect(),
                    selected: Some(0),
                    pointer: None,
                    offset: 0.,
                    reveal: true,
                    popup: Rect::default(),
                    viewport: Rect::default(),
                    numbered: 0..0,
                }),
                ..Completion::default()
            },
            document_scroll: 0.,
            choice: None,
        };
        let mut ctx = Context::new(ThemeName::ChenGuang.theme());
        let mut target = Offscreen::new(640., 480., 1.5).unwrap();
        let frames = |ctx: &mut Context, target: &mut Offscreen, page: &mut Page| {
            for _ in 0..4 {
                ctx.frame(target, page);
            }
        };
        frames(&mut ctx, &mut target, &mut page);
        let popup = page.completion.marker.as_ref().unwrap().popup;
        ctx.input.pointer = Some((popup.x + 65., popup.y + 42.));
        for _ in 0..3 {
            ctx.input.scroll = 14.;
            frames(&mut ctx, &mut target, &mut page);
        }
        let marker = page.completion.marker.as_ref().unwrap();
        assert!((marker.offset - ROW_HEIGHT).abs() < 1.);
        assert_eq!(marker.selected, Some(1));
        assert_eq!(marker.numbered, 1..7);
        assert_eq!(page.document_scroll, 0.);

        ctx.input.scroll = 2000.;
        frames(&mut ctx, &mut target, &mut page);
        ctx.input.scroll = 50.;
        frames(&mut ctx, &mut target, &mut page);
        assert_eq!(page.document_scroll, 0.);
        assert!(page.completion.marker.as_ref().unwrap().offset > ROW_HEIGHT);

        ctx.input.pointer = Some((500., 400.));
        ctx.input.scroll = 50.;
        frames(&mut ctx, &mut target, &mut page);
        assert!(page.document_scroll > 0.);

        let marker = page.completion.marker.as_ref().unwrap();
        for _ in marker.selected.unwrap()..marker.choices.len() {
            ctx.input.keys.push(Key::Down);
        }
        frames(&mut ctx, &mut target, &mut page);
        let marker = page.completion.marker.as_ref().unwrap();
        assert_eq!(marker.selected, Some(0));
        assert_eq!(marker.offset, 0.);
        ctx.input.keys.push(Key::Enter);
        frames(&mut ctx, &mut target, &mut page);
        assert!(
            matches!(page.choice, Some(RichAction::WriteText { ref text, .. }) if text.starts_with(" pic"))
        );
    }
}
