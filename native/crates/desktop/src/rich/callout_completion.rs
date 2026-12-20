use super::RichAction;
use crate::palette::Palette;
use crate::source::{CompletionIcon, VisualHint, visual_hints};
use cpui::{CursorIcon, Font, Key, Place, Rect, Scrollbar, Sizing, Ui};
use noteboard_document::{CalloutKind, Document, SemanticAnchor};

const ROW_HEIGHT: f32 = 42.;

#[derive(Default)]
pub(super) struct Completion {
    marker: Option<Marker>,
    checked: Option<(u64, SemanticAnchor)>,
}

enum Candidate {
    Callout(CalloutKind),
    Declaration(VisualHint),
}

struct Marker {
    caret: SemanticAnchor,
    from: Option<SemanticAnchor>,
    choices: Vec<Candidate>,
    selected: Option<usize>,
    pointer: Option<(f32, f32)>,
    offset: f32,
    reveal: bool,
    popup: Rect,
}

pub(super) enum KeyAction {
    Continue,
    Choose(RichAction),
}

impl Completion {
    pub(super) fn under_pointer(&self, pointer: Option<(f32, f32)>) -> bool {
        self.marker.as_ref().is_some_and(|marker| {
            marker.selected.is_some() && pointer.is_some_and(|(x, y)| marker.popup.contains(x, y))
        })
    }

    pub(super) fn sync(&mut self, document: &Document, caret: Option<&SemanticAnchor>) {
        let Some(caret) = caret else {
            self.marker = None;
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
        let mut from = None;
        if choices.is_empty()
            && let Some(run) = document.writing_text(caret, 1024, 0)
            && let Some((offset, hints)) =
                visual_hints(&run.text[..run.cursor], run.starts_paragraph())
        {
            from = Some(run.anchor(offset));
            choices.extend(hints.into_iter().map(Candidate::Declaration));
        }
        self.marker = (!choices.is_empty()).then(|| Marker {
            from,
            caret: caret.clone(),
            choices,
            selected: Some(0),
            pointer: None,
            offset: 0.,
            reveal: true,
            popup: Rect::default(),
        });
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
    ) -> Option<RichAction> {
        let marker = self.marker.as_mut()?;
        let selected = marker.selected?;
        let mut clicked = None;
        let count = marker.choices.len();
        let (window_width, window_height) = ui.window_size();
        let available = ((window_height - 78.) / ROW_HEIGHT).floor().clamp(1., 6.) as usize;
        let height = available.min(count) as f32 * ROW_HEIGHT;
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
                    let header = if marker.from.is_some() {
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
                    let (_, viewport) = ui
                        .scroll()
                        .w_fill()
                        .h(height)
                        .scrollbar(Scrollbar::Auto)
                        .scrollbar_gutter()
                        .children_with_response(|ui| {
                            for (index, choice) in marker.choices.iter().enumerate() {
                                let response = ui.key(index, |ui| {
                                    draw_row(ui, choice, index == selected, palette)
                                });
                                if response.hovered() {
                                    ui.set_cursor(CursorIcon::Pointer);
                                }
                                if response.clicked() {
                                    clicked = Some(index);
                                }
                            }
                        });
                    let max_offset = (count as f32 * ROW_HEIGHT - height).max(0.);
                    let offset = ui.scroll_offset(&viewport).clamp(0., max_offset);
                    let bounds = viewport.rect();
                    if reveal {
                        let top = selected as f32 * ROW_HEIGHT;
                        let target = offset.clamp((top + ROW_HEIGHT - height).max(0.), top);
                        if target != offset {
                            ui.set_scroll_offset(&viewport, target);
                        }
                        marker.offset = target;
                    } else {
                        let wheel_over_header = pointer.is_some_and(|(x, y)| {
                            marker.popup.contains(x, y) && !bounds.contains(x, y)
                        });
                        let target = if wheel_over_header && ui.input().scroll != 0. {
                            (offset + ui.input().scroll).clamp(0., max_offset)
                        } else {
                            offset
                        };
                        if target != offset {
                            ui.set_scroll_offset(&viewport, target);
                        }
                        if target != marker.offset || moved {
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
                    }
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
            p.text(Font::ui(13.).bold(), (43., 4.), label, palette.ink);
            p.text(Font::ui(12.), (43., 22.), detail, palette.muted);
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
            Candidate::Declaration(hint) => RichAction::WriteText {
                from: self.from.clone().unwrap_or_else(|| self.caret.clone()),
                to: self.caret.clone(),
                text: hint.text.clone(),
                continuing: false,
            },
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
                        .show(ui, caret, ThemeName::ChenGuang.palette())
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
                    from: Some(anchor),
                    choices: hints.into_iter().map(Candidate::Declaration).collect(),
                    selected: Some(0),
                    pointer: None,
                    offset: 0.,
                    reveal: true,
                    popup: Rect::default(),
                }),
                checked: None,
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
