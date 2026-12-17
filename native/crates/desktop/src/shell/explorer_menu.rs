use cpui::{IconName, Response, Style, Ui};
use std::path::Path;

use super::TreeAction;
use crate::{
    app::{Desktop, display_path},
    tree::TreeRow,
};

impl Desktop {
    /// The current breadcrumb and the space below the rows both target the tree root.
    pub(super) fn tree_menu(
        &self,
        ui: &mut Ui<'_>,
        response: &Response,
        row: Option<&TreeRow>,
        action: &mut Option<TreeAction>,
    ) -> bool {
        ui.context_menu(response)
            .children(|ui| {
                let available = (ui.window_size().1 - 24.).max(1.);
                ui.scroll()
                    .style(Style::column().max_h(available))
                    .scrollbar_gutter()
                    .children(|ui| self.tree_menu_items(ui, row, action));
            })
            .is_some()
    }

    fn tree_menu_items(
        &self,
        ui: &mut Ui<'_>,
        row: Option<&TreeRow>,
        action: &mut Option<TreeAction>,
    ) {
        let Some(root) = self.tree.root.as_deref() else {
            return;
        };
        let path = row.map_or(root, |row| row.path.as_path());
        let directory = row.is_none_or(|row| row.is_dir);
        let busy = self.files.busy;
        let bindings = self.preferences.bindings();

        if directory {
            for (label, icon, folder) in [
                ("新建文件", IconName::FilePlus, false),
                ("新建文件夹", IconName::FolderPlus, true),
            ] {
                if ui.menu_item(label).icon(icon).disabled(busy).clicked() {
                    *action = Some(TreeAction::Create(path.to_owned(), folder));
                }
            }
            ui.menu_separator();
        } else if ui.menu_item("打开").icon(IconName::FileOpen).clicked() {
            *action = Some(TreeAction::Open(path.to_owned()));
        }
        let open = if directory {
            "在文件管理器中打开"
        } else {
            "使用默认应用打开"
        };
        if ui.menu_item(open).icon(IconName::ExternalLink).clicked() {
            *action = Some(TreeAction::OpenExternal(path.to_owned()));
        }
        if ui
            .menu_item("在文件管理器中定位")
            .icon(IconName::Locate)
            .clicked()
        {
            *action = Some(TreeAction::Reveal(path.to_owned()));
        }

        ui.menu_separator();
        if row.is_some() {
            for (label, icon, id, cut) in [
                ("剪切", IconName::Scissors, "explorer.cutFiles", true),
                ("复制", IconName::Copy, "explorer.copyFiles", false),
            ] {
                if ui
                    .menu_item(label)
                    .icon(icon)
                    .shortcuts(bindings.keys(id))
                    .disabled(busy)
                    .clicked()
                {
                    *action = Some(TreeAction::Clipboard(path.to_owned(), cut));
                }
            }
        }
        if ui
            .menu_item("粘贴")
            .icon(IconName::Clipboard)
            .shortcuts(bindings.keys("explorer.pasteFiles"))
            .disabled(busy || !self.can_paste_files())
            .clicked()
        {
            *action = Some(TreeAction::Paste(path.to_owned()));
        }

        ui.menu_separator();
        if ui.menu_item("复制绝对路径").icon(IconName::Link).clicked() {
            *action = Some(TreeAction::CopyText(display_path(path), "已复制绝对路径"));
        }
        if let Ok(relative) = path.strip_prefix(root)
            && !relative.as_os_str().is_empty()
            && ui
                .menu_item("复制相对路径")
                .icon(IconName::ListTree)
                .clicked()
        {
            *action = Some(TreeAction::CopyText(
                relative_text(relative),
                "已复制相对路径",
            ));
        }
        if !directory
            && let Some(parent) = path.parent()
            && ui
                .menu_item("复制所在目录")
                .icon(IconName::Folder)
                .clicked()
        {
            *action = Some(TreeAction::CopyText(display_path(parent), "已复制所在目录"));
        }
        if let Some(name) = path.file_name() {
            let label = if directory {
                "复制文件夹名"
            } else {
                "复制文件名"
            };
            if ui.menu_item(label).icon(IconName::Type).clicked() {
                *action = Some(TreeAction::CopyText(
                    name.to_string_lossy().into_owned(),
                    "已复制名称",
                ));
            }
        }

        if row.is_some() {
            ui.menu_separator();
            if ui
                .menu_item("重命名…")
                .icon(IconName::Edit)
                .shortcuts(bindings.keys("explorer.rename"))
                .disabled(busy)
                .clicked()
            {
                *action = Some(TreeAction::Rename(path.to_owned()));
            }
            if ui
                .menu_item("移动到…")
                .icon(IconName::Move)
                .disabled(busy)
                .clicked()
            {
                *action = Some(TreeAction::Move(path.to_owned()));
            }
        }
        ui.menu_separator();
        for (label, icon, redo) in [
            ("撤销文件操作", IconName::Undo, false),
            ("重做文件操作", IconName::Redo, true),
        ] {
            if ui
                .menu_item(label)
                .icon(icon)
                .disabled(busy || !self.has_file_history(redo))
                .clicked()
            {
                *action = Some(TreeAction::History(redo));
            }
        }
    }
}

fn relative_text(path: &Path) -> String {
    path.to_string_lossy()
        .replace(std::path::MAIN_SEPARATOR, "/")
}
