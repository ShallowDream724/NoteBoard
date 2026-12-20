use super::{EmbeddedKind, EmbeddedPane};
use crate::{
    Palette,
    app::{Desktop, panes::GroupId},
    file_preview::handoff_ui,
    format::FileKind,
    rich::handle_rich_action,
    session::View,
    source::markdown_toolbar::{self, Action as SourceTool},
    tab::{Tab, TabContent, TabId},
};
use cpui::{IconName, Rect, Style, Ui};
use noteboard_workspace::Encoding;

const TOOLS: f32 = 36.0;

impl Desktop {
    pub(super) fn editor_area(
        &mut self,
        ui: &mut Ui<'_>,
        group: GroupId,
        id: Option<TabId>,
        active: bool,
        width: f32,
        height: f32,
        palette: Palette,
        menu_open: &mut bool,
    ) -> Option<EmbeddedPane> {
        ui.container(
            Style::column()
                .size(width, height)
                .bg(palette.paper)
                .overflow_hidden(),
        )
        // Register the editor bounds for the floating toolbar handle, behind its children.
        .children_with_response(|ui| {
            let Some(id) = id else {
                self.welcome(ui, width, height, palette);
                return None;
            };
            let kind = self.tab(id).map(|tab| tab.format.kind);
            if self.tab(id).is_some_and(|tab| tab.parked) {
                if active {
                    self.search.focused = false;
                }
                let can_redo = self
                    .tab(id)
                    .and_then(|tab| tab.path.as_deref())
                    .is_some_and(|path| self.can_restore_import(path));
                let can_undo = self.tab(id).and_then(|tab| tab.path.as_deref())
                    .is_some_and(|path| self.can_restore_trash(path));
                ui.container(Style::column().size(width, height).center().gap(8))
                    .children(|ui| {
                        if can_undo {
                            ui.heading("文件已移到回收站");
                            ui.text("撤销删除可恢复此文件。").muted();
                        } else if can_redo {
                            ui.heading("已撤销粘贴");
                            ui.text("重做粘贴可恢复此文件。").muted();
                        } else {
                            ui.heading("文件已移出工作区");
                        }
                    });
                return None;
            }
            let ready = self.tab(id).is_some_and(|tab| tab.ready().is_some());
            let rich_presentation = crate::rich::Presentation::new(self.preferences.values());
            let saving = self.files.busy || self.saving.contains(&id);
            let banner_height = self.external_banner(ui, id);
            let banner_height = if let Some(target) = self.tab(id).and_then(|t| match &t.content {
                TabContent::Comparison(c) => c.external_target(),
                _ => None,
            }) {
                self.external_compare_actions(ui, target);
                banner_height + 38.
            } else {
                banner_height
            };
            let height = (height - banner_height).max(1.0);
            let view = self.tab(id).filter(|_| ready).map(|tab| tab.view);
            let has_toolbar = view == Some(View::Note)
                || view == Some(View::Source) && kind == Some(FileKind::Markdown);
            let collapsed = has_toolbar && self.panes.toolbar_collapsed(group);
            let tool_height = match view.filter(|_| !collapsed) {
                Some(View::Note) => {
                    self.editor_toolbar(ui, group, id, width, palette, saving);
                    TOOLS
                }
                Some(View::Source) if kind == Some(FileKind::Markdown) => {
                    self.markdown_source_toolbar(ui, group, id, width, palette, saving);
                    TOOLS
                }
                _ => 0.0,
            };

            let search_height = if active && self.search.open
                && ready
                && self.tab(id).is_some_and(|tab| tab.view == View::Source)
            {
                let search_height = if self.search.replace { 77.0 } else { 41.0 };
                self.search_bar(ui, width, search_height, palette, saving);
                search_height
            } else {
                0.0
            };
            let height = (height - tool_height - search_height).max(1.0);
            let focus = active && std::mem::take(&mut self.focus_editor);
            let bindings = self.preferences.bindings().clone();
            let source_presentation = crate::source::Presentation::new(self.preferences.values());
            let mut embedded = None;
            let mut issue = None;
            let mut rich_link = None;
            let mut encoding = None;
            let mut retry = false;
            let mut open_large = false;
            let mut cancel_large = false;
            let mut external = None;
            let mut place_items = None;
            let mut stop_asking = false;
            #[cfg(windows)]
            let mut edit_image = false;
            #[cfg(windows)]
            let mut edit_document_image = None;
            #[cfg(windows)]
            if kind == Some(FileKind::Specialty) {
                if !active {
                    ui.container(Style::column().size(width, height).center()).children(|ui| {
                        ui.text("点击继续编辑图片").muted();
                    });
                    return None;
                }
                if let Some(error) = self.specialties.errors.get(&id) {
                    let retry = ui
                        .container(Style::column().size(width, height).center().gap(10))
                        .children(|ui| {
                            ui.heading("无法打开编辑器");
                            ui.text(error).muted().w((width - 60.0).min(500.0));
                            ui.button("重试").outline().clicked()
                        });
                    if retry {
                        self.specialties.errors.remove(&id);
                    }
                    return None;
                }
                let loading = self.specialties.image_loading(id, ui);
                let (_, canvas) = ui
                    .container(Style::column().size(width, height).center().gap(16).bg(palette.paper))
                    .children_with_response(|ui| {
                        if loading {
                            if let Some(frame) = self.specialties.opening_frame(id) {
                                let (w, h) = frame.size();
                                let fit = ((width - 64.).max(1.) / w as f32)
                                    .min((height - 112.).max(1.) / h as f32)
                                    .min(1.);
                                ui.image(frame).size(w as f32 * fit, h as f32 * fit);
                            }
                            ui.text("正在打开图片编辑器…").text_size(13).muted();
                        }
                    });
                return Some(EmbeddedPane {
                    id,
                    kind: EmbeddedKind::Specialty,
                    rect: canvas.rect(),
                });
            }
            #[cfg(windows)]
            let html_notice = self
                .tab(id)
                .filter(|tab| tab.view == View::Html)
                .and_then(Tab::ready)
                .and_then(|loaded| self.html.script_notice(id, loaded.source.revision()));
            #[cfg(windows)]
            let mut open_saved_html = None;
            ui.key(("document", id), |ui| {
                let Some(tab) = self.tab_mut(id) else { return };
                if let Some(preview) = &mut tab.preview {
                    #[cfg(windows)]
                    {
                        edit_image = preview.ui_with_image_edit(ui, width, height, active && !saving);
                    }
                    #[cfg(not(windows))]
                    preview.ui_in(ui, width, height);
                    return;
                }
                if kind == Some(FileKind::External) {
                    if let Some(path) = &tab.path
                        && let Some(action) = handoff_ui(ui, path, &tab.title, width, height)
                    {
                        external = Some((action, path.clone()));
                    }
                    return;
                }
                let view = tab.view;
                let diagram_kind = tab.format.diagram();
                let path = tab.resource_path().map(ToOwned::to_owned);
                let title = tab.title.clone();
                let delimited = tab.delimited.as_mut();
                match &mut tab.content {
                    TabContent::Release(page) => page.show(ui, width, height),
                    TabContent::Comparison(comparison) => {
                        comparison.show(ui, palette, width, height, source_presentation, &bindings, focus);
                    }
                    TabContent::Dormant | TabContent::Loading => {
                        ui.container(Style::row().size(width, height).center().gap(10))
                            .children(|ui| {
                                ui.spinner().size(17);
                                ui.text("正在打开文件…").muted();
                            });
                    }
                    TabContent::LargeFile { size, .. } => {
                        ui.container(Style::column().size(width, height).center().gap(12))
                            .children(|ui| {
                                ui.heading("打开大文件");
                                ui.text(format_args!("{title} · {:.1} MB", *size as f64 / (1024. * 1024.)))
                                    .w((width - 48.).clamp(1., 460.)).truncate();
                                ui.row().gap(8.).children(|ui| {
                                    cancel_large = ui.button("取消").ghost().clicked();
                                    open_large = ui.button("继续打开").primary().clicked();
                                });
                            });
                    }
                    TabContent::Failed(error) => {
                        ui.container(Style::column().size(width, height).center().gap(11))
                            .children(|ui| {
                                ui.heading(format!("无法打开 {title}"));
                                ui.text(error).muted().w((width - 60.0).min(510.0));
                                let anchor = ui.button("选择编码").outline().response();
                                *menu_open |= ui
                                    .dropdown_menu(&anchor)
                                    .children(|ui| {
                                        for item in [
                                            Encoding::Utf8,
                                            Encoding::Utf8Bom,
                                            Encoding::Utf16Le,
                                            Encoding::Utf16Be,
                                            Encoding::Gbk,
                                        ] {
                                            if ui.menu_item(item.label()).clicked() {
                                                encoding = Some(item);
                                            }
                                        }
                                    })
                                    .is_some();
                                retry = ui.button("重试").ghost().clicked();
                            });
                    }
                    TabContent::Ready(loaded) => {
                        loaded.source.configure(if kind == Some(FileKind::Markdown) {
                            source_presentation.for_markdown(rich_presentation)
                        } else {
                            source_presentation
                        });
                        if let Some(block) = &mut loaded.block {
                            block.source.configure(source_presentation);
                            block.source.set_shortcuts(&bindings, true);
                        }
                        ui.container(Style::column().size(width, height).overflow_hidden())
                            .disabled(saving)
                            .children(|ui| match view {
                                View::Source => {
                                    loaded.source.set_shortcuts(&bindings, kind == Some(FileKind::Source));
                                    loaded.source.set_markdown_shortcuts(kind.is_some_and(|kind| kind.note().is_some()));
                                    #[cfg(windows)]
                                    loaded.source.allow_image_paste(!saving && kind.is_some_and(|kind| kind.note().is_some()));
                                    loaded.source.set_pane_passive(!active);
                                    if let (Some(diagram), Some(language)) = (&mut loaded.diagram, diagram_kind) {
                                        diagram.show(ui, &mut loaded.source, language, palette, width, height, focus && !saving, path.as_deref());
                                    } else {
                                        loaded.source.show(ui, palette, width, height, focus && !saving);
                                    }
                                    loaded.source.set_pane_passive(false);
                                    #[cfg(windows)]
                                    if let Some(error) = loaded.source.take_image_paste_error() {
                                        issue = Some(error);
                                    }
                                }
                                View::Html => {
                                    if !active {
                                        loaded.source.set_pane_passive(true);
                                        loaded.source.show(ui, palette, width, height, false);
                                        loaded.source.set_pane_passive(false);
                                        return;
                                    }
                                    #[cfg(windows)]
                                    let height = if let Some(message) = html_notice {
                                        const NOTICE_HEIGHT: f32 = 38.0;
                                        ui.row()
                                            .w_fill()
                                            .h(NOTICE_HEIGHT)
                                            .px(12.)
                                            .gap(8.)
                                            .items_center()
                                            .children(|ui| {
                                                ui.text(message).w_fill().truncate();
                                                if let Some(saved) = &tab.path
                                                    && ui.button("在浏览器中打开")
                                                        .outline()
                                                        .small()
                                                        .aria_label("在浏览器中打开已保存的 HTML")
                                                        .tooltip("用系统默认应用打开已保存的 HTML")
                                                        .clicked()
                                                {
                                                    open_saved_html = Some(saved.clone());
                                                }
                                            });
                                        (height - NOTICE_HEIGHT).max(1.0)
                                    } else {
                                        height
                                    };
                                    let canvas = ui
                                        .canvas(width, height)
                                        .aria_label("HTML 预览")
                                        .paint(|painter| {
                                            painter.rect(
                                                Rect::new(0.0, 0.0, width, height),
                                                palette.paper,
                                            );
                                        });
                                    embedded = Some(EmbeddedPane {
                                        id,
                                        kind: EmbeddedKind::Html,
                                        rect: canvas.rect(),
                                    });
                                }
                                View::Delimited => {
                                    if let Some(preview) = delimited {
                                        preview.ui(ui, height, loaded.source.revision(), || {
                                            loaded.source.text()
                                        });
                                    }
                                }
                                View::Note => {
                                    if loaded.awaiting_markdown() {
                                        ui.container(Style::row().size(width, height).center().gap(10))
                                            .children(|ui| {
                                                ui.spinner().size(17);
                                                ui.text("正在排版文档…").muted();
                                            });
                                        return;
                                    }
                                    let panel = if loaded.block.is_some() {
                                        block_panel(ui, loaded, width, height, palette, active)
                                    } else {
                                        0.0
                                    };
                                    if let Err(error) = loaded.sync_note() {
                                        issue = Some(error);
                                        return;
                                    }
                                    let selection = loaded.source.selection();
                                    let caret = loaded.source.caret();
                                    let anchor = if caret == selection.start {
                                        selection.end
                                    } else {
                                        selection.start
                                    };
                                    if let Some(note) = &mut loaded.note {
                                        note.view.configure(rich_presentation);
                                        note.view.set_shortcuts(&bindings);
                                        note.view.set_pane_passive(!active);
                                    }
                                    if focus
                                        && loaded.block.is_none()
                                        && let Some(note) = &mut loaded.note
                                    {
                                        note.view.restore_keyboard_focus(&note.document, caret);
                                    }
                                    let action = loaded.note.as_mut().and_then(|note| {
                                        let action = note.view.show_in_pane(
                                            ui,
                                            &note.document,
                                            loaded.source.revision(),
                                            caret,
                                            anchor,
                                            palette,
                                            (width, (height - panel).max(1.0)),
                                            path.as_deref(),
                                        );
                                        note.view.set_pane_passive(false);
                                        action
                                    });
                                    if active && let Some(action) = action {
                                        match action {
                                            crate::rich::RichAction::FollowLink(href) => {
                                                rich_link = Some(href);
                                            }
                                            #[cfg(windows)]
                                            crate::rich::RichAction::EditImage(target) => {
                                                edit_document_image = Some(target);
                                            }
                                            crate::rich::RichAction::PlaceItems { items, target, confirm } => {
                                                place_items = Some((items, target, confirm));
                                            }
                                            action => {
                                                stop_asking |= matches!(
                                                    action,
                                                    crate::rich::RichAction::ConfirmPlace { stop_asking: true, .. }
                                                );
                                                if let Err(error) = handle_rich_action(loaded, action) {
                                                    issue = Some(error);
                                                }
                                            }
                                        }
                                        ui.request_repaint();
                                    }
                                    if active && let Some(note) = &loaded.note {
                                        *menu_open |= note.view.dialog_open(ui);
                                    }
                                }
                            });
                    }
                }
            });
            if collapsed && format_bar_handle(ui, width, banner_height + search_height, palette) {
                self.panes.set_toolbar_collapsed(group, false);
                ui.request_repaint();
            }
            #[cfg(windows)]
            if let Some(path) = open_saved_html
                && let Err(error) = crate::platform::open_external(&path)
            {
                self.report(format!("打开 HTML 失败：{error}"), true);
            }
            if active && let Some(error) = issue {
                self.report_edit_issue(id, format!("无法更新正文：{error}"));
            }
            if let Some((items, target, confirm)) = place_items {
                self.place_items(id, items, target, confirm, ui);
            }
            if stop_asking {
                self.stop_asking_before_replacing_images(ui);
            }
            if let Some(href) = rich_link {
                self.follow_rich_link(id, &href, false, ui);
            }
            if let Some((action, path)) = external
                && let Err(error) = action.perform(&path)
            {
                self.report(error, true);
            }
            if retry || encoding.is_some() {
                self.load_tab(id, encoding, ui);
            }
            if open_large {
                self.approve_large_file(id, ui);
            } else if cancel_large {
                self.request_close(crate::app::CloseTarget::Tab(id), ui);
            }
            #[cfg(windows)]
            if edit_image {
                self.edit_image(id, ui);
            }
            #[cfg(windows)]
            if let Some(target) = edit_document_image {
                self.edit_document_image(id, target, ui);
            }
            embedded
        })
        .0
    }

    pub(super) fn follow_rich_link(
        &mut self,
        id: TabId,
        href: &str,
        reference: bool,
        ui: &mut Ui<'_>,
    ) {
        use crate::rich::links::{self, Target};
        use std::path::Path;

        let directory = self
            .tab(id)
            .and_then(Tab::resource_path)
            .and_then(Path::parent)
            .or(self.tree.root.as_deref());
        match links::target(href, directory) {
            Ok(Target::External(url)) => links::open_external(&url),
            Ok(Target::Anchor(name)) => {
                let offset = self
                    .tab(id)
                    .and_then(Tab::ready)
                    .and_then(|loaded| links::anchor(&loaded.note.as_ref()?.document, &name));
                if let Some(offset) = offset {
                    if reference {
                        self.reference.scroll_to_source(offset);
                    } else if let Some(note) = self
                        .tab_mut(id)
                        .and_then(Tab::ready_mut)
                        .and_then(|loaded| loaded.note.as_mut())
                    {
                        note.view.scroll_to_source(offset);
                    }
                    ui.request_repaint();
                } else {
                    self.report(format!("找不到页内锚点：{name}"), true);
                }
            }
            Ok(Target::File(path)) => {
                if path.is_file() {
                    self.open_file(&path, ui);
                } else {
                    let mut fallback = path.as_os_str().to_os_string();
                    fallback.push(".md");
                    let fallback = std::path::PathBuf::from(fallback);
                    if fallback.is_file() {
                        self.open_file(&fallback, ui);
                    } else {
                        self.report(format!("无法打开链接：{}", path.display()), true);
                    }
                }
            }
            Err(error) => self.report(error, true),
        }
    }

    fn editor_toolbar(
        &mut self,
        ui: &mut Ui<'_>,
        group: GroupId,
        id: TabId,
        width: f32,
        palette: Palette,
        saving: bool,
    ) {
        let Some(loaded) = self.tab(id).and_then(Tab::ready) else {
            return;
        };
        let Some(note) = &loaded.note else { return };
        let history = [self.can_replay_history_for(id, false), self.can_replay_history_for(id, true)];
        let (action, collapse) = format_bar(ui, width, palette, saving, |ui| {
            ui.key(("rich-format", id), |ui| {
                note.view.formatting_toolbar(
                    ui,
                    &note.document,
                    loaded.source.caret(),
                    palette,
                    history,
                )
            })
        });
        if collapse {
            self.panes.set_toolbar_collapsed(group, true);
        }
        if action.is_some() && !self.activate_toolbar_pane(ui, group, id) {
            return;
        }
        if let Some(crate::rich::RichAction::History { redo }) = action {
            self.history(redo, ui);
        } else if let Some(action) = action
            && let Some(loaded) = self.tab_mut(id).and_then(Tab::ready_mut)
            && let Err(error) = loaded
                .sync_note()
                .and_then(|()| handle_rich_action(loaded, action))
        {
            self.report_edit_issue(id, format!("无法编辑正文：{error}"));
        }
    }

    fn markdown_source_toolbar(
        &mut self,
        ui: &mut Ui<'_>,
        group: GroupId,
        id: TabId,
        width: f32,
        palette: Palette,
        saving: bool,
    ) {
        let history = [self.can_replay_history_for(id, false), self.can_replay_history_for(id, true)];
        let ((action, inserted_image), collapse) = format_bar(ui, width, palette, saving, |ui| {
            ui.key(("markdown-source-format", id), |ui| {
                let action = markdown_toolbar::show(ui, palette, history);
                let Some(tab) = self.tab_mut(id).filter(|_| !saving) else {
                    return (None, false);
                };
                let picked = markdown_toolbar::picked_image(ui);
                let path = picked.as_ref().and_then(|_| tab.resource_path()).map(ToOwned::to_owned);
                let Some(loaded) = tab.ready_mut() else {
                    return (None, false);
                };
                if matches!(action, Some(SourceTool::PickImage)) {
                    markdown_toolbar::pick_image(ui, &loaded.source);
                    return (None, false);
                }
                let inserted_image = picked.is_some_and(|picked| {
                    markdown_toolbar::insert_picked_image(ui, picked, &mut loaded.source, path.as_deref())
                });
                (action, inserted_image)
            })
        });
        if collapse {
            self.panes.set_toolbar_collapsed(group, true);
        }
        if (action.is_some() || inserted_image) && !self.activate_toolbar_pane(ui, group, id) {
            return;
        }
        match action {
            Some(SourceTool::History(redo)) => self.history(redo, ui),
            Some(SourceTool::Edit(command)) => {
                if let Some(loaded) = self.tab_mut(id).and_then(Tab::ready_mut) {
                    loaded.source.apply_markdown_style(command);
                }
            }
            _ if inserted_image => {}
            _ => return,
        }
        self.focus_editor = true;
        ui.request_repaint();
    }

    fn activate_toolbar_pane(&mut self, ui: &Ui<'_>, group: GroupId, id: TabId) -> bool {
        if self.panes.active != group {
            self.activate_in_group(group, id, ui);
        }
        self.panes.active == group && self.active == Some(id)
    }

    fn search_bar(
        &mut self,
        ui: &mut Ui<'_>,
        width: f32,
        height: f32,
        palette: Palette,
        saving: bool,
    ) {
        let mut backwards = false;
        let mut forwards = false;
        let mut closed = false;
        let mut replace = false;
        let mut replace_all = false;
        let mut toggle_replace = false;
        let mut focused = false;
        ui.container(
            Style::column()
                .size(width, height)
                .px(11)
                .py(4)
                .gap(4)
                .bg(palette.bar),
        )
        .disabled(saving)
        .children(|ui| {
            ui.container(Style::row().items_center().w_fill().h(33).gap(4))
                .children(|ui| {
                    let input = ui
                        .text_input(&mut self.search.query)
                        .placeholder("查找文本")
                        .icon(IconName::Search)
                        .w((width - 190.0).clamp(110.0, 330.0))
                        .small()
                        .response();
                    if std::mem::take(&mut self.search.focus) {
                        ui.focus(&input);
                    }
                    focused |= input.focused();
                    forwards = input.submitted();
                    backwards = ui
                        .button("上一个")
                        .icon(IconName::ChevronUp)
                        .icon_only()
                        .small()
                        .ghost()
                        .tooltip("上一个匹配项")
                        .clicked();
                    forwards |= ui
                        .button("下一个")
                        .icon(IconName::ChevronDown)
                        .icon_only()
                        .small()
                        .ghost()
                        .tooltip("下一个匹配项")
                        .clicked();
                    toggle_replace = mode_button(ui, "替换", self.search.replace);
                    ui.spacer();
                    closed = ui
                        .button("关闭查找")
                        .icon(IconName::Close)
                        .icon_only()
                        .small()
                        .ghost()
                        .tooltip("关闭查找")
                        .clicked();
                });
            if self.search.replace {
                ui.container(Style::row().items_center().w_fill().h(31).gap(6))
                    .children(|ui| {
                        let input = ui
                            .text_input(&mut self.search.replacement)
                            .placeholder("替换为")
                            .w((width - 190.0).clamp(110.0, 330.0))
                            .small()
                            .response();
                        replace = input.submitted()
                            || ui.button("替换当前匹配项").small().outline().clicked();
                        replace_all = ui.button("全部替换").small().outline().clicked();
                        focused |= input.focused();
                    });
            }
        });
        self.search.focused = focused;
        replace_all |= !saving && self.search.replace && focused
            && !self.preferences.is_open(ui)
            && self.preferences.bindings().matches(ui.input(), "search.replaceAll");
        if replace_all {
            self.replace_all();
        } else if backwards || forwards {
            self.find(backwards);
        }
        if replace && !replace_all {
            self.replace_one();
        }
        if closed {
            self.search.open = false;
            self.focus_editor = true;
        }
        if toggle_replace {
            self.search.replace = !self.search.replace;
        }
    }
}

fn format_bar_handle(ui: &mut Ui<'_>, pane_width: f32, top: f32, palette: Palette) -> bool {
    let Some(area) = ui.container_rect() else {
        // A sidebar or split change can give this pane a new layout identity.
        ui.request_repaint();
        return false;
    };
    let zone = Rect::new(area.x, area.y + top, pane_width, TOOLS).intersect(area);
    let natural_width = 94.0_f32.min((pane_width - 12.).max(1.));
    let button = Rect::new(area.x + (pane_width - natural_width) * 0.5, zone.y + 6., natural_width, 24.);
    let near = ui.watch_hover(zone) || ui.pointer().is_some_and(|(x, y)| zone.contains(x, y));
    let over = ui.pointer().is_some_and(|(x, y)| button.contains(x, y));
    let motion = cpui::Motion::new(0.15).cubic_bezier(0.25, 0.1, 0.25, 1.);
    let visible = ui.animate_with("format-reveal", f32::from(near), motion);
    if visible <= 0. { return false; }
    let hover = ui.animate_with("format-hover", f32::from(over), motion);
    let width = natural_width + hover * 4.;
    let fill = palette.paper.mix(palette.bar, hover);
    let frame = Style::row().absolute().offset((pane_width - width) * 0.5, top + 6.)
        .rounded(13.).border(1, palette.border.mix(palette.accent, hover))
        .bg(fill).opacity(visible * (0.85 + 0.15 * hover));
    ui.container(frame).shadow_sm().children(|ui| {
        ui.button("展开操作栏")
            .icon(IconName::ChevronDown)
            .ghost()
            .colors(fill, fill, palette.active, palette.muted, palette.accent)
            .metrics(24., 9., 12., 11., 13.)
            .w(width)
            .clicked()
    })
}

fn format_bar<R>(
    ui: &mut Ui<'_>,
    width: f32,
    palette: Palette,
    disabled: bool,
    content: impl FnOnce(&mut Ui<'_>) -> R,
) -> (R, bool) {
    let compact = width < 150.;
    let (left, right, handle) = if compact { (3., 3., 25.) } else { (10., 8., 29.) };
    let (result, collapse) = ui
        .column()
        .size(width, TOOLS)
        .overflow_hidden()
        .bg(palette.bar)
        .children(|ui| {
            let action = ui
                .row()
                .items_center()
                .size(width, TOOLS - 1.0)
                .pl(left)
                .pr(right)
                .gap(2)
                .children(|ui| {
                    let action = ui.row()
                        .size((width - left - right - handle - 2.).max(1.), TOOLS - 1.)
                        .items_center()
                        .gap(2)
                        .overflow_hidden()
                        .disabled(disabled)
                        .children(content);
                    let collapse = ui.button("收起操作栏")
                        .ghost()
                        .w(handle)
                        .metrics(28., 0., 5., 12., 15.)
                        .icon(IconName::ChevronUp)
                        .icon_only()
                        .tooltip("收起操作栏")
                        .clicked();
                    (action, collapse)
                });
            ui.canvas(width, 1.0)
                .paint(|p| p.rect(Rect::new(0.0, 0.0, width, 1.0), palette.border));
            action
        });
    if collapse {
        ui.request_repaint();
    }
    (result, collapse)
}

fn mode_button(ui: &mut Ui<'_>, text: &str, active: bool) -> bool {
    let button = ui.button(text).small();
    if active {
        button.outline().clicked()
    } else {
        button.ghost().clicked()
    }
}

#[cfg(test)]
mod rich_history_tests {
    use super::*;
    use crate::{format::FileFormat, rich::RichAction};

    #[test]
    fn markdown_source_toolbar_formats_the_selection_and_undoes_without_rewriting_bytes() {
        use crate::palette::ThemeName;
        use cpui::{Context, Offscreen};
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("note.md");
        let source = "# 标题\r\n\r\n左边 文字 右边\r\n\r\n-   保留\n";
        std::fs::write(&path, source).unwrap();
        let mut desktop = Desktop::new(vec![path], false);
        let mut context = Context::new(ThemeName::ChenGuang.theme());
        let mut surface = Offscreen::new(1040.0, 620.0, 1.0).unwrap();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(8);
        let id = loop {
            context.frame(&mut surface, &mut desktop);
            if let Some(tab) = desktop.active_tab().filter(|tab| tab.ready().is_some()) {
                break tab.id;
            }
            assert!(std::time::Instant::now() < deadline, "note did not open");
            std::thread::sleep(std::time::Duration::from_millis(4));
        };
        desktop.set_view(View::Source);
        let start = source.find("文字").unwrap();
        desktop.tab_mut(id).unwrap().ready_mut().unwrap().source
            .select_range(start..start + "文字".len());
        for _ in 0..3 {
            context.frame(&mut surface, &mut desktop);
        }
        let click = |context: &mut Context, surface: &mut Offscreen, desktop: &mut Desktop, label| {
            let bounds = context.accessibility().nodes.iter()
                .find(|(_, node)| node.label() == Some(label))
                .and_then(|(_, node)| node.bounds())
                .unwrap_or_else(|| panic!("missing Markdown toolbar button {label}"));
            context.input.pointer = Some((
                ((bounds.x0 + bounds.x1) * 0.5) as f32,
                ((bounds.y0 + bounds.y1) * 0.5) as f32,
            ));
            context.input.down = true;
            context.input.pressed = true;
            context.frame(surface, desktop);
            context.input.down = false;
            context.input.released = true;
            context.frame(surface, desktop);
            context.frame(surface, desktop);
        };
        click(&mut context, &mut surface, &mut desktop, "加粗 (Ctrl+B)");
        let loaded = desktop.tab(id).and_then(Tab::ready).unwrap();
        assert_eq!(loaded.source.text(), source.replace("文字", "**文字**"));
        assert_eq!(loaded.source.selection(), start + 2..start + 2 + "文字".len());
        click(&mut context, &mut surface, &mut desktop, "撤销 (Ctrl+Z)");
        assert_eq!(desktop.tab(id).and_then(Tab::ready).unwrap().source.text(), source);
    }

    #[test]
    fn rich_link_click_opens_a_local_tab_and_keeps_the_origin_available() {
        use crate::palette::ThemeName;
        use cpui::{Context, Offscreen};
        let directory = tempfile::tempdir().unwrap();
        let origin = directory.path().join("起点.md");
        let target = directory.path().join("中文 笔记.md");
        let source = "[进入笔记](<中文 笔记.md>)\n";
        std::fs::write(&origin, source).unwrap();
        std::fs::write(&target, "# 目标文档\n").unwrap();
        let mut desktop = Desktop::new(vec![origin], false);
        let mut context = Context::new(ThemeName::ChenGuang.theme());
        let mut surface = Offscreen::new(920.0, 580.0, 1.0).unwrap();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(8);
        let bounds = loop {
            context.frame(&mut surface, &mut desktop);
            if let Some(bounds) = context
                .accessibility()
                .nodes
                .iter()
                .find(|(_, node)| node.label() == Some("正文段落"))
                .and_then(|(_, node)| node.bounds())
            {
                break bounds;
            }
            std::thread::sleep(std::time::Duration::from_millis(4));
            assert!(std::time::Instant::now() < deadline, "origin note did not render");
        };
        let id = desktop.active.unwrap();
        context.input.pointer = Some((bounds.x0 as f32 + 10.0, bounds.y0 as f32 + 10.0));
        context.input.command = true;
        context.input.pressed = true;
        context.input.down = true;
        context.frame(&mut surface, &mut desktop);
        context.input.released = true;
        context.input.down = false;
        context.frame(&mut surface, &mut desktop);
        assert_eq!(
            desktop.active_tab().and_then(|tab| tab.path.as_deref()),
            Some(target.as_path()),
        );
        assert_eq!(
            desktop.tab(id).and_then(Tab::ready).unwrap().source.text(),
            source,
        );
    }

    #[test]
    fn semantic_paste_is_one_shared_source_history_entry() {
        let mut tab = Tab::draft(1, FileFormat::draft(FileKind::Markdown));
        let loaded = tab.ready_mut().unwrap();
        let source = "甲乙\n\n丙丁";
        loaded.source.replace(0..0, source);
        loaded.sync_note().unwrap();
        loaded.mark_saved();
        let document = &loaded.note.as_ref().unwrap().document;
        let from = document.semantic_anchor_at("甲".len()).unwrap();
        let to = document.semantic_anchor_at("甲乙\n\n丙".len()).unwrap();
        let revision = loaded.source.revision();
        handle_rich_action(
            loaded,
            RichAction::ReplaceSelection {
                from,
                to,
                text: "一\n二".into(),
            },
        )
        .unwrap();
        assert_eq!(loaded.source.revision(), revision + 1);
        let edited = loaded.source.text();
        assert!(edited.contains("甲一"));
        assert!(edited.contains("二丁"));
        assert!(loaded.source.undo());
        loaded.sync_note().unwrap();
        assert_eq!(loaded.source.text(), source);
        assert_eq!(loaded.note.as_ref().unwrap().document.source(), source);
        assert!(loaded.source.is_saved());
        assert!(loaded.source.redo());
        loaded.sync_note().unwrap();
        assert_eq!(loaded.source.text(), edited);
        assert_eq!(loaded.note.as_ref().unwrap().document.source(), edited);
    }

    #[test]
    fn table_merge_and_split_write_distinct_undoable_edits() {
        use noteboard_document::TableEdit;
        let mut tab = Tab::draft(1, FileFormat::draft(FileKind::Markdown));
        let loaded = tab.ready_mut().unwrap();
        let source = "| 项目 | 结果 |\n| --- | --- |\n| 甲 | 乙 |\n| 丙 | 丁 |\n";
        loaded.source.replace(0..0, source);
        loaded.sync_note().unwrap();
        loaded.mark_saved();
        handle_rich_action(
            loaded,
            RichAction::Table {
                index: 0,
                path: Vec::new(),
                operation: TableEdit::Merge {
                    rows: 1..3,
                    columns: 0..2,
                },
            },
        )
        .unwrap();
        let merged = loaded.source.text();
        assert_ne!(merged, source);
        let table = loaded.note.as_ref().unwrap().document.block_slice()[0]
            .node
            .as_ref()
            .unwrap();
        assert_eq!(table["content"][1]["content"][0]["attrs"]["rowspan"], 2);
        assert_eq!(table["content"][1]["content"][0]["attrs"]["colspan"], 2);
        handle_rich_action(
            loaded,
            RichAction::Table {
                index: 0,
                path: Vec::new(),
                operation: TableEdit::Split { row: 1, column: 0 },
            },
        )
        .unwrap();
        assert_ne!(loaded.source.text(), merged);
        assert!(loaded.source.undo());
        assert_eq!(loaded.source.text(), merged);
        assert!(loaded.source.undo());
        assert_eq!(loaded.source.text(), source);
        assert!(loaded.source.is_saved());
    }
}

fn block_panel(
    ui: &mut Ui<'_>,
    loaded: &mut crate::tab::LoadedTab,
    width: f32,
    height: f32,
    palette: Palette,
    active: bool,
) -> f32 {
    let mut apply = false;
    let mut cancel = false;
    let panel = height.mul_add(0.42, 0.0).clamp(110.0, 252.0);
    ui.container(Style::column().size(width, panel).bg(palette.sidebar))
        .children(|ui| {
            ui.container(Style::row().items_center().size(width, 34).px(10).gap(7))
                .children(|ui| {
                    ui.text("编辑正文段落").text_size(13).font_semibold();
                    ui.spacer();
                    cancel = ui.button("取消").ghost().small().clicked();
                    apply = ui.button("应用修改").primary().small().clicked();
                });
            if let Some(block) = &mut loaded.block {
                let focus = active && std::mem::take(&mut block.focus);
                block.source.set_pane_passive(!active);
                block.source.show(ui, palette, width, panel - 34.0, focus);
                block.source.set_pane_passive(false);
            }
        });
    if apply {
        loaded.apply_block();
    }
    if cancel {
        loaded.block = None;
    }
    panel
}
