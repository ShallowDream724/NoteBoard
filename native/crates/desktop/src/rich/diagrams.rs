use super::{
    assets::{self, Flavor, Key, Preview, Rendition},
    placeholder, theme,
    viewer::{Actions, Viewer},
};
use crate::Palette;
use cpui::Ui;
use std::{
    cell::RefCell,
    hash::{DefaultHasher, Hash, Hasher},
    path::Path,
    rc::Rc,
    sync::Arc,
};

pub(super) fn key(
    kind: &str,
    source: &str,
    palette: Palette,
    dpi: u16,
) -> Option<(Key, &'static str)> {
    key_from_arc(kind, source.into(), palette, dpi)
}

fn key_from_arc(
    kind: &str,
    source: Arc<str>,
    palette: Palette,
    dpi: u16,
) -> Option<(Key, &'static str)> {
    Some(match kind {
        "mermaid" | "mmd" => (
            Key::Diagram(source, Flavor::Mermaid, true, theme(palette), dpi),
            "Mermaid",
        ),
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

pub(super) fn request(ui: &mut Ui<'_>, key: &Key) -> Preview {
    request_with_consent(ui, key, consent_id(key))
}

fn consent_id(key: &Key) -> Option<u64> {
    let Key::PlantUml(source, _) = key else {
        return None;
    };
    let mut hash = DefaultHasher::new();
    source.hash(&mut hash);
    Some(hash.finish())
}

fn request_with_consent(ui: &mut Ui<'_>, key: &Key, consent: Option<u64>) -> Preview {
    let Some(consent) = consent else {
        return assets::request(ui, key.clone(), true);
    };
    let choice = ("plantuml-online", consent);
    let allowed = ui.local(choice, || false);
    let preview = assets::request(ui, key.clone(), allowed);
    consent_controls(ui, choice, allowed, matches!(preview, Preview::Disabled));
    preview
}

fn consent_controls(ui: &mut Ui<'_>, choice: (&'static str, u64), allowed: bool, disabled: bool) {
    if disabled {
        if ui
            .button("启用在线预览")
            .outline()
            .small()
            .tooltip("将此图源码发送至 plantuml.com 渲染")
            .clicked()
        {
            ui.local_mut(choice, || false, |enabled| *enabled = true);
            ui.request_repaint();
        }
    } else if allowed && ui.button("关闭在线预览").ghost().small().clicked() {
        ui.local_mut(choice, || false, |enabled| *enabled = false);
        ui.request_repaint();
    }
}

#[derive(Default)]
struct Standalone {
    source: Option<Arc<str>>,
    kind: String,
    style: Option<(u16, u8)>,
    request: Option<(Key, &'static str, Option<u64>)>,
    ready: Option<Arc<Rendition>>,
    viewer: Option<Viewer>,
    actions: Actions,
}

pub(crate) fn standalone_diagram(
    ui: &mut Ui<'_>,
    kind: &str,
    source: &Arc<str>,
    palette: Palette,
    height: f32,
    document: Option<&Path>,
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
            .then(|| key_from_arc(kind, source.clone(), palette, dpi))
            .flatten()
            .map(|(key, title)| {
                let consent = consent_id(&key);
                (key, title, consent)
            });
        state.ready = None;
    }
    let Standalone {
        request,
        ready,
        viewer,
        actions,
        ..
    } = &mut *state;
    let Some((key, title, consent)) = request.as_ref() else {
        placeholder(ui, "图表预览", "输入图表源码后显示预览。", palette);
        return;
    };
    let preview = if let Some(image) = ready {
        if let Some(consent) = consent {
            let choice = ("plantuml-online", *consent);
            let allowed = ui.local(choice, || false);
            consent_controls(ui, choice, allowed, false);
        }
        Preview::Ready(image.clone())
    } else {
        let preview = request_with_consent(ui, key, *consent);
        if let Preview::Ready(image) = &preview
            && (consent.is_none() || assets::ready(key))
        {
            *ready = Some(image.clone());
        }
        preview
    };
    match preview {
        Preview::Ready(image) => {
            let stem = document
                .and_then(Path::file_stem)
                .and_then(|stem| stem.to_str())
                .or_else(|| key.diagram_stem())
                .unwrap_or("图表");
            let viewer = viewer.get_or_insert_with(|| Viewer::new(image.clone(), title, stem));
            viewer.set_image(image, title, stem);
            viewer.show(ui, palette, height, actions, document, false);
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
