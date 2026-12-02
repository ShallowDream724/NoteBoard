use crate::Palette;
use cpui::{CursorIcon, Font, IconName, Key, Rect, Ui};

#[derive(Clone, Copy)]
pub(super) enum Kind {
    Annotation,
    Bookmark,
}

pub(super) const SIZE: f32 = 18.0;

pub(super) fn show(ui: &mut Ui<'_>, kind: Kind, x: f32, y: f32, palette: Palette) -> bool {
    let label = match kind {
        Kind::Annotation => "补充说明",
        Kind::Bookmark => "在书签面板查看",
    };
    ui.column()
        .w(0)
        .h(0)
        .self_start()
        .justify_self_start()
        .offset(x, y)
        .children(|ui| {
            let response = ui
                .canvas(SIZE, SIZE)
                .keys(&[Key::Enter, Key::Space])
                .aria_role(cpui::accesskit::Role::Button)
                .aria_label(label)
                .paint(|p| {
                    let bounds = Rect::new(0.0, 0.0, SIZE, SIZE);
                    let active = p.response().hovered() || p.response().focused();
                    p.rounded(bounds, 5.0, palette.paper);
                    p.rounded(
                        bounds,
                        5.0,
                        palette.accent.alpha(if active { 0.24 } else { 0.12 }),
                    );
                    match kind {
                        Kind::Annotation => {
                            p.text(Font::ui(12.0).bold(), (5.5, 1.0), "?", palette.ink)
                        }
                        Kind::Bookmark => p.icon(
                            IconName::Bookmark,
                            Rect::new(3.0, 3.0, 12.0, 12.0),
                            palette.accent,
                        ),
                    }
                });
            if response.hovered() {
                ui.set_cursor(CursorIcon::Pointer);
                ui.tooltip(&response, label);
            }
            response.clicked()
                || ui.key_pressed_on(&response, Key::Enter)
                || ui.key_pressed_on(&response, Key::Space)
        })
}
