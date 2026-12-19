use cpui::{
    Color, CursorIcon, Font, FontKind, FontWeight, IconName, Key, Painter, Rect, Response, Style,
    Ui,
};
use std::path::{Component, Path, Prefix};

use super::{
    HEADER, TreeAction, disclosure,
    explorer_scroll::{ExplorerGesture, ExplorerScroll},
};
use crate::{
    Palette,
    app::{
        Desktop, EntryNameIntent, display_path,
        file_drop::{Explorer as DropExplorer, Layout as DropLayout, Row as DropRow},
    },
    tree::TreeRow,
};

const TITLE_HEIGHT: f32 = 30.0;
const BREADCRUMB_HEIGHT: f32 = 24.0;
const CREATE_HEIGHT: f32 = 33.0;
const ACTION_SIZE: f32 = 24.0;
const ACTION_GAP: f32 = 2.0;
const BREADCRUMB_GAP: f32 = 15.0;

impl Desktop {
    pub(super) fn sidebar(
        &mut self,
        ui: &mut Ui<'_>,
        width: f32,
        height: f32,
        palette: Palette,
        drop_layout: &mut DropLayout,
    ) -> (Option<TreeAction>, bool, bool) {
        let mut action = None;
        let mut focused = false;
        let mut menu_open = false;
        let typography = &self.preferences.values().typography;
        let (font_size, row_height) = typography.explorer_size();
        let row_height = row_height as f32;
        let row_font = Font::new(FontKind::Custom(1), font_size as f32);
        let ui_font_size = typography.ui_font_size.clamp(12, 18) as f32;
        let drop_hover = self.drops.folder_hover();
        let suppress_click = self.drops.dragging(ui.pointer());

        ui.container(
            Style::column()
                .size(width, height)
                .bg(palette.sidebar)
                .overflow_hidden(),
        )
        .children(|ui| {
            let Some(root) = self.tree.root.clone() else {
                if welcome(ui, ui_font_size, palette) {
                    action = Some(TreeAction::Browse);
                }
                return;
            };
            action = self.explorer_header(ui, &root, width, palette);
            if let Some(next) = self.explorer_breadcrumb(
                ui,
                &root,
                width,
                drop_hover.as_ref() == Some(&root),
                palette,
                &mut menu_open,
            ) {
                action = Some(next);
            }
            let creating = self.explorer_create_input(ui, width, palette);
            let list_top =
                TITLE_HEIGHT + BREADCRUMB_HEIGHT + if creating { CREATE_HEIGHT } else { 0.0 };
            let list_y = HEADER + list_top;
            let list_height = (height - list_top).max(1.0);
            let viewport = ExplorerScroll::new(&mut self.tree, list_height, row_height);
            let mut explorer = DropExplorer {
                root: root.clone(),
                rect: Rect::new(
                    0.0,
                    HEADER + TITLE_HEIGHT,
                    width,
                    (height - TITLE_HEIGHT).max(0.0),
                ),
                rows: Vec::new(),
                scrollbar: viewport.scrollbar_rect(width, list_y),
            };
            let active = self.active_tab().and_then(|tab| tab.path.as_deref());
            let selected = self.files.selected.as_deref().or(active);
            let guide_parent = selected
                .and_then(Path::parent)
                .filter(|path| path.starts_with(&root) && *path != root);
            let guide_depth = guide_parent
                .map(|parent| parent.components().count() - root.components().count() - 1);
            let show_guides = ui.pointer().is_some_and(|(x, y)| {
                x >= 0.0 && x < width && y >= list_y && y < list_y + list_height
            });
            let mut move_start = None;
            let mut fulfilled_focus = false;
            let mut keyboard_focus = false;
            let (gesture, background) = ui.key(("directory", self.tree.generation), |ui| {
                viewport.show(
                    ui,
                    width,
                    font_size,
                    show_guides || self.tree.keyboard_focus,
                    palette,
                    |ui, index| {
                        let row = &self.tree.rows[index];
                        let active_guide =
                            guide_parent.zip(guide_depth).and_then(|(path, depth)| {
                                (row.path != path && row.path.starts_with(path)).then_some(depth)
                            });
                        let response = tree_item(
                            ui,
                            row,
                            width,
                            row_height,
                            row_font,
                            palette,
                            RowState {
                                selected: selected == Some(&row.path)
                                    || self.files.contains(&row.path),
                                drop_hover: drop_hover.as_ref() == Some(&row.path),
                                show_guides: show_guides || self.tree.keyboard_focus,
                                active_guide,
                            },
                        );
                        explorer.rows.push(DropRow {
                            path: row.path.clone(),
                            folder: row.is_dir,
                            rect: viewport.row_rect(index, width, list_y),
                        });
                        if response.secondary_clicked()
                            || self.tree.focus_request.as_ref() == Some(&row.path)
                        {
                            ui.focus(&response);
                            fulfilled_focus = true;
                        }
                        if !self.files.busy
                            && response.pressed()
                            && ui.input().pressed
                            && !ui.input().command
                            && !ui.input().shift
                            && let Some(point) = ui.pointer()
                        {
                            move_start = Some((row.path.clone(), point));
                        }
                        keyboard_focus |= response.focus_ring() > 0.0;
                        focused |= response.focused();
                        if !suppress_click
                            && response.clicked()
                            && (ui.input().command || ui.input().shift)
                        {
                            action = Some(TreeAction::Pick(row.path.clone()));
                        } else if self.files.multiple() && ui.key_pressed_on(&response, Key::Enter)
                        {
                            action = Some(TreeAction::OpenSelected);
                        } else if !suppress_click && activated(ui, &response) {
                            action = Some(if row.is_dir {
                                TreeAction::Expand(row.path.clone())
                            } else {
                                TreeAction::Open(row.path.clone())
                            });
                        } else if let Some(next) =
                            tree_key_action(ui, &response, &self.tree.rows, index)
                        {
                            action = Some(next);
                        } else if response.secondary_clicked() && !self.files.contains(&row.path)
                            || action.is_none()
                                && response.focused()
                                && ui.key_pressed(Key::Tab)
                                && selected != Some(&row.path)
                        {
                            action = Some(TreeAction::Select(row.path.clone()));
                        }
                        menu_open |= self.tree_menu(ui, &response, Some(row), &mut action);
                    },
                )
            });
            if background.secondary_clicked() {
                ui.focus(&background);
            }
            if (background.secondary_clicked() || background.clicked())
                && selected != Some(root.as_path())
                && action.is_none()
            {
                action = Some(TreeAction::Select(root.clone()));
            }
            focused |= background.focused();
            menu_open |= self.tree_menu(ui, &background, None, &mut action);
            if fulfilled_focus {
                self.tree.focus_request = None;
            }
            if self.tree.keyboard_focus != keyboard_focus {
                self.tree.keyboard_focus = keyboard_focus;
                ui.request_repaint();
            }
            if let Some((path, point)) = move_start {
                self.drops
                    .start_move(&root, self.file_targets(&path), point);
            }
            drop_layout.explorer = Some(explorer);
            if !menu_open {
                match gesture {
                    Some(ExplorerGesture::Scroll(scroll)) => {
                        self.tree.scroll = scroll;
                        ui.request_repaint();
                    }
                    Some(ExplorerGesture::Zoom { size, anchor }) => {
                        let default = noteboard_settings::TypographySettings::DEFAULT_EXPLORER_SIZE;
                        // 1.0.5 rounded 13 × 1.8 to 23. Returning to 13 should
                        // restore the actual 24 px default, including row spacing.
                        let height = if size == default.0 {
                            default.1
                        } else {
                            (18 * size + 5) / 10
                        };
                        self.set_explorer_size(ui, (size, height), anchor);
                    }
                    None => {}
                }
            }
        });
        (action, focused, menu_open)
    }

    fn explorer_header(
        &self,
        ui: &mut Ui<'_>,
        root: &Path,
        width: f32,
        palette: Palette,
    ) -> Option<TreeAction> {
        let actions = [
            (
                "定位当前打开的文件与目录",
                IconName::Locate,
                TreeAction::Locate,
                self.active_tab()
                    .and_then(|tab| tab.path.as_ref())
                    .is_some(),
            ),
            (
                "新建文件",
                IconName::FilePlus,
                TreeAction::Create(root.to_owned(), false),
                true,
            ),
            (
                "新建文件夹",
                IconName::FolderPlus,
                TreeAction::Create(root.to_owned(), true),
                true,
            ),
            ("刷新目录", IconName::Refresh, TreeAction::Refresh, true),
            ("打开文件夹", IconName::FolderOpen, TreeAction::Browse, true),
        ];
        let action_width =
            ACTION_SIZE * actions.len() as f32 + ACTION_GAP * (actions.len() - 1) as f32;
        let title_space = width - 16.0 - 8.0 - action_width;
        let title_font = Font::new(FontKind::Custom(1), 11.0).weight(FontWeight::MEDIUM);
        let title = ["资源管理器", "文件"]
            .into_iter()
            .find(|label| ui.measure_text(title_font, label) <= title_space);
        let mut action = None;
        ui.container(
            Style::row()
                .size(width, TITLE_HEIGHT - 1.0)
                .items_center()
                .px(8),
        )
        .children(|ui| {
            if let Some(title) = title {
                ui.text(title)
                    .font(title_font.kind)
                    .font_medium()
                    .text_size(title_font.size)
                    .text_color(palette.tree_ink);
                ui.spacer();
            }
            ui.container(Style::row().w(action_width).items_center().gap(ACTION_GAP))
                .children(|ui| {
                    for (label, icon, item, enabled) in actions {
                        let enabled = enabled && !self.files.busy;
                        let response = ui.key(label, |ui| {
                            canvas_button(
                                ui,
                                (ACTION_SIZE, ACTION_SIZE),
                                4.0,
                                label,
                                enabled,
                                |painter| {
                                    let response = painter.response();
                                    let hovered = enabled && response.hovered();
                                    let mut size = 15.0;
                                    if hovered || enabled && response.pressed() {
                                        let fill = if response.pressed() {
                                            palette.active
                                        } else {
                                            palette.hover
                                        };
                                        size *= if response.pressed() { 0.92 } else { 1.05 };
                                        painter.rounded(
                                            Rect::new(0.0, 0.0, ACTION_SIZE, ACTION_SIZE),
                                            4.0,
                                            fill,
                                        );
                                    }
                                    let offset = (ACTION_SIZE - size) / 2.0;
                                    painter.icon(
                                        icon,
                                        Rect::new(offset, offset, size, size),
                                        if hovered {
                                            palette.tree_ink
                                        } else if enabled {
                                            // Muted alone reads as disabled beside the title.
                                            palette.tree_muted.mix(palette.tree_ink, 0.4)
                                        } else {
                                            palette.tree_muted.alpha(0.7)
                                        },
                                    );
                                },
                            )
                        });
                        if response.hovered() {
                            if enabled {
                                ui.set_cursor(CursorIcon::Pointer);
                            }
                            ui.tooltip(&response, label);
                        }
                        if enabled && activated(ui, &response) {
                            action = Some(item);
                        }
                    }
                });
        });
        rule(ui, width, palette.tree_border);
        action
    }

    pub(super) fn set_explorer_size(
        &mut self,
        ui: &mut Ui<'_>,
        (size, row_height): (u32, u32),
        anchor: f32,
    ) {
        let previous = self.preferences.values().typography.explorer_size();
        if (size, row_height) == previous {
            return;
        }
        let patch = serde_json::json!({
            "typography": {
                "explorerFontSize": size,
                "explorerLineHeight": row_height
            }
        });
        match noteboard_settings::patch(patch) {
            Ok(values) => {
                // Keep the top pinned, otherwise preserve the row beneath the gesture.
                if self.tree.scroll > 0.0 {
                    let row = (self.tree.scroll + anchor) / previous.1 as f32;
                    self.tree.scroll = (row * row_height as f32 - anchor).max(0.0);
                }
                self.preferences.accept_window_settings(values, ui);
                ui.request_repaint();
            }
            Err(error) => self.report(format!("无法保存资源管理器字号：{error}"), true),
        }
    }

    fn explorer_breadcrumb(
        &self,
        ui: &mut Ui<'_>,
        root: &Path,
        width: f32,
        drop_hover: bool,
        palette: Palette,
        menu_open: &mut bool,
    ) -> Option<TreeAction> {
        let height = BREADCRUMB_HEIGHT - 1.0;
        let mut paths: Vec<_> = root
            .ancestors()
            .filter(|path| !path.as_os_str().is_empty())
            .collect();
        paths.reverse();
        let parts: Vec<_> = paths.iter().map(|path| breadcrumb_label(path)).collect();
        let last = paths.len().saturating_sub(1);
        let font = |index| {
            Font::new(FontKind::Custom(1), 11.0).weight(if index == last {
                FontWeight::SEMIBOLD
            } else {
                FontWeight::NORMAL
            })
        };
        let sizes: Vec<_> = parts
            .iter()
            .enumerate()
            .map(|(index, (label, _))| (ui.measure_text(font(index), label) + 22.0).min(160.0))
            .collect();
        let total = 12.0 + sizes.iter().sum::<f32>() + last as f32 * BREADCRUMB_GAP;
        let overflow = (total - width).max(0.0);
        let mut action = None;
        ui.key(("breadcrumb", root), |ui| {
            let away_from_end = ui.local("scroll", || 0.0_f32).min(overflow);
            let (_, track) =
                ui.container(Style::row().size(width, height).overflow_hidden().bg(
                    if drop_hover {
                        palette.sidebar.mix(palette.accent_strong, 0.18)
                    } else {
                        palette.sidebar
                    },
                ))
                .children_with_response(|ui| {
                    ui.container(
                        Style::row()
                            .size(total, height)
                            .items_center()
                            .px(6)
                            .offset(away_from_end - overflow, 0.0),
                    )
                    .children(|ui| {
                        for (index, (&path, (label, is_drive))) in
                            paths.iter().zip(&parts).enumerate()
                        {
                            if index > 0 {
                                ui.container(Style::row().size(BREADCRUMB_GAP, 18.0).center())
                                    .children(|ui| {
                                        ui.icon(IconName::ChevronRight)
                                            .size(11)
                                            .text_color(palette.tree_muted.alpha(0.6));
                                    });
                            }
                            let size = sizes[index];
                            let color = if index == last {
                                palette.tree_ink
                            } else {
                                palette.tree_muted
                            };
                            let full_path = display_path(path);
                            let enabled = !self.files.busy;
                            let response = ui.key(path, |ui| {
                                canvas_button(
                                    ui,
                                    (size, 18.0),
                                    3.0,
                                    &full_path,
                                    enabled,
                                    |painter| {
                                        let hovered = enabled && painter.response().hovered();
                                        if hovered {
                                            painter.rounded(
                                                Rect::new(0.0, 0.0, size, 18.0),
                                                3.0,
                                                palette.tree_hover,
                                            );
                                        }
                                        let color = if hovered { palette.ink } else { color };
                                        let icon_rect = Rect::new(4.0, 3.5, 11.0, 11.0);
                                        if *is_drive {
                                            painter.icon(
                                                IconName::HardDrive,
                                                icon_rect,
                                                color.alpha(0.75),
                                            );
                                        } else {
                                            painter.bitmap(
                                                crate::file_icons::bitmap(
                                                    &full_path,
                                                    true,
                                                    false,
                                                    palette.dark,
                                                ),
                                                icon_rect,
                                            );
                                        }
                                        tree_label(
                                            painter,
                                            font(index),
                                            (18.0, 2.0),
                                            size - 22.0,
                                            label,
                                            color,
                                        );
                                    },
                                )
                            });
                            if response.hovered() {
                                if enabled {
                                    ui.set_cursor(CursorIcon::Pointer);
                                }
                                ui.tooltip(&response, &full_path);
                            }
                            if enabled && activated(ui, &response) {
                                action = Some(if index == last {
                                    TreeAction::Refresh
                                } else {
                                    TreeAction::Navigate(path.to_owned())
                                });
                            }
                            if index == last {
                                if response.secondary_clicked() {
                                    ui.focus(&response);
                                    action = Some(TreeAction::Select(root.to_owned()));
                                }
                                *menu_open |= self.tree_menu(ui, &response, None, &mut action);
                            }
                        }
                    });
                });
            if track.hovered() {
                let input = ui.input();
                let amount = if input.scroll_x == 0.0 {
                    input.scroll
                } else {
                    input.scroll_x
                };
                let next = (away_from_end - amount).clamp(0.0, overflow);
                if next != away_from_end {
                    ui.local_mut("scroll", || next, |value| *value = next);
                    ui.request_repaint();
                }
            }
        });
        rule(ui, width, palette.tree_border.alpha(0.55));
        action
    }

    fn explorer_create_input(&mut self, ui: &mut Ui<'_>, width: f32, palette: Palette) -> bool {
        let Some(input) = self.files.rename.as_mut() else {
            return false;
        };
        let placeholder = match input.intent {
            EntryNameIntent::Rename => return false,
            EntryNameIntent::CreateFile => "文件名 (例如: note.md)",
            EntryNameIntent::CreateFolder => "文件夹名",
        };
        let nested = input
            .from
            .file_name()
            .filter(|_| self.tree.root.as_ref() != Some(&input.from))
            .map(|name| format!("在「{}」中{}", name.to_string_lossy(), input.intent.title()));
        let mut commit = false;
        let mut cancel = false;
        ui.container(
            Style::row()
                .size(width, CREATE_HEIGHT - 1.0)
                .px(8)
                .items_center(),
        )
        .children(|ui| {
            let response = ui
                .text_input(&mut input.name)
                .w_fill()
                .small()
                .placeholder(nested.as_deref().unwrap_or(placeholder))
                .response();
            if response.hovered() {
                ui.tooltip(&response, display_path(&input.from));
            }
            if std::mem::take(&mut input.focus) {
                ui.focus(&response);
            } else {
                cancel = response.focused() && ui.key_pressed(Key::Escape);
                commit = response.submitted() || (!response.focused() && !response.pressed());
            }
        });
        rule(ui, width, palette.tree_border);
        if cancel || commit {
            let input = self.files.rename.take().expect("explorer creation input");
            if !cancel
                && !input.name.trim().is_empty()
                && let Err(error) = self.submit_entry_name(&input, ui)
            {
                self.report(error, true);
            }
            ui.request_repaint();
        }
        true
    }
}

fn welcome(ui: &mut Ui<'_>, size: f32, palette: Palette) -> bool {
    let label = "打开文件夹";
    let font = Font::new(FontKind::Custom(1), size).weight(FontWeight::MEDIUM);
    let label_width = ui.measure_text(font, label);
    let button_width = (label_width + 58.0).max(140.0);
    let line_height = (size * 1.5).round();
    let mut browse = false;
    ui.container(
        Style::column()
            .w_fill()
            .items_center()
            .pt(36)
            .px(16)
            .gap(16),
    )
    .children(|ui| {
        ui.container(Style::row().h(line_height).items_center())
            .children(|ui| {
                ui.text("打开文件夹以浏览文件")
                    .font(FontKind::Custom(1))
                    .text_size(size)
                    .text_color(palette.tree_muted);
            });
        let height = line_height + 18.0;
        let response = canvas_button(ui, (button_width, height), 8.0, label, true, |painter| {
            let hovered = painter.response().hovered();
            let fill = if painter.response().pressed() {
                palette.active
            } else if hovered {
                palette.hover
            } else {
                palette.sidebar
            };
            let border = if hovered {
                palette.accent_strong
            } else {
                palette.tree_border
            };
            painter.rounded(Rect::new(0.0, 0.0, button_width, height), 8.0, border);
            painter.rounded(
                Rect::new(1.0, 1.0, button_width - 2.0, height - 2.0),
                7.0,
                fill,
            );
            let x = (button_width - label_width - 24.0) / 2.0;
            painter.icon(
                IconName::FolderOpen,
                Rect::new(x, (height - 16.0) / 2.0, 16.0, 16.0),
                palette.accent,
            );
            painter.text(
                font,
                (x + 24.0, (height - font.size * 1.3) / 2.0),
                label,
                palette.ink,
            );
        });
        if response.hovered() {
            ui.set_cursor(CursorIcon::Pointer);
        }
        browse = activated(ui, &response);
    });
    browse
}

fn activated(ui: &Ui<'_>, response: &Response) -> bool {
    response.clicked()
        || ui.key_pressed_on(response, Key::Enter)
        || ui.key_pressed_on(response, Key::Space)
}

fn canvas_button(
    ui: &mut Ui<'_>,
    (width, height): (f32, f32),
    radius: f32,
    label: &str,
    enabled: bool,
    paint: impl FnOnce(&mut Painter<'_>),
) -> Response {
    ui.container(Style::row())
        .disabled(!enabled)
        .children(|ui| {
            ui.canvas(width, height)
                .keys(&[Key::Enter, Key::Space])
                .rounded(radius)
                .aria_role(cpui::accesskit::Role::Button)
                .aria_label(label)
                .paint(paint)
        })
}

fn rule(ui: &mut Ui<'_>, width: f32, color: Color) {
    ui.container(Style::row().size(width, 1.0).bg(color))
        .children(|_| {});
}

fn breadcrumb_label(path: &Path) -> (String, bool) {
    let mut components = path.components();
    if let (Some(Component::Prefix(prefix)), Some(Component::RootDir), None) =
        (components.next(), components.next(), components.next())
        && let Prefix::Disk(letter) | Prefix::VerbatimDisk(letter) = prefix.kind()
    {
        return (format!("{}:", char::from(letter)), true);
    }
    (
        path.file_name().map_or_else(
            || display_path(path),
            |name| name.to_string_lossy().into_owned(),
        ),
        false,
    )
}

struct RowState {
    selected: bool,
    drop_hover: bool,
    show_guides: bool,
    active_guide: Option<usize>,
}

fn tree_item(
    ui: &mut Ui<'_>,
    row: &TreeRow,
    width: f32,
    height: f32,
    font: Font,
    palette: Palette,
    state: RowState,
) -> Response {
    ui.key(&row.path, |ui| {
        let turn = row.is_dir.then(|| disclosure::turn(ui, row.expanded));
        let response = ui
            .canvas(width, height)
            .outline_focus(false)
            .keys(&[
                Key::Enter,
                Key::Space,
                Key::Up,
                Key::Down,
                Key::Left,
                Key::Right,
            ])
            .aria_role(cpui::accesskit::Role::TreeItem)
            .aria_label(&row.name)
            .paint(|painter| {
                let rect = Rect::new(0.0, 0.0, width, height);
                let response = painter.response();
                if state.selected || response.focused() && response.focus_ring() > 0.0 {
                    painter.rect(rect, palette.tree_selected);
                    painter.rect(Rect::new(0.0, 0.0, 2.0, height), palette.accent_strong);
                } else if response.hovered() {
                    painter.rect(rect, palette.tree_hover);
                }
                if state.drop_hover {
                    painter.rounded(rect, 4.0, palette.accent_strong);
                    painter.rounded(
                        Rect::new(1.0, 1.0, width - 2.0, height - 2.0),
                        3.0,
                        palette.selected,
                    );
                }
                let depth = usize::from(row.depth);
                let x = 10.0 + depth as f32 * 12.0;
                for level in 0..depth {
                    let edge = 16.0 + level as f32 * 12.0;
                    if edge >= width {
                        break;
                    }
                    let active = state.active_guide == Some(level);
                    if active || state.show_guides {
                        let color = if active {
                            palette.tree_branch
                        } else {
                            palette.tree_border
                        };
                        painter.rect(Rect::new(edge, 0.0, 1.0, height), color);
                    }
                }
                let center = height / 2.0;
                if let Some(turn) = turn {
                    disclosure::chevron(
                        painter,
                        Rect::new(x, center - 6.0, 12.0, 12.0),
                        palette.tree_muted,
                        turn,
                    );
                }
                let icon =
                    crate::file_icons::bitmap(&row.name, row.is_dir, row.expanded, palette.dark);
                painter.bitmap(icon, Rect::new(x + 16.0, center - 7.0, 14.0, 14.0));
                let text_y = (height - font.size * 1.3).max(0.0) / 2.0;
                tree_label(
                    painter,
                    font,
                    (x + 34.0, text_y),
                    width - x - 42.0,
                    &row.name,
                    palette.tree_ink,
                );
            });
        if response.hovered() {
            ui.set_cursor(CursorIcon::Pointer);
            ui.tooltip(&response, display_path(&row.path));
        }
        response
    })
}

fn tree_key_action(
    ui: &Ui<'_>,
    response: &Response,
    rows: &[TreeRow],
    index: usize,
) -> Option<TreeAction> {
    let row = &rows[index];
    let next = rows.get(index + 1);
    let previous = index.checked_sub(1).and_then(|index| rows.get(index));
    let pressed = |key| ui.key_pressed_on(response, key);
    let target = if pressed(Key::Up) {
        previous.map(|row| row.path.as_path())
    } else if pressed(Key::Down) {
        next.map(|row| row.path.as_path())
    } else if pressed(Key::Right) && row.is_dir {
        if !row.expanded {
            return Some(TreeAction::Expand(row.path.clone()));
        }
        next.filter(|child| child.depth > row.depth)
            .map(|child| child.path.as_path())
    } else if pressed(Key::Left) {
        if row.expanded {
            return Some(TreeAction::Expand(row.path.clone()));
        }
        row.path.parent().filter(|_| row.depth > 0)
    } else {
        None
    };
    target.map(|path| TreeAction::Focus(path.to_owned()))
}

fn tree_label(
    painter: &mut Painter<'_>,
    font: Font,
    at: (f32, f32),
    width: f32,
    title: &str,
    color: Color,
) {
    if width <= 0.0 {
        return;
    }
    if painter.measure(font, title) <= width {
        painter.text(font, at, title, color);
        return;
    }
    let limit = width - painter.measure(font, "…");
    if limit < 0.0 {
        return;
    }
    let boundaries: Vec<_> = title.char_indices().map(|(boundary, _)| boundary).collect();
    let count =
        boundaries.partition_point(|&boundary| painter.measure(font, &title[..boundary]) <= limit);
    let end = boundaries[count.saturating_sub(1)];
    painter.text(font, at, format!("{}…", &title[..end]), color);
}
