use super::*;

const COLORS: [(&str, u32); 5] = [
    ("橙色", 0xd97706),
    ("蓝色", 0x397bfa),
    ("绿色", 0x21865b),
    ("紫色", 0x8761c4),
    ("红色", 0xd74b55),
];

pub(in crate::rich::navigation) fn bookmark_color(id: u8) -> Color {
    Color::hex(COLORS.get(usize::from(id)).unwrap_or(&COLORS[0]).1)
}

impl Navigation {
    pub(super) fn bookmark_list(
        &mut self,
        ui: &mut Ui<'_>,
        document: &Document,
        selection: Range<usize>,
        palette: Palette,
        width: f32,
        height: f32,
    ) -> Option<Action> {
        let mut action = None;
        let mut remove = None;
        ui.row().w_fill().h(36).items_center().children(|ui| {
            let add_width = ui.measure_text(Font::ui(11.), "添加书签") + 27.;
            let add = glyph_control(
                ui,
                palette,
                "添加书签",
                Glyph::BookmarkPlus,
                add_width,
                26.,
                14.,
                None,
                true,
            );
            if activated(ui, &add) {
                self.command(NavigationAction::Bookmark, Some(selection), document);
                ui.request_repaint();
            }
            ui.spacer();
            if !self.bookmarks.entries.is_empty() {
                ui.text(self.bookmarks.entries.len())
                    .text_size(11)
                    .text_color(palette.faint);
            }
        });
        if self.bookmarks.entries.is_empty() {
            empty(ui, palette, "暂无书签", "选中文字或内容块添加书签");
            return None;
        }
        if self.surface.batch_remove {
            ui.text("点击 × 删除，点空白处或按 Esc 结束")
                .text_size(11)
                .text_color(palette.muted);
            if ui.key_pressed(Key::Escape) {
                self.surface.batch_remove = false;
            }
        }
        let mut rows: Vec<_> = self
            .bookmarks
            .entries
            .iter()
            .enumerate()
            .map(|(i, b)| (i, b.resolve(document.source())))
            .collect();
        rows.sort_by_key(|(_, target)| target.as_ref().map_or(usize::MAX, |t| t.start));
        let height = (height - 36.).max(30.).min(rows.len() as f32 * 30.);
        let mut scroll = ui.scroll().w_fill().h(height);
        if self.focus_bookmark
            && let Some(pos) = rows
                .iter()
                .position(|(i, _)| Some(*i) == self.selected_bookmark)
        {
            let offset = scroll.scroll_offset().unwrap_or_default();
            let top = pos as f32 * 30.;
            scroll = scroll.scroll_to_offset(offset.min(top).max(top + 30. - height).max(0.));
        }
        let mut delete_rects = Vec::new();
        scroll.children(|ui| {
            ui.column().w_fill().children(|ui| {
                for (i, target) in rows {
                    let bookmark = &self.bookmarks.entries[i];
                    ui.key(("bookmark-row", i), |ui| {
                        ui.row()
                            .w_fill()
                            .h(30)
                            .items_center()
                            .gap(2)
                            .children(|ui| {
                                let color = bookmark_color(bookmark.color);
                                let swatch = glyph_control(
                                    ui,
                                    palette,
                                    "书签颜色",
                                    Glyph::Bookmark,
                                    24.,
                                    26.,
                                    15.,
                                    Some(color),
                                    false,
                                );
                                if activated(ui, &swatch) {
                                    self.surface.bookmark_menu = Some((i, true, swatch.rect()));
                                    self.surface.batch_remove = false;
                                }
                                let selected = self.selected_bookmark == Some(i);
                                let label_width =
                                    width - 26. - if self.surface.batch_remove { 26. } else { 0. };
                                let r = if target.is_some() {
                                    label_button(
                                        ui,
                                        palette,
                                        &bookmark.label,
                                        12.,
                                        label_width,
                                        30.,
                                        selected,
                                    )
                                } else {
                                    ui.button(format!("{} · 内容已失效", bookmark.label))
                                        .w(label_width.max(1.))
                                        .small()
                                        .ghost()
                                        .disabled(true)
                                        .response()
                                };
                                if selected && std::mem::take(&mut self.focus_bookmark) {
                                    ui.focus(&r);
                                }
                                if activated(ui, &r)
                                    && let Some(range) = target
                                {
                                    self.selected_bookmark = Some(i);
                                    action = Some(Action::Jump(range));
                                }
                                if r.secondary_clicked()
                                    || swatch.secondary_clicked()
                                    || (r.focused() && ui.input().shift && ui.key_pressed(Key::F10))
                                {
                                    self.surface.bookmark_menu = Some((i, false, r.rect()));
                                }
                                if ui.key_pressed_on(&r, Key::Delete)
                                    || ui.key_pressed_on(&swatch, Key::Delete)
                                {
                                    remove = Some(i);
                                }
                                if self.surface.batch_remove {
                                    ui.spacer();
                                    let r =
                                        tool(ui, palette, "删除书签", IconName::Close, 24., 13.);
                                    delete_rects.push(r.rect());
                                    if r.clicked() {
                                        remove = Some(i);
                                    }
                                }
                            })
                    });
                }
            })
        });
        if self.surface.batch_remove
            && ui.input().pressed
            && !ui
                .pointer()
                .is_some_and(|(x, y)| delete_rects.iter().any(|r| r.contains(x, y)))
        {
            self.surface.batch_remove = false;
        }
        if let Some((i, colors, anchor)) = self
            .surface
            .bookmark_menu
            .filter(|(i, _, _)| *i < self.bookmarks.entries.len())
        {
            let (window_width, window_height) = ui.window_size();
            let x = anchor.x.min((window_width - 158.).max(0.));
            let y = anchor
                .bottom()
                .min((window_height - if colors { 164. } else { 110. }).max(0.));
            let (_, menu) = ui
                .overlay(Place::At(x, y))
                .w(156)
                .p(5)
                .rounded(8)
                .border(1, palette.border)
                .bg(palette.bar)
                .shadow_md()
                .children_with_response(|ui| {
                    if colors {
                        for (color, (label, rgb)) in COLORS.iter().enumerate() {
                            ui.row().items_center().gap(4).children(|ui| {
                                ui.icon(IconName::Bookmark)
                                    .size(15)
                                    .text_color(Color::hex(*rgb));
                                if ui.menu_item(label).clicked() {
                                    self.bookmarks.entries[i].color = color as u8;
                                    self.mark_bookmarks_changed();
                                    self.surface.bookmark_menu = None;
                                }
                            });
                        }
                    } else {
                        let target = self.bookmarks.entries[i].resolve(document.source());
                        if ui
                            .menu_item("跳转到书签")
                            .disabled(target.is_none())
                            .clicked()
                        {
                            action = target.map(Action::Jump);
                            self.selected_bookmark = Some(i);
                            self.surface.bookmark_menu = None;
                        }
                        if ui.menu_item("删除书签").icon(IconName::Trash).clicked() {
                            remove = Some(i);
                        }
                        ui.menu_separator();
                        if ui.menu_item("批量删除").clicked() {
                            self.surface.batch_remove = true;
                            self.surface.bookmark_menu = None;
                        }
                    }
                });
            if ui.key_pressed(Key::Escape)
                || (menu.rect().w > 0.
                    && ui.input().pressed
                    && ui.pointer().is_some_and(|(x, y)| {
                        !menu.rect().contains(x, y) && !anchor.contains(x, y)
                    }))
            {
                self.surface.bookmark_menu = None;
            }
        }
        if let Some(i) = remove {
            self.bookmarks.entries.remove(i);
            self.selected_bookmark = None;
            self.surface.bookmark_menu = None;
            self.mark_bookmarks_changed();
            if self.bookmarks.entries.is_empty() {
                self.surface.batch_remove = false;
            }
            ui.request_repaint();
        }
        action
    }

    fn mark_bookmarks_changed(&mut self) {
        self.marker_revision = None;
        self.quick_for = None;
        self.error = self.bookmarks.save().err().map(|e| e.to_string());
    }
}
