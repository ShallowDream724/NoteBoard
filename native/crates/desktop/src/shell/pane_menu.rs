use cpui::{IconName, Ui};

use crate::{
    app::{
        Desktop, display_path,
        panes::{Batch, DragTab, Side},
    },
    reference::ReferencePane,
    tab::Tab,
};

pub(super) enum Action {
    Pin,
    Split(Side, bool),
    Reference,
    Merge,
    Separate,
    Save,
    SaveAs,
    Rename,
    CopyName,
    CopyPath,
    Reveal,
    Close,
    Batch(Batch),
}

impl Desktop {
    pub(super) fn pane_tab_menu(
        &self,
        ui: &mut Ui<'_>,
        handle: DragTab,
        tab: &Tab,
    ) -> Option<Action> {
        let mut action = None;
        let DragTab(group, id) = handle;
        let pinned = self.panes.pinned(handle);
        let path = tab.path.as_ref();
        let save =
            tab.ready().is_some() && !tab.parked && !self.files.busy && !self.saving.contains(&id);
        let bindings = self.preferences.bindings();
        let mut item = |ui: &mut Ui<'_>, label, disabled, choice| {
            let row = ui.menu_item(label).disabled(disabled);
            let row = match choice {
                Action::Pin => row.icon(IconName::Pin),
                Action::Merge => row.icon(IconName::PanelRightToEditor).accent(),
                Action::Split(side, _) => row.icon(match side {
                    Side::Right => IconName::ArrowRight,
                    Side::Bottom => IconName::ArrowDown,
                    Side::Left => IconName::ArrowLeft,
                    Side::Top => IconName::ArrowUp,
                }),
                Action::Reference => row.icon(IconName::PanelRight),
                Action::Separate => row.icon(IconName::ExternalLink),
                Action::Save => row.icon(IconName::Save).shortcuts(bindings.keys("file.save")),
                Action::SaveAs => row.shortcuts(bindings.keys("file.saveAs")),
                Action::Rename => row.icon(IconName::Edit),
                Action::CopyName => row.icon(IconName::Copy),
                Action::CopyPath => row.icon(IconName::Link),
                Action::Reveal => row.icon(IconName::FolderOpen),
                Action::Close => row.icon(IconName::Close).shortcuts(bindings.keys("tab.close")),
                Action::Batch(_) => row,
            };
            if row.clicked() {
                action = Some(choice);
            }
        };
        item(
            ui,
            if pinned {
                "取消固定标签"
            } else {
                "固定标签"
            },
            false,
            Action::Pin,
        );
        ui.menu_separator();
        if self.panes.split() {
            item(ui, "合并分屏", false, Action::Merge);
        }
        let movable = self.can_split_tab(handle, group, false);
        item(ui, "移到右侧", !movable, Action::Split(Side::Right, false));
        item(ui, "移到下方", !movable, Action::Split(Side::Bottom, false));
        ui.submenu("更多分屏").icon(IconName::SplitView).children(|ui| {
            item(ui, "移到左侧", !movable, Action::Split(Side::Left, false));
            item(ui, "移到上方", !movable, Action::Split(Side::Top, false));
            ui.menu_separator();
            ui.submenu("在另一栏同时查看")
                .disabled(!self.can_split_tab(handle, group, true))
                .children(|ui| {
                    for (label, side) in [
                        ("右侧", Side::Right),
                        ("下方", Side::Bottom),
                        ("左侧", Side::Left),
                        ("上方", Side::Top),
                    ] {
                        item(ui, label, false, Action::Split(side, true));
                    }
                });
            item(
                ui,
                "在右侧打开只读视图",
                !ReferencePane::supports(tab),
                Action::Reference,
            );
        });
        item(ui, "移到新窗口", !self.can_separate(id), Action::Separate);
        ui.menu_separator();
        item(ui, "保存", !save, Action::Save);
        item(ui, "另存为…", !save, Action::SaveAs);
        ui.submenu("文件操作").children(|ui| {
            item(
                ui,
                "重命名…",
                !self.can_rename_tab(tab),
                Action::Rename,
            );
            item(ui, "复制文件名", path.is_none(), Action::CopyName);
            item(ui, "复制完整路径", path.is_none(), Action::CopyPath);
            ui.menu_separator();
            item(
                ui,
                "在文件资源管理器中定位",
                path.is_none() || tab.parked,
                Action::Reveal,
            );
        });
        ui.menu_separator();
        item(ui, "关闭", false, Action::Close);
        ui.submenu("批量关闭").children(|ui| {
            for (label, batch) in [
                ("关闭其他标签", Batch::Others),
                ("关闭左侧标签", Batch::Left),
                ("关闭右侧标签", Batch::Right),
                ("关闭已保存标签", Batch::Saved),
                ("关闭本组", Batch::Group),
            ] {
                let eligible = self.panes.batch_tabs(handle, batch).iter().any(|tab| {
                    !matches!(batch, Batch::Saved)
                        || self.tab(tab.1).is_some_and(|tab| !tab.dirty())
                });
                item(ui, label, !eligible, Action::Batch(batch));
            }
        });
        action
    }

    pub(super) fn run_pane_tab_menu(&mut self, ui: &mut Ui<'_>, handle: DragTab, action: Action) {
        let DragTab(group, id) = handle;
        let path = self.tab(id).and_then(|tab| tab.path.clone());
        match action {
            Action::Pin => self.panes.toggle_pin(handle),
            Action::Split(side, copy) => self.split_tab(handle, group, side, copy, ui),
            Action::Reference => self.open_reference(id, ui),
            Action::Merge => self.merge_panes(ui),
            Action::Separate => self.separate_tab(id),
            Action::Save => {
                self.save(id, None, ui);
            }
            Action::SaveAs => {
                self.prompt_save_as(id, ui);
            }
            Action::Rename => self.start_tab_rename(id),
            Action::CopyName => {
                if let Some(name) = path.as_deref().and_then(|path| path.file_name()) {
                    ui.copy_text(name.to_string_lossy());
                }
            }
            Action::CopyPath => {
                if let Some(path) = path {
                    ui.copy_text(display_path(&path));
                }
            }
            Action::Reveal => {
                if let Some(path) = path
                    && let Err(error) = crate::platform::reveal_external(&path)
                {
                    self.report(error, true);
                }
            }
            Action::Close => self.close_pane_tab(handle, ui),
            Action::Batch(batch) => self.batch_close_pane(handle, batch, ui),
        }
        ui.request_repaint();
    }
}
