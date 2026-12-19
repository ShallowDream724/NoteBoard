//! Hover paste: Ctrl+V while the pointer rests on a cell, a photo or the end
//! of a collection places the clipboard's images there. Nothing previews a
//! paste, so replacing an image or extending a full collection asks first.

use super::{Origin, Part, Via, Zone, plan};
use crate::image_sources::image_items;
use crate::palette::Palette;
use crate::rich::{RichAction, RichView, assets, attr, kind};
use cpui::{Color, Key, Ui};
use noteboard_document::{Document, PlaceSource, PlaceTarget, SemanticAnchor};
use serde_json::Value;
use std::path::Path;

const DIALOG: &str = "noteboard-place-confirm";
const THUMB: f32 = 110.;
const THUMB_ROW: f32 = THUMB + 22.; // Label and its gap.

/// Staged images waiting on the confirmation card.
pub(in crate::rich) struct Confirm {
    nodes: Vec<Value>,
    target: PlaceTarget,
    revision: u64,
    stop_asking: bool,
}

impl super::State {
    pub(in crate::rich) fn confirm_pending(&self) -> bool {
        self.confirm.is_some()
    }
}

impl RichView {
    /// Takes the note's Ctrl+V when the pointer rests on media and the
    /// clipboard holds images. Text, and pastes elsewhere, stay at the caret.
    pub(in crate::rich) fn hover_paste(&mut self, ui: &Ui<'_>) -> Option<RichAction> {
        if !self.editor.pasting() || self.placement.active || self.placement.confirm.is_some() {
            return None;
        }
        let (x, y) = ui.pointer().filter(|&(x, y)| self.scroll.viewport.contains(x, y))?;
        let zone = match self.placement.zones.hit((x, y), None)?.zone {
            // The whole photo is the target: edge bands belong to drags.
            Zone::Photo { image, .. } => Zone::Photo { image, part: Part::Center },
            zone => zone,
        };
        let items = ui.clipboard_data().as_ref().map(image_items).unwrap_or_default();
        let origin = Origin::New { count: items.len() };
        let plan = plan(&origin, &zone, Via::HoverPaste, self.presentation.ask_before_replacing)
            .filter(|_| !items.is_empty())?;
        self.editor.cancel_paste();
        Some(RichAction::PlaceItems { items, target: plan.target, confirm: plan.confirm })
    }

    /// Asks before placing staged `nodes` at `target`, read at `revision`.
    pub(crate) fn confirm_placement(
        &mut self,
        nodes: Vec<Value>,
        target: PlaceTarget,
        revision: u64,
        ui: &mut Ui<'_>,
    ) {
        self.placement.confirm = Some(Confirm { nodes, target, revision, stop_asking: false });
        ui.open_dialog(DIALOG);
    }

    pub(in crate::rich) fn confirming(&self, ui: &Ui<'_>) -> bool {
        self.placement.confirm.is_some() && ui.is_dialog_open(DIALOG)
    }

    pub(in crate::rich) fn show_confirm(
        &mut self,
        ui: &mut Ui<'_>,
        document: &Document,
        palette: Palette,
        path: Option<&Path>,
    ) -> Option<RichAction> {
        let confirm = self.placement.confirm.as_mut()?;
        // The placement lease belongs to the source buffer. A single rich
        // document sync can include several edits to that buffer.
        if self.version != Some(confirm.revision) || !ui.is_dialog_open(DIALOG) {
            self.placement.confirm = None;
            ui.close_dialog(DIALOG);
            return None;
        }
        let card = Card::new(document, &confirm.target, &confirm.nodes);
        let accepted = card.show(ui, palette, path, &mut confirm.stop_asking)?;
        ui.close_dialog(DIALOG);
        let confirm = self.placement.confirm.take()?;
        accepted.then_some(RichAction::ConfirmPlace {
            source: PlaceSource::New(confirm.nodes),
            target: confirm.target,
            stop_asking: confirm.stop_asking,
        })
    }
}

/// What the card says and shows for one target.
struct Card<'a> {
    title: &'static str,
    action: &'static str,
    before: Option<&'a str>,
    after: Option<&'a str>,
    count: usize,
}

impl<'a> Card<'a> {
    fn new(document: &'a Document, target: &PlaceTarget, nodes: &'a [Value]) -> Self {
        let source = |at: &SemanticAnchor| {
            document.rich_subtree_node(at).map(|node| attr(node, "src")).filter(|src| !src.is_empty())
        };
        let (title, action, before) = match target {
            PlaceTarget::Cell { slot, .. } => {
                let mut image = slot.clone();
                image.path.push(0);
                ("替换这张图片？", "替换", source(&image))
            }
            PlaceTarget::Image { image, .. } => ("替换这张图片？", "替换", source(image)),
            PlaceTarget::Append { collection } => {
                let carousel = document
                    .rich_subtree_node(collection)
                    .is_some_and(|node| kind(node) == "imageCollection" && attr(node, "layout") == "carousel");
                if carousel {
                    ("在轮播末尾新增一页？", "新增", None)
                } else {
                    ("宫格已满，新增一行放入？", "新增", None)
                }
            }
            _ => ("放入图片？", "放入", None),
        };
        let after = nodes.first().map(|node| attr(node, "src")).filter(|src| !src.is_empty());
        Self { title, action, before, after, count: nodes.len() }
    }

    /// `Some(true)` to place, `Some(false)` to cancel.
    fn show(&self, ui: &mut Ui<'_>, p: Palette, path: Option<&Path>, stop_asking: &mut bool) -> Option<bool> {
        let font = ui.theme().font_size;
        let width = (ui.window_size().0 - 40.).clamp(1., 400.);
        let height = 2. + 48. + 3. * 16. + 28. + THUMB_ROW + 26. + 35.;
        let mut theme = ui.theme();
        theme.scrim = Color::hex(0).alpha(0.30);
        theme.radius_lg = 12.;
        theme.border_strong = p.border;
        ui.with_theme(theme, |ui| {
            ui.dialog(DIALOG).title(self.title).frame(width, height).children(|ui| {
                ui.column().w_fill().h_fill().p(24).gap(16).children(|ui| {
                    ui.row().w_fill().h(28).items_center().children(|ui| {
                        ui.text(self.title).text_size(18).font_bold().w_fill();
                    });
                    ui.row().w_fill().h(THUMB_ROW).gap(12).items_start().justify_center().children(|ui| {
                        if let Some(before) = self.before {
                            thumbnail(ui, p, before, path, "原图");
                            ui.column().h(THUMB).justify_center().children(|ui| {
                                ui.icon(cpui::IconName::ChevronRight).text_color(p.muted);
                            });
                        }
                        let label = if self.count > 1 { format!("新图（共 {} 张）", self.count) } else { "新图".into() };
                        if let Some(after) = self.after {
                            thumbnail(ui, p, after, path, &label);
                        }
                    });
                    let confirm_key = ui.row().w_fill().h(26).items_center().children(|ui| {
                        let mut controls = ui.theme();
                        controls.border_strong = p.faint;
                        ui.with_theme(controls, |ui| {
                            // CPUI activates a focused checkbox on Enter as well as
                            // Space. Enter accepts the card with its existing choice.
                            let mut checked = *stop_asking;
                            let checkbox = ui.checkbox(&mut checked, "以后不再询问").response();
                            let confirm_key = ui.key_pressed_on(&checkbox, Key::Enter);
                            if !confirm_key {
                                *stop_asking = checked;
                            }
                            confirm_key
                        })
                    });
                    ui.row().w_fill().justify_end().gap(8).children(|ui| {
                        let cancel = ui.button("取消").outline().metrics(35., 15., 6., font, 14.).clicked();
                        let accept = ui.button(self.action).primary().metrics(35., 15., 6., font, 14.).clicked()
                            || confirm_key || ui.key_pressed(Key::Enter);
                        if cancel { Some(false) } else if accept { Some(true) } else { None }
                    })
                })
            }).flatten()
        })
    }
}

fn thumbnail(ui: &mut Ui<'_>, p: Palette, src: &str, path: Option<&Path>, label: &str) {
    let size = THUMB;
    ui.column().w(size).gap(6).items_center().children(|ui| {
        ui.stack().size(size, size).rounded(8).border(1, p.border).bg(p.bar).overflow_hidden().children(|ui| {
            let ready = assets::Key::photo(src, path).ok().map(|key| assets::request(ui, key, true));
            if let Some(assets::Preview::Ready(image)) = ready {
                let (w, h) = image.logical_size;
                let scale = (size / w).min(size / h);
                ui.column().size(size, size).center().children(|ui| {
                    ui.image(&image.bitmap).size(w * scale, h * scale).alt(label);
                });
            }
        });
        ui.text(label).text_size(12).text_color(p.muted);
    });
}
