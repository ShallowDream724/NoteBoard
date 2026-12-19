use super::*;

fn heading_rows(entries: &[Entry], collapsed: &BTreeSet<usize>) -> Vec<usize> {
    let mut hidden_below = None;
    let mut rows = Vec::new();
    for (i, entry) in entries.iter().enumerate() {
        if hidden_below.is_some_and(|level| entry.depth > level) {
            continue;
        }
        rows.push(i);
        hidden_below = collapsed
            .contains(&entry.range.start)
            .then_some(entry.depth);
    }
    rows
}

impl Navigation {
    pub(super) fn outline_list(
        &mut self,
        ui: &mut Ui<'_>,
        doc: &Document,
        version: u64,
        visible_byte: usize,
        offset: f32,
        palette: Palette,
        width: f32,
        height: f32,
    ) -> Option<Action> {
        self.update_outline(doc, version);
        if self.outline.is_empty() {
            empty(ui, palette, "暂无标题节点", "使用 # 或快捷键添加标题");
            return None;
        }
        if std::mem::take(&mut self.surface.rows_dirty) {
            self.surface.rows = heading_rows(&self.outline, &self.surface.collapsed);
        }
        let rows = &self.surface.rows;
        // Keep the clicked location current when the last heading cannot reach the top.
        let active = match self.surface.follow {
            Some((clicked, previous)) if previous.is_nan() || (previous - offset).abs() < 1. => {
                self.surface.follow = Some((clicked, offset));
                Some(clicked)
            }
            _ => {
                self.surface.follow = None;
                self.outline
                    .partition_point(|e| e.range.start <= visible_byte)
                    .checked_sub(1)
            }
        };
        let height = height.min(rows.len() as f32 * 26. + 4.);
        let mut scroll = ui.scroll().w_fill().h(height);
        let mut top = scroll.scroll_offset().unwrap_or_default();
        if self.surface.active != active {
            self.surface.active = active;
            if let Some(active) = active
                && let Ok(row) = rows.binary_search(&active)
            {
                let pos = row as f32 * 26.;
                top = top.min(pos).max(pos + 26. - height).max(0.);
                scroll = scroll.scroll_to_offset(top);
            }
        }
        let start = ((top / 26.) as usize).saturating_sub(1).min(rows.len());
        let end = (start + (height / 26.).ceil() as usize + 3).min(rows.len());
        let mut action = None;
        scroll.children(|ui| {
            ui.column().w_fill().py(2).children(|ui| {
                if start > 0 {
                    ui.column().h(start as f32 * 26.).children(|_| {});
                }
                for &i in &rows[start..end] {
                    let entry = &self.outline[i];
                    let indent = 6. + entry.depth as f32 * 10.;
                    let font = [15., 14., 13., 12., 12., 12.][entry.depth.min(5)];
                    ui.key(("outline-row", i), |ui| {
                        ui.row()
                            .w_fill()
                            .h(26)
                            .pl(indent)
                            .items_center()
                            .children(|ui| {
                                if self
                                    .outline
                                    .get(i + 1)
                                    .is_some_and(|child| child.depth > entry.depth)
                                {
                                    let folded =
                                        self.surface.collapsed.contains(&entry.range.start);
                                    let label = format!(
                                        "{}{}",
                                        if folded { "展开" } else { "收起" },
                                        entry.label
                                    );
                                    let turn = crate::shell::disclosure::turn(ui, !folded);
                                    let r = ui
                                        .canvas(16., 16.)
                                        .keys(&[Key::Enter, Key::Space])
                                        .aria_role(cpui::accesskit::Role::Button)
                                        .aria_label(&label)
                                        .paint(|p| {
                                            let color = if p.response().hovered()
                                                || p.response().focus_ring() > 0.
                                            {
                                                palette.ink
                                            } else {
                                                palette.faint
                                            };
                                            crate::shell::disclosure::paint(
                                                p,
                                                Rect::new(2., 2., 12., 12.),
                                                color,
                                                turn,
                                                crate::shell::disclosure::SOFT,
                                            );
                                        });
                                    if r.hovered() {
                                        ui.set_cursor(cpui::CursorIcon::Pointer);
                                    }
                                    if activated(ui, &r) {
                                        self.surface.rows_dirty = true;
                                        if folded {
                                            self.surface.collapsed.remove(&entry.range.start);
                                        } else {
                                            self.surface.collapsed.insert(entry.range.start);
                                        }
                                        ui.request_repaint();
                                    }
                                } else {
                                    ui.column().w(16).children(|_| {});
                                }
                                if let Some((_, text, focus)) = self
                                    .surface
                                    .rename
                                    .as_mut()
                                    .filter(|(index, _, _)| *index == i)
                                {
                                    let r = ui.text_input(text).small().w_fill().response();
                                    if std::mem::take(focus) {
                                        ui.focus(&r);
                                    } else if crate::rich::cancelled_input(ui, &r) {
                                        self.surface.rename = None;
                                    } else if r.submitted() || !r.focused() {
                                        if !text.trim().is_empty() && text != &entry.label {
                                            action = rename(doc, entry, text).map(Action::Edit);
                                        }
                                        self.surface.rename = None;
                                    }
                                } else {
                                    let r = label_button(
                                        ui,
                                        palette,
                                        &entry.label,
                                        font,
                                        width - indent - 16.,
                                        26.,
                                        Some(i) == active,
                                    );
                                    if r.double_clicked() {
                                        self.surface.rename = Some((i, entry.label.clone(), true));
                                        ui.request_repaint();
                                    } else if activated(ui, &r) {
                                        self.surface.follow = Some((i, f32::NAN));
                                        action = Some(Action::Jump(entry.range.clone()));
                                    }
                                }
                            })
                    });
                }
                if end < rows.len() {
                    ui.column()
                        .h((rows.len() - end) as f32 * 26.)
                        .children(|_| {});
                }
            });
        });
        if self.surface.rename.is_some() {
            self.surface.pin();
        }
        action
    }
}

fn rename(document: &Document, entry: &Entry, text: &str) -> Option<RichAction> {
    let (index, path) = entry.heading.as_ref()?;
    let block = document.block_slice().get(*index)?;
    let expected = block.node.as_ref()?;
    let mut replacement = expected.clone();
    let mut target = &mut replacement;
    for &child in path {
        target = target.get_mut("content")?.get_mut(child)?;
    }
    if kind(target) != "heading" {
        return None;
    }
    target["content"] = serde_json::json!([{"type":"text","text":text}]);
    Some(RichAction::RewriteBlock {
        range: block.range.clone(),
        path: path.clone(),
        expected: expected.clone(),
        replacement: Some(replacement),
    })
}
