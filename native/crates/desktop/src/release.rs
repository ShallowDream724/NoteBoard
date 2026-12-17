//! The upgrade page is an ephemeral tab. It never acquires a path or an editor.
use crate::tab::TabId;
use cpui::{Bitmap, Color, CursorIcon, IconName, Style, Ui};
use std::{fs, path::Path};

const POSTER: &[u8] = include_bytes!("../../../../docs/benchmarks/1.1.0/windows.png");
const URL: &str = "https://github.com/ShallowDream724/NoteBoard/releases/tag/v1.1.0";
const MARKER: &str = "release-1.1.0";

#[derive(Debug, PartialEq)]
pub(crate) enum Startup {
    Ordinary,
    Upgrade,
    SeenUpgrade,
}

impl Startup {
    pub(crate) fn upgraded(&self) -> bool {
        !matches!(self, Self::Ordinary)
    }

    pub(crate) fn show(&self) -> bool {
        matches!(self, Self::Upgrade)
    }
}

pub(crate) fn startup(restore: bool, no_paths: bool) -> Startup {
    if !restore || crate::preferences::version() != "1.1.0" {
        return Startup::Ordinary;
    }
    let Ok(state) = noteboard_workspace::state_directory() else {
        return Startup::Ordinary;
    };
    classify(&state, &noteboard_settings::app_data_dir(), no_paths)
}

// Inspect both profiles before loading settings or creating this launch's session.
// Explicit file opens postpone an upgrade, but still identify a fresh installation.
fn classify(state: &Path, profile: &Path, no_paths: bool) -> Startup {
    let marker = state.join(MARKER);
    if let Ok(value) = fs::read(&marker) {
        return if value == b"upgrade" {
            Startup::SeenUpgrade
        } else {
            Startup::Ordinary
        };
    }
    let existing = ["session.json", "recent.json", "introduction-seen"]
        .iter()
        .any(|name| state.join(name).is_file())
        || ["session.json", "settings.json", "recent.json"]
            .iter()
            .any(|name| profile.join(name).is_file());
    if existing && !no_paths {
        return Startup::SeenUpgrade;
    }
    let value: &[u8] = if existing { b"upgrade" } else { b"fresh" };
    if let Err(error) = noteboard_workspace::write_state(&marker, value) {
        eprintln!("无法保存 NoteBoard 版本记录：{error}");
    }
    if existing {
        Startup::Upgrade
    } else {
        Startup::Ordinary
    }
}

pub(crate) struct Page {
    pub(crate) previous: Option<TabId>,
    poster: Option<Bitmap>,
    zoomed: bool,
    scroll_to: Option<(f32, f32)>,
    link_error: Option<String>,
}

impl Page {
    pub(crate) fn new(previous: Option<TabId>) -> Self {
        Self {
            previous,
            poster: Bitmap::from_png(POSTER).ok(),
            zoomed: false,
            scroll_to: None,
            link_error: None,
        }
    }

    pub(crate) fn show(&mut self, ui: &mut Ui<'_>, width: f32, height: f32) {
        let background = Color::hex(0x080b12);
        let fit = width.min(1000.);
        let poster_width = if self.zoomed { 1000. } else { fit };
        let content_width = width.max(poster_width);
        let mut zoom = None;
        let (_, area) = ui
            .scroll()
            .both_axes()
            .size(width, height)
            .bg(background)
            .children_with_response(|ui| {
                if let Some(poster) = &self.poster {
                    let (w, h) = poster.size();
                    let image_height = poster_width * h as f32 / w as f32;
                    ui.container(Style::row().size(content_width, image_height).center())
                        .children(|ui| {
                            let image = ui
                                .container(Style::stack().size(poster_width, image_height))
                                .children(|ui| {
                                    ui.image(poster)
                                        .size(poster_width, image_height)
                                        .alt("NoteBoard 1.1.0 更新介绍");
                                    ui.canvas(poster_width, image_height).paint(|_| {})
                                });
                            if fit < 1000. && image.hovered() {
                                ui.set_cursor(if self.zoomed {
                                    CursorIcon::ZoomOut
                                } else {
                                    CursorIcon::ZoomIn
                                });
                                if image.clicked()
                                    && let Some((x, y)) = ui.input().pointer
                                {
                                    zoom = Some((x, y, image.rect()));
                                }
                            }
                        });
                }
                ui.container(Style::column().size(content_width, 84.).center())
                    .children(|ui| {
                        if ui
                            .button("在 GitHub 查看完整更新说明")
                            .ghost()
                            .icon(IconName::ExternalLink)
                            .colors(
                                background,
                                Color::hex(0x152136),
                                Color::hex(0x1d304e),
                                Color::hex(0x9abfff),
                                Color::hex(0xc7dcff),
                            )
                            .clicked()
                        {
                            self.link_error = crate::platform::open_link(URL).err();
                        }
                        if let Some(error) = &self.link_error {
                            ui.text(error).text_color(Color::hex(0xffabab));
                        }
                    });
            });
        if let Some((x, y)) = self.scroll_to.take() {
            ui.set_scroll_offset_x(&area, x);
            ui.set_scroll_offset(&area, y);
        }
        if let Some((x, y, image)) = zoom {
            self.zoomed = !self.zoomed;
            let scale = if self.zoomed {
                1000. / fit
            } else {
                fit / 1000.
            };
            self.scroll_to = Some((
                (x - image.x) * scale - (x - area.rect().x),
                (y - image.y) * scale - (y - area.rect().y),
            ));
            ui.request_repaint();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn release_page_defers_explicit_launches_and_remembers_upgrades() {
        for native in [false, true] {
            let profile = tempfile::tempdir().unwrap();
            let state = tempfile::tempdir().unwrap();
            let existing = if native { state.path() } else { profile.path() };
            fs::write(existing.join("session.json"), b"{}").unwrap();
            let launch = |no_paths| classify(state.path(), profile.path(), no_paths);
            assert!(!launch(false).show());
            assert_eq!(launch(true), Startup::Upgrade);
            assert_eq!(launch(true), Startup::SeenUpgrade);
        }
        assert_eq!(startup(false, true), Startup::Ordinary);
    }

    #[test]
    fn release_page_never_treats_a_second_fresh_launch_as_an_upgrade() {
        for no_paths in [false, true] {
            let profile = tempfile::tempdir().unwrap();
            let state = tempfile::tempdir().unwrap();
            assert_eq!(
                classify(state.path(), profile.path(), no_paths),
                Startup::Ordinary
            );
            fs::write(state.path().join("session.json"), b"{}").unwrap();
            fs::write(profile.path().join("settings.json"), b"{}").unwrap();
            assert_eq!(
                classify(state.path(), profile.path(), true),
                Startup::Ordinary
            );
        }
    }
}
