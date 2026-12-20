use super::{
    RichAction,
    containers::{callout_icon_name, preset_color},
};
use crate::palette::Palette;
use crate::source::{VisualHint, visual_hints};
use cpui::{CursorIcon, Font, Key, Place, Rect, Ui};
use noteboard_document::{CalloutKind, Document, SemanticAnchor};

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
    last_hover: Option<usize>,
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
        if self.checked.as_ref().is_some_and(|(v, at)| *v == revision && at == caret) {
            return;
        }
        self.checked = Some((revision, caret.clone()));
        let mut choices: Vec<_> = document.callout_marker_choices(caret)
            .into_iter().map(Candidate::Callout).collect();
        let mut from = None;
        if choices.is_empty() && let Some(run) = document.writing_text(caret, 1024, 0)
            && let Some((offset, hints)) = visual_hints(&run.text[..run.cursor], run.starts_paragraph())
        {
            from = Some(run.anchor(offset));
            choices.extend(hints.into_iter().map(Candidate::Declaration));
        }
        self.marker = (!choices.is_empty()).then(|| Marker {
            from,
            caret: caret.clone(),
            choices,
            selected: Some(0),
            last_hover: None,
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
        let mut hover = None;
        let mut clicked = None;
        let mut popup = Rect::default();
        let count = marker.choices.len();
        let available = ((ui.window_size().1 - 78.) / 42.).floor().clamp(1., 6.) as usize;
        let first = selected.saturating_sub(available - 1);
        ui.key("callout-completion", |ui| {
            ui.overlay(Place::Below(caret))
                .w(280)
                .p(6)
                .bg(palette.paper)
                .border(1, palette.border)
                .rounded(10)
                .children(|ui| {
                    let (_, response) = ui.column().w_fill().gap(2).children_with_response(|ui| {
                        let header = if marker.from.is_some() { "语法补全" } else { "提示块" };
                        ui.text(if count > available {
                            format!("{header}    {} / {count}", selected+1)
                        } else { header.to_owned() }).text_sm().text_color(palette.muted);
                        for (index, choice) in marker.choices.iter().enumerate().skip(first).take(available) {
                            let (label, detail, icon, accent) = match choice {
                                Candidate::Callout(kind) => (kind.title(), description(*kind),
                                    callout_icon_name(*kind), preset_color(*kind, palette)),
                                Candidate::Declaration(hint) => (hint.label.as_str(), hint.detail,
                                    crate::glyphs::Glyph::Code, palette.accent),
                            };
                            let response = ui
                                .canvas(266.0, 40.0)
                                .aria_role(cpui::accesskit::Role::Button)
                                .aria_label(label)
                                .paint(|p| {
                                    if index == selected {
                                        p.rounded(
                                            Rect::new(0.0, 0.0, 266.0, 40.0),
                                            6.0,
                                            palette.hover,
                                        );
                                    }
                                    p.bitmap(
                                        &icon.stroked_bitmap(accent, 22),
                                        Rect::new(8., 10., 20., 20.),
                                    );
                                    p.text(Font::ui(13.0).bold(), (38.0, 4.0), label, accent);
                                    p.text(
                                        Font::ui(12.0),
                                        (38.0, 21.0),
                                        detail,
                                        palette.muted,
                                    );
                                });
                            if response.hovered() {
                                hover = Some(index);
                                ui.set_cursor(CursorIcon::Pointer);
                            }
                            if response.clicked() {
                                clicked = Some(index);
                            }
                        }
                    });
                    popup = response.rect();
                });
        });
        if popup != marker.popup {
            marker.popup = popup;
            ui.request_repaint();
        }
        if let Some(index) = hover.filter(|&index| Some(index) != marker.last_hover) {
            marker.selected = Some(index);
            ui.request_repaint();
        }
        marker.last_hover = hover;
        clicked.map(|index| marker.choose(index))
    }
}

impl Marker {
    fn choose(&mut self, index: usize) -> RichAction {
        self.selected = None;
        match &self.choices[index] {
            Candidate::Callout(kind) => RichAction::CompleteCallout {
                anchor: self.caret.clone(), kind: *kind,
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
