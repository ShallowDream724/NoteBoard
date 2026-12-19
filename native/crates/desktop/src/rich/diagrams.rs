use super::{
    assets::{self, Key, Preview, Rendition},
    placeholder, theme,
    viewer::{Actions, Viewer},
};
use crate::Palette;
use cpui::Ui;
use std::{
    cell::{Cell, RefCell},
    hash::{DefaultHasher, Hash, Hasher},
    path::Path,
    rc::Rc,
    sync::{Arc, Mutex, PoisonError},
};

/// Mermaid labels in a standalone diagram file, which has no note font to follow.
pub(super) const INTERFACE_FONT: &str = r#""Segoe UI", "Microsoft YaHei", sans-serif"#;

/// The CSS font stack for Mermaid labels: the note's content font, then the interface font.
pub(super) fn font_stack(typography: &noteboard_settings::TypographySettings) -> &'static str {
    let names = [
        &typography.content_font_family,
        &typography.content_font_family_zh,
        &typography.ui_font_family,
        &typography.ui_font_family_zh,
    ];
    let mut stack: String = names
        .iter()
        .map(|name| name.trim())
        .filter(|name| !name.is_empty())
        .map(|name| format!("\"{}\", ", name.replace('"', "")))
        .collect();
    if stack.is_empty() {
        return INTERFACE_FONT;
    }
    stack.push_str(INTERFACE_FONT);
    // Presentations are `Copy`, so each stack the user picks is kept for the process.
    static STACKS: Mutex<Vec<&'static str>> = Mutex::new(Vec::new());
    let mut stacks = STACKS.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(known) = stacks.iter().find(|known| **known == stack) {
        return known;
    }
    let stack: &'static str = Box::leak(stack.into_boxed_str());
    stacks.push(stack);
    stack
}

pub(super) fn key(
    kind: &str,
    source: &str,
    palette: Palette,
    dpi: u16,
    font: &'static str,
) -> Option<(Key, &'static str)> {
    key_from_arc(kind, source.into(), palette, dpi, font)
}

fn key_from_arc(
    kind: &str,
    source: Arc<str>,
    palette: Palette,
    dpi: u16,
    font: &'static str,
) -> Option<(Key, &'static str)> {
    Some(match kind {
        "mermaid" | "mmd" => (Key::Mermaid(source, font, theme(palette), dpi), "Mermaid"),
        "plantuml" | "puml" => {
            let trimmed = source.trim();
            let source = if trimmed.len() == source.len() {
                source
            } else {
                trimmed.into()
            };
            (Key::PlantUml(source, dpi), "PlantUML")
        }
        "infographic" | "ig" => (Key::Infographic(source, palette.dark, dpi), "信息图"),
        _ => return None,
    })
}

pub(super) fn embedded_permission(ui: &mut Ui<'_>, key: &Key) -> Option<Rc<Cell<bool>>> {
    let Key::PlantUml(source, _) = key else {
        return None;
    };
    let mut hash = DefaultHasher::new();
    source.hash(&mut hash);
    let choice = ("plantuml-online", hash.finish());
    Some(ui.local(choice, || Rc::new(Cell::new(false))))
}

pub(super) fn request_embedded(ui: &mut Ui<'_>, key: &Key, permission: &Cell<bool>) -> Preview {
    let mut allowed = permission.get();
    let preview = plantuml_preview(ui, &mut allowed, |ui, allowed| {
        assets::request(ui, key.clone(), allowed)
    });
    permission.set(allowed);
    preview
}

fn plantuml_preview(
    ui: &mut Ui<'_>,
    allowed: &mut bool,
    render: impl FnOnce(&Ui<'_>, bool) -> Preview,
) -> Preview {
    if *allowed && ui.button("关闭在线预览").ghost().small().clicked() {
        *allowed = false;
        ui.request_repaint();
    }
    let preview = render(ui, *allowed);
    if matches!(preview, Preview::Disabled)
        && ui
            .button("启用在线预览")
            .outline()
            .small()
            .tooltip("将此图源码发送至 plantuml.com 渲染")
            .clicked()
    {
        *allowed = true;
        ui.request_repaint();
    }
    preview
}

#[derive(Default)]
struct Standalone {
    source: Option<Arc<str>>,
    kind: String,
    style: Option<(u16, u8)>,
    request: Option<(Key, &'static str)>,
    ready: Option<Arc<Rendition>>,
    viewer: Option<Viewer>,
    actions: Actions,
}

/// Lightweight state retained by the tab when the raster surface is unmounted.
#[derive(Default)]
pub(crate) struct DiagramView {
    online_plantuml: bool,
    viewport: crate::file_preview::Viewport,
}

pub(crate) fn standalone_diagram(
    ui: &mut Ui<'_>,
    kind: &str,
    source: &Arc<str>,
    palette: Palette,
    height: f32,
    document: Option<&Path>,
    view: &mut DiagramView,
) {
    let state = ui.local("standalone-diagram-view", || {
        Rc::new(RefCell::new(Standalone::default()))
    });
    let mut state = state.borrow_mut();
    state.actions.poll(ui);
    let dpi = crate::platform::device_dpi();
    let style = (dpi, theme(palette));
    if state.style != Some(style)
        || state.kind != kind
        || !state
            .source
            .as_ref()
            .is_some_and(|old| Arc::ptr_eq(old, source))
    {
        state.style = Some(style);
        state.kind.clear();
        state.kind.push_str(kind);
        state.source = Some(source.clone());
        state.request = (!source.trim().is_empty())
            .then(|| key_from_arc(kind, source.clone(), palette, dpi, INTERFACE_FONT))
            .flatten();
        state.ready = None;
    }
    let Standalone {
        request,
        ready,
        viewer,
        actions,
        ..
    } = &mut *state;
    let Some((key, title)) = request.as_ref() else {
        placeholder(ui, "图表预览", "输入图表源码后显示预览。", palette);
        return;
    };
    let plantuml = matches!(key, Key::PlantUml(..));
    let render = |ui: &Ui<'_>, allowed| {
        ready.as_ref().map_or_else(
            || assets::request(ui, key.clone(), allowed),
            |image| Preview::Ready(image.clone()),
        )
    };
    let preview = if plantuml {
        plantuml_preview(ui, &mut view.online_plantuml, render)
    } else {
        render(ui, true)
    };
    if ready.is_none()
        && let Preview::Ready(image) = &preview
        && (!plantuml || assets::ready(key))
    {
        *ready = Some(image.clone());
    }
    match preview {
        Preview::Ready(image) => {
            let stem = document
                .and_then(Path::file_stem)
                .and_then(|stem| stem.to_str())
                .or_else(|| key.diagram_stem())
                .unwrap_or("图表");
            let viewer = viewer.get_or_insert_with(|| Viewer::new(image.clone(), title, stem));
            viewer.viewport = view.viewport;
            viewer.set_image(image, title, stem);
            viewer.show(ui, palette, height, actions, document, false);
            view.viewport = viewer.viewport;
        }
        Preview::Pending => placeholder(ui, title, "正在渲染…", palette),
        Preview::Error(error) => {
            placeholder(ui, title, &error, palette);
            if ui.button("重试").ghost().small().clicked() {
                assets::retry(key);
                ui.request_repaint();
            }
        }
        Preview::Disabled => placeholder(ui, title, "启用在线预览后显示图表。", palette),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cpui::{App, Bitmap, Context, Offscreen, Theme};

    #[test]
    fn mermaid_labels_follow_the_content_font_then_the_interface_font() {
        let mut typography = noteboard_settings::TypographySettings::default();
        typography.content_font_family = "Georgia".into();
        typography.content_font_family_zh = "霞鹜文楷 GB 屏幕阅读版".into();
        typography.ui_font_family.clear();
        typography.ui_font_family_zh.clear();
        let stack = font_stack(&typography);
        assert_eq!(
            stack,
            r#""Georgia", "霞鹜文楷 GB 屏幕阅读版", "Segoe UI", "Microsoft YaHei", sans-serif"#
        );
        assert!(std::ptr::eq(stack, font_stack(&typography)), "one copy per setting");
        typography.content_font_family.clear();
        typography.content_font_family_zh.clear();
        assert_eq!(font_stack(&typography), INTERFACE_FONT);
    }

    #[test]
    fn plantuml_permission_survives_edits_and_is_revoked_only_for_that_tab() {
        struct Pane {
            tab: usize,
            revision: u8,
            online: [bool; 2],
            requested: Vec<(usize, u8)>,
            cached: Arc<Rendition>,
            preview: Preview,
        }

        impl App for Pane {
            fn ui(&mut self, ui: &mut Ui<'_>) {
                let current = (self.tab, self.revision);
                let cached = &self.cached;
                let requested = &mut self.requested;
                self.preview = plantuml_preview(ui, &mut self.online[self.tab], |_, allowed| {
                    if allowed {
                        requested.push(current);
                        Preview::Pending
                    } else if current == (0, 1) {
                        Preview::Ready(cached.clone())
                    } else {
                        Preview::Disabled
                    }
                });
            }
        }

        fn click(cx: &mut Context, region: &mut Offscreen, pane: &mut Pane, label: &str) {
            let b = cx
                .accessibility()
                .nodes
                .iter()
                .find_map(|(_, node)| {
                    (node.label() == Some(label))
                        .then(|| node.bounds())
                        .flatten()
                })
                .expect("visible online preview control");
            cx.input.pointer = Some(((b.x0 + b.x1) as f32 / 2., (b.y0 + b.y1) as f32 / 2.));
            cx.input.pressed = true;
            cx.input.down = true;
            cx.frame(region, pane);
            cx.input.down = false;
            cx.input.released = true;
            cx.frame(region, pane);
        }

        let mut pane = Pane {
            tab: 0,
            revision: 0,
            online: [false; 2],
            requested: Vec::new(),
            cached: Arc::new(Rendition::natural(
                Bitmap::from_rgba(1, 1, vec![0, 0, 0, 255]).unwrap(),
            )),
            preview: Preview::Disabled,
        };
        let mut cx = Context::new(Theme::light());
        let mut target = Offscreen::new(360., 180., 1.).unwrap();
        cx.frame(&mut target, &mut pane);
        assert!(pane.requested.is_empty());
        click(&mut cx, &mut target, &mut pane, "启用在线预览");
        cx.frame(&mut target, &mut pane);
        assert!(pane.requested.contains(&(0, 0)));
        pane.revision = 1;
        cx.frame(&mut target, &mut pane);
        assert!(pane.requested.contains(&(0, 1)));

        pane.tab = 1;
        cx.frame(&mut target, &mut pane);
        assert!(matches!(pane.preview, Preview::Disabled));
        assert!(!pane.requested.iter().any(|(tab, _)| *tab == 1));
        pane.tab = 0;
        cx.frame(&mut target, &mut pane);
        click(&mut cx, &mut target, &mut pane, "关闭在线预览");
        assert!(matches!(pane.preview, Preview::Ready(_)));
        let last = pane.requested.len();
        pane.revision = 2;
        cx.frame(&mut target, &mut pane);
        assert!(matches!(pane.preview, Preview::Disabled));
        assert_eq!(pane.requested.len(), last);
    }
}
