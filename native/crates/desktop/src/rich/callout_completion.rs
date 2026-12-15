use super::{
    RichAction,
    containers::{callout_icon_name, preset_color},
};
use crate::palette::Palette;
use cpui::{CursorIcon, Font, Key, Place, Rect, Ui};
use noteboard_document::{CalloutKind, Document, SemanticAnchor};

#[derive(Default)]
pub(super) struct Completion {
    marker: Option<Marker>,
}

struct Marker {
    revision: u64,
    caret: SemanticAnchor,
    choices: Vec<CalloutKind>,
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
            return;
        };
        let revision = document.revision();
        if self
            .marker
            .as_ref()
            .is_some_and(|marker| marker.revision == revision && marker.caret == *caret)
        {
            return;
        }
        let choices = document.callout_marker_choices(caret);
        self.marker = (!choices.is_empty()).then(|| Marker {
            revision,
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
        ui.key("callout-completion", |ui| {
            ui.overlay(Place::Below(caret))
                .w(280)
                .p(6)
                .bg(palette.paper)
                .border(1, palette.border)
                .rounded(10)
                .children(|ui| {
                    let (_, response) = ui.column().w_fill().gap(2).children_with_response(|ui| {
                        ui.text("提示块").text_sm().text_color(palette.muted);
                        for (index, &kind) in marker.choices.iter().enumerate() {
                            let label = kind.title();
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
                                    let accent = preset_color(kind, palette);
                                    p.bitmap(
                                        &callout_icon_name(kind).stroked_bitmap(accent, 22),
                                        Rect::new(8., 10., 20., 20.),
                                    );
                                    p.text(Font::ui(13.0).bold(), (38.0, 4.0), label, accent);
                                    p.text(
                                        Font::ui(12.0),
                                        (38.0, 21.0),
                                        description(kind),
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
        RichAction::CompleteCallout {
            anchor: self.caret.clone(),
            kind: self.choices[index],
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
