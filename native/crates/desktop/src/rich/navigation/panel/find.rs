use super::*;

impl Navigation {
    pub(super) fn find_list(
        &mut self,
        ui: &mut Ui<'_>,
        document: &Document,
        version: u64,
        palette: Palette,
        height: f32,
    ) -> Option<Action> {
        let mut chosen = None;
        let mut close = false;
        ui.row().w_fill().items_center().children(|ui| {
            let r = ui
                .text_input(&mut self.query)
                .small()
                .w_fill()
                .placeholder("查找正文")
                .aria_label("查找正文")
                .response();
            close = crate::rich::cancelled_input(ui, &r) || ui.key_pressed(Key::Escape);
            if std::mem::take(&mut self.focus_query) {
                ui.focus(&r);
            }
            let prev = tool(ui, palette, "上一个", IconName::ChevronUp, 24., 14.).clicked()
                || r.submitted() && ui.input().shift;
            let next = tool(ui, palette, "下一个", IconName::ChevronDown, 24., 14.).clicked()
                || r.submitted();
            if self
                .matches_for
                .as_ref()
                .is_none_or(|(rev, q)| *rev != version || q != &self.query)
            {
                self.matches = matches(document, self.query.trim());
                self.matches_for = Some((version, self.query.clone()));
                self.selected_match = None;
            }
            let count = self.matches.len();
            if count > 0 && (prev || next) {
                chosen = Some(match (self.selected_match, prev) {
                    (None, true) => count - 1,
                    (None, false) => 0,
                    (Some(i), true) => (i + count - 1) % count,
                    (Some(i), false) => (i + 1) % count,
                });
            }
        });
        if close {
            ui.take_key(Key::Escape);
            self.panel = self.before_find.take();
            self.selected_match = None;
            ui.request_repaint();
            return None;
        }
        if self.matches.is_empty() && !self.query.trim().is_empty() {
            ui.text("正文没有匹配项").text_color(palette.faint);
        }
        if !self.matches.is_empty() {
            let height = (self.matches.len() as f32 * 26.).min((height - 28.).max(26.));
            let mut scroll = ui.scroll().w_fill().h(height);
            if let Some(index) = chosen {
                let pos = index as f32 * 26.;
                let top = scroll.scroll_offset().unwrap_or_default();
                scroll = scroll.scroll_to_offset(top.min(pos).max(pos + 26. - height).max(0.));
            }
            scroll.children(|ui| {
                ui.column().w_fill().children(|ui| {
                    for (i, e) in self.matches.iter().enumerate() {
                        let row = ui
                            .button(&e.label)
                            .small()
                            .ghost()
                            .w_fill()
                            .tooltip(&e.label);
                        let row = if self.selected_match == Some(i) {
                            row.colors(
                                palette.active,
                                palette.hover,
                                palette.active,
                                palette.accent,
                                palette.ink,
                            )
                        } else {
                            row
                        };
                        if row.clicked() {
                            chosen = Some(i);
                        }
                    }
                });
            });
        }
        if let Some(index) = chosen {
            self.selected_match = Some(index);
            self.center_match = true;
            self.focus_query = true;
            ui.request_repaint();
        }
        None
    }
}
