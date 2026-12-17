//! The footer is an independent route into the file tree, even with the sidebar closed.
mod directory;

use super::{Desktop, display_path, statusbar};
use crate::app::same_path;
use cpui::{Font, IconName, Side, Style, Ui};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};
use unicode_segmentation::UnicodeSegmentation;

const GAP: f32 = 12.;
const PADDING: f32 = 5.;

enum Action {
    Open(PathBuf),
    Reveal(PathBuf),
    Locate(PathBuf),
}

struct Crumb {
    path: PathBuf,
    label: String,
}

fn path_parts(path: &Path, root: Option<&Path>) -> Vec<Crumb> {
    let mut parts = Vec::new();
    for part in path.ancestors() {
        let at_root = root.is_some_and(|root| same_path(part, root));
        let label = part.file_name().map_or_else(
            || {
                let drive = display_path(part);
                let short = drive.trim_end_matches(std::path::MAIN_SEPARATOR);
                if short.is_empty() {
                    drive
                } else {
                    short.to_owned()
                }
            },
            |name| name.to_string_lossy().into_owned(),
        );
        parts.push(Crumb {
            path: part.to_owned(),
            label,
        });
        if at_root {
            break;
        }
    }
    parts.reverse();
    parts
}

/// Measure actual glyphs. In a narrow window keep the extension visible and never
/// cut through a combining sequence or an emoji.
fn fit(ui: &mut Ui<'_>, font: Font, name: &str, width: f32, file: bool) -> String {
    if ui.measure_text(font, name) <= width {
        return name.into();
    }
    let suffix = if file {
        name.rfind('.')
            .filter(|&i| i > 0)
            .map_or("", |i| &name[i..])
    } else {
        ""
    };
    let tail = format!("…{suffix}");
    if ui.measure_text(font, &tail) > width {
        return if !suffix.is_empty() && ui.measure_text(font, suffix) <= width {
            suffix.to_owned()
        } else {
            "…".into()
        };
    }
    let stem = &name[..name.len() - suffix.len()];
    let cuts: Vec<_> = stem.grapheme_indices(true).map(|(i, _)| i).collect();
    let pos =
        cuts.partition_point(|&i| ui.measure_text(font, &format!("{}{tail}", &stem[..i])) <= width);
    format!("{}{tail}", &stem[..cuts[pos.saturating_sub(1)]])
}

struct Segment {
    index: usize,
    label: String,
    skipped: bool,
}

fn layout(ui: &mut Ui<'_>, parts: &[Crumb], width: f32) -> Vec<Segment> {
    let font = Font::ui(statusbar::font_size(ui));
    let last = parts.len() - 1;
    let widths: Vec<_> = parts
        .iter()
        .map(|part| ui.measure_text(font, &part.label).ceil() + 2. * PADDING)
        .collect();
    let segment = |index: usize| Segment {
        index,
        label: parts[index].label.clone(),
        skipped: false,
    };
    if widths.iter().sum::<f32>() + GAP * last as f32 <= width {
        return (0..=last).map(segment).collect();
    }
    let ellipsis = ui.measure_text(font, "…").ceil() + PADDING * 2.;
    let extra = if last > 1 { GAP + ellipsis } else { 0. };
    let budget = width - widths[last] - GAP - extra;
    if last == 0 || budget < ellipsis {
        let mut file = segment(last);
        file.label = fit(ui, font, &file.label, (width - PADDING * 2.).max(0.), true);
        return vec![file];
    }
    let mut first = segment(0);
    first.label = fit(ui, font, &first.label, budget - PADDING * 2., false);
    let mut visible = vec![first];
    let mut available = budget - widths[0];
    let mut tail = last;
    while tail > 1 && widths[tail - 1] + GAP <= available {
        available -= widths[tail - 1] + GAP;
        tail -= 1;
    }
    if tail > 1 {
        visible.push(Segment {
            index: tail - 1,
            label: "…".to_owned(),
            skipped: true,
        });
    }
    visible.extend((tail..=last).map(segment));
    visible
}

impl Desktop {
    pub(super) fn footer_path(&mut self, ui: &mut Ui<'_>, width: f32) -> bool {
        let size = statusbar::font_size(ui);
        let path = self
            .active_tab()
            .filter(|tab| {
                !self
                    .external_tab_notice(tab.id)
                    .is_some_and(|(_, lost)| lost)
            })
            .and_then(|tab| tab.path.as_deref())
            .filter(|path| path.is_absolute() && path.parent().is_some());
        let Some(path) = path else {
            self.navigation.close_folders();
            ui.text(
                self.active_tab()
                    .map_or("NoteBoard", |tab| tab.title.as_str()),
            )
            .muted()
            .text_size(size)
            .truncate()
            .w(width);
            return false;
        };
        let root = self.tree.root.as_deref();
        let parts: Arc<[Crumb]> = ui.local(("footer-parts", path, root), || {
            path_parts(path, root).into()
        });
        let last = parts.len() - 1;
        let active = &parts[last].path;
        let hidden = self.preferences.values().file.show_hidden_files;
        let in_tree = root.is_some_and(|root| same_path(root, &parts[0].path));
        let mut action = None;
        let mut browsing = false;
        let mut context = false;
        let trail = layout(ui, &parts, width);
        let scope = ("footer-path", active, root, hidden);
        ui.key(scope, |ui| {
            ui.container(Style::row().items_center().w(width).overflow_hidden())
                .children(|ui| {
                    for (position, part) in trail.into_iter().enumerate() {
                        if position != 0 {
                            let color = ui.theme().muted_foreground.alpha(0.72);
                            ui.icon(IconName::ChevronRight).size(GAP).text_color(color);
                        }
                        let crumb = &parts[part.index];
                        let target = &crumb.path;
                        let file = part.index == last;
                        ui.key((target, part.skipped), |ui| {
                            let theme = ui.theme();
                            let mut button =
                                statusbar::button_with_padding(ui, &part.label, PADDING)
                                    .aria_label(if part.skipped {
                                        "收起的路径"
                                    } else {
                                        &crumb.label
                                    });
                            if file {
                                button = button.colors(
                                    theme.muted.alpha(0.),
                                    theme.muted,
                                    theme.muted.mix(theme.foreground, 0.08),
                                    theme.foreground,
                                    theme.foreground,
                                );
                            }
                            let trigger = button.response();
                            let open = ui
                                .popover(&trigger)
                                .side(Side::Top)
                                .open_on_arrows()
                                .compact()
                                .children(|ui| {
                                    if !ui.is_inert() && ui.take_key(cpui::Key::Tab) {
                                        ui.close_popover();
                                        ui.focus(&trigger);
                                        return;
                                    }
                                    if part.skipped {
                                        directory::ancestors(
                                            ui,
                                            &mut self.navigation,
                                            &parts[1..=part.index],
                                            hidden,
                                            active,
                                            &mut action,
                                        );
                                    } else {
                                        let folder = if file {
                                            target.parent().unwrap()
                                        } else {
                                            target
                                        };
                                        directory::contents(
                                            ui,
                                            &mut self.navigation,
                                            folder,
                                            hidden,
                                            active,
                                            &mut action,
                                        );
                                    }
                                })
                                .is_some();
                            browsing |= open;
                            if !part.skipped {
                                context |= ui
                                    .context_menu(&trigger)
                                    .children(|ui| {
                                        if in_tree
                                            && ui
                                                .menu_item("在文件树中定位")
                                                .icon(IconName::Folder)
                                                .clicked()
                                        {
                                            action = Some(Action::Reveal(target.clone()));
                                        }
                                        if ui
                                            .menu_item("在文件管理器中定位")
                                            .icon(IconName::FolderOpen)
                                            .clicked()
                                        {
                                            action = Some(Action::Locate(target.clone()));
                                        }
                                        if ui
                                            .menu_item("复制完整路径")
                                            .icon(IconName::Copy)
                                            .clicked()
                                        {
                                            ui.copy_text(display_path(target));
                                        }
                                    })
                                    .is_some();
                            }
                            if trigger.hovered() && !open && !context {
                                ui.tooltip_with(&trigger, display_path(target))
                                    .side(Side::Top)
                                    .delay(Duration::from_millis(600));
                            }
                        });
                    }
                });
        });
        if !browsing {
            self.navigation.close_folders();
        }
        match action {
            Some(Action::Open(path)) if !same_path(active, &path) => self.open_file(&path, ui),
            Some(Action::Reveal(path)) => {
                self.tree.reveal(&path);
                self.files.replace_selection(Some(path));
                self.sidebar_hidden = false;
                self.refresh_tree(ui);
            }
            Some(Action::Locate(path)) => {
                if let Err(error) = crate::platform::reveal_external(&path) {
                    self.report(error, true);
                }
            }
            _ => {}
        }
        browsing || context
    }
}
