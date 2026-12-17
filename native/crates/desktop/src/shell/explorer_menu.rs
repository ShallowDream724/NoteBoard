use cpui::{IconName, Key, Response, Shortcut, Style, Ui};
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

        let multi = row.is_some() && self.files.multiple() && self.files.contains(path);
        if multi {
            ui.menu_label(format!("已选 {} 项", self.files.selection_count()));
            if ui
                .menu_item("打开选中的文件")
                .icon(IconName::FileOpen)
                .disabled(busy || !self.selected_rows().any(|row| !row.is_dir))
                .clicked()
            {
                *action = Some(TreeAction::OpenSelected);
            }
        } else if directory {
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
        if !multi && ui.menu_item(open).icon(IconName::ExternalLink).clicked() {
            *action = Some(TreeAction::OpenExternal(path.to_owned()));
        }
        if !multi
            && ui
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
        if !multi
            && ui
                .menu_item("粘贴")
                .icon(IconName::Clipboard)
                .shortcuts(bindings.keys("explorer.pasteFiles"))
                .disabled(busy || !self.can_paste_files())
                .clicked()
        {
            *action = Some(TreeAction::Paste(path.to_owned()));
        }

        ui.menu_separator();
        let text = |format: &dyn Fn(&Path) -> String| {
            if multi {
                self.selected_rows()
                    .map(|row| format(&row.path))
                    .collect::<Vec<_>>()
                    .join("\n")
            } else {
                format(path)
            }
        };
        if ui.menu_item("复制绝对路径").icon(IconName::Link).clicked() {
            *action = Some(TreeAction::CopyText(text(&display_path), "已复制绝对路径"));
        }
        if path != root
            && path.starts_with(root)
            && ui
                .menu_item("复制相对路径")
                .icon(IconName::ListTree)
                .clicked()
        {
            *action = Some(TreeAction::CopyText(
                text(&|p| relative_text(p.strip_prefix(root).unwrap_or(p))),
                "已复制相对路径",
            ));
        }
        if !multi
            && !directory
            && let Some(parent) = path.parent()
            && ui
                .menu_item("复制所在目录")
                .icon(IconName::Folder)
                .clicked()
        {
            *action = Some(TreeAction::CopyText(display_path(parent), "已复制所在目录"));
        }
        if path.file_name().is_some() {
            let label = if multi {
                "复制名称"
            } else if directory {
                "复制文件夹名"
            } else {
                "复制文件名"
            };
            if ui.menu_item(label).icon(IconName::Type).clicked() {
                *action = Some(TreeAction::CopyText(
                    text(&|p| {
                        p.file_name()
                            .unwrap_or_default()
                            .to_string_lossy()
                            .into_owned()
                    }),
                    "已复制名称",
                ));
            }
        }
        if row.is_some() {
            ui.menu_separator();
            if !multi
                && ui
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
            if ui
                .menu_item("移到回收站")
                .icon(IconName::Trash)
                .shortcut(Shortcut::new(Key::Delete))
                .danger()
                .disabled(busy)
                .clicked()
            {
                *action = Some(TreeAction::Trash(path.to_owned()));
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
        if self.preferences.values().typography.explorer_size()
            != noteboard_settings::TypographySettings::DEFAULT_EXPLORER_SIZE
        {
            ui.menu_separator();
            if ui
                .menu_item("恢复文件树默认大小")
                .icon(IconName::Type)
                .clicked()
            {
                *action = Some(TreeAction::ResetSize);
            }
        }
    }
}

const TRASH_REVIEW: &str = "explorer-trash-review";

impl Desktop {
    pub(super) fn review_trash(&mut self, path: &Path, ui: &mut Ui<'_>) {
        if self.files.busy || self.files.rename.is_some() || self.files.trash_review.is_some() {
            return;
        }
        let targets = self.file_targets(path);
        if targets.is_empty() {
            return;
        }
        if let Err(error) = targets
            .iter()
            .try_for_each(|target| self.check_trash(target))
        {
            self.report(error, true);
            return;
        }
        self.files.trash_review = Some(targets);
        ui.open_dialog(TRASH_REVIEW);
        ui.request_repaint();
    }

    pub(super) fn trash_dialog(&mut self, ui: &mut Ui<'_>) -> bool {
        let Some(paths) = &self.files.trash_review else {
            return false;
        };
        let title = if paths.len() == 1 {
            "将此项目移到回收站？".to_owned()
        } else {
            format!("将这 {} 项移到回收站？", paths.len())
        };
        let mut confirm = false;
        let mut cancel = false;
        ui.dialog(TRASH_REVIEW).title(&title).children(|ui| {
            let row_height = (ui.theme().font_size * 1.9).ceil();
            let height = (row_height * paths.len().min(8) as f32).min(ui.window_size().1 * 0.42);
            ui.list(paths.len())
                .h(height)
                .row_height(row_height)
                .show(|ui, index| {
                    let path = &paths[index];
                    let display = self
                        .tree
                        .root
                        .as_ref()
                        .and_then(|root| path.strip_prefix(root).ok())
                        .unwrap_or(path);
                    ui.row()
                        .w_fill()
                        .h(row_height)
                        .items_center()
                        .pr(12)
                        .children(|ui| {
                            ui.text(display_path(display))
                                .w_fill()
                                .truncate()
                                .tooltip(display_path(path));
                        });
                });
            ui.container(Style::row().w_fill().items_center().gap(8))
                .children(|ui| {
                    cancel = ui.button("取消").ghost().clicked();
                    ui.spacer();
                    confirm = ui
                        .button("移到回收站")
                        .icon(IconName::Trash)
                        .danger()
                        .clicked();
                });
        });
        if confirm || cancel || !ui.is_dialog_open(TRASH_REVIEW) {
            ui.close_dialog(TRASH_REVIEW);
            let paths = self.files.trash_review.take().unwrap_or_default();
            if confirm && let Err(error) = self.trash_files(paths, ui) {
                self.report(error, true);
            }
            ui.request_repaint();
        }
        true
    }
}

fn relative_text(path: &Path) -> String {
    path.to_string_lossy()
        .replace(std::path::MAIN_SEPARATOR, "/")
}
