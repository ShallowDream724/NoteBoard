use crate::palette::ThemeName;
use cpui::{Appearance, FontSet, FontSpec, FontStack, Ui};
use noteboard_settings::{Settings, TypographySettings};
use serde_json::{Value, json};
use std::sync::OnceLock;

mod appearance;
mod autosave;
mod font_pack;
mod fonts;
mod guide;
mod layout;
mod pages;
mod shortcuts;
mod staging;
mod update;

pub(crate) use shortcuts::Bindings;

const DIALOG: &str = "preferences";
const SETTING_THEMES: [(&str, &str); 3] =
    [("chen-guang", "晨光"), ("hu-po", "琥珀"), ("mo-ye", "墨夜")];

pub(crate) struct Preferences {
    values: Settings,
    bindings: Bindings,
    draft: Option<Draft>,
    navigation: layout::Navigation,
    applied_theme: Option<ThemeConfig>,
    update: update::Updates,
    autosave: autosave::Autosave,
    guide: guide::Guide,
    pandoc: pages::Pandoc,
    staging: staging::Editor,
    font_pack: font_pack::Editor,
    typefaces: fonts::Picker,
}

struct Draft {
    values: Settings,
    baseline: Settings,
    failed_patch: Option<Value>,
    shortcuts_editor: shortcuts::Editor,
    error: Option<String>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Page {
    #[default]
    Appearance,
    Typography,
    Editor,
    Files,
    Export,
    Shortcuts,
    Authoring,
    About,
}

#[derive(Clone, PartialEq)]
struct ThemeConfig {
    mode: Option<ThemeName>,
    light: ThemeName,
    dark: ThemeName,
    size: u32,
}

impl Preferences {
    pub(crate) fn load() -> Self {
        #[cfg(test)]
        let values = Settings::default();
        #[cfg(not(test))]
        let values = noteboard_settings::load();
        Self::with_values(values)
    }

    pub(crate) fn with_values(values: Settings) -> Self {
        let bindings = Bindings::new(&values.shortcuts);
        Self {
            values,
            bindings,
            draft: None,
            navigation: layout::Navigation::default(),
            applied_theme: None,
            update: update::Updates::default(),
            autosave: autosave::Autosave::default(),
            guide: guide::Guide::default(),
            pandoc: pages::Pandoc::default(),
            staging: staging::Editor::default(),
            font_pack: font_pack::Editor::default(),
            typefaces: fonts::Picker::default(),
        }
    }

    pub(crate) fn values(&self) -> &Settings {
        &self.values
    }

    pub(crate) fn configure_updates(&mut self, restore: bool) {
        self.update = update::Updates::new(restore);
    }

    pub(crate) fn share_updates_with(&mut self, existing: &Self) {
        self.update = existing.update.clone();
    }

    pub(crate) fn update_frame(&mut self, ui: &mut Ui<'_>) {
        self.update.tick(ui, &self.values.updates.ignored_version);
    }

    pub(crate) fn update_status(&mut self, ui: &mut Ui<'_>) {
        if self.update.status(ui, &self.values.updates.ignored_version) {
            self.navigation.select(Page::About);
            if self.draft.is_none() {
                self.open(ui);
            }
        }
    }

    pub(crate) fn accept_window_settings(&mut self, values: Settings, ui: &mut Ui<'_>) {
        apply_typefaces(&self.values.typography, &values.typography, ui);
        self.bindings = Bindings::new(&values.shortcuts);
        self.values = values;
    }

    #[cfg(test)]
    pub(crate) fn set_large_file_threshold_for_test(&mut self, limit_mb: u32) {
        self.values.file.large_file_confirm_mb = limit_mb;
    }

    pub(crate) fn fonts(&self) -> FontSet {
        font_set(&self.values.typography)
    }

    pub(crate) fn open(&mut self, ui: &mut Ui<'_>) {
        self.navigation.reopen();
        self.draft = Some(Draft {
            values: self.values.clone(),
            baseline: self.values.clone(),
            failed_patch: None,
            shortcuts_editor: shortcuts::Editor::default(),
            error: None,
        });
        ui.open_dialog(DIALOG);
    }

    pub(crate) fn is_open(&self, ui: &Ui<'_>) -> bool {
        ui.is_dialog_open(DIALOG) || self.guide.is_open(ui)
    }

    pub(crate) fn open_guide(&mut self, ui: &mut Ui<'_>) {
        self.guide.open(ui);
    }

    pub(crate) fn autosave_due(
        &mut self,
        ui: &mut Ui<'_>,
        candidates: &[(u64, u64)],
    ) -> Option<u64> {
        self.autosave.due(ui, candidates)
    }

    pub(crate) fn forget_autosave(&mut self, tab: u64) {
        self.autosave.forget(tab);
    }

    pub(crate) fn sync_theme(&mut self, ui: &mut Ui<'_>, fallback: ThemeName) -> ThemeName {
        let appearance = &self.values.appearance;
        let config = ThemeConfig {
            mode: match appearance.theme_mode.as_str() {
                "system" => None,
                named => theme_from_id(named).or(Some(fallback)),
            },
            light: theme_from_id(&appearance.system_light_theme).unwrap_or(ThemeName::ChenGuang),
            dark: theme_from_id(&appearance.system_dark_theme).unwrap_or(ThemeName::MoYe),
            size: self.values.typography.ui_font_size.clamp(12, 18),
        };
        if self.applied_theme.as_ref() != Some(&config) {
            if let Some(theme) = config.mode {
                ui.set_theme(theme.theme().with_font_size(config.size as f32));
                ui.set_appearance(theme.appearance());
            } else {
                ui.set_themes(
                    config.light.theme().with_font_size(config.size as f32),
                    config.dark.theme().with_font_size(config.size as f32),
                );
                ui.set_appearance(Appearance::System);
            }
            self.applied_theme = Some(config.clone());
            ui.request_repaint();
        }
        config.mode.unwrap_or_else(|| {
            if ui.theme().background == config.dark.theme().background {
                config.dark
            } else {
                config.light
            }
        })
    }

    pub(crate) fn bindings(&self) -> &Bindings {
        &self.bindings
    }

    pub(crate) fn shortcut(&self, ui: &Ui<'_>, id: &str) -> bool {
        self.bindings.pressed(ui, id)
    }

    #[cfg(test)]
    pub(crate) fn set_bindings_for_test(&mut self, pairs: &[(&str, &[&str])]) {
        for (id, keys) in pairs {
            self.values
                .shortcuts
                .overrides
                .insert((*id).into(), keys.iter().map(|key| (*key).into()).collect());
        }
        self.bindings = Bindings::new(&self.values.shortcuts);
    }

    pub(crate) fn take_update_close_request(&mut self) -> bool {
        self.update.take_close_request()
    }

    pub(crate) fn update_restart_armed(&self) -> bool {
        self.update.restart_armed()
    }

    pub(crate) fn dismiss_for_update(&self, ui: &mut Ui<'_>) {
        if ui.is_dialog_open(DIALOG) {
            ui.close_dialog(DIALOG);
        }
    }

    pub(crate) fn cancel_update_close(&mut self) {
        self.update.cancel_close();
    }

    pub(crate) fn finish_exit(&mut self) {
        self.update
            .commit_exit(&self.values.updates.ignored_version);
    }

    pub(crate) fn exit_signal(&self) -> std::sync::Arc<std::sync::atomic::AtomicI32> {
        self.update.exit_signal()
    }

    pub(crate) fn ui(&mut self, ui: &mut Ui<'_>, theme: ThemeName) {
        self.guide.frame(ui, theme);
        let Some(draft) = self.draft.as_mut() else {
            return;
        };
        let mut close = !ui.is_dialog_open(DIALOG);
        let mut ignore = None;
        let mut export_mounted = false;
        let mut typography_mounted = false;
        let palette = theme.palette();
        let height = (ui.window_size().1 - 32.).clamp(0., 660.);
        ui.dialog(DIALOG)
            .title("NoteBoard 设置")
            .frame(layout::WIDTH, height)
            .children(|ui| {
                close |= layout::header(ui, palette, &mut self.navigation);
                ui.container(cpui::Style::row().h(1).w_fill().bg(palette.border))
                    .children(|_| {});
                let error_height = if draft.error.is_some() { 38. } else { 0. };
                layout::body(
                    ui,
                    theme,
                    &mut self.navigation,
                    (height - layout::HEADER - 3. - error_height).max(0.),
                    draft.shortcuts_editor.chunks(&self.values),
                    |ui, page, chunk, width| match page {
                        Page::Appearance => appearance::show(ui, &mut draft.values, theme, width),
                        Page::Typography => {
                            typography_mounted = true;
                            pages::typography(ui, &mut draft.values.typography, &mut self.typefaces)
                        }
                        Page::Editor => pages::editor(ui, &mut draft.values.editor),
                        Page::Files => {
                            pages::files(ui, &mut draft.values.file);
                            self.staging
                                .ui(ui, &mut draft.values.file.staging_directory);
                        }
                        Page::Export => {
                            export_mounted = true;
                            self.pandoc.ui(ui, &mut draft.values.export.pandoc_path);
                        }
                        Page::Shortcuts => draft.shortcuts_editor.ui(
                            ui,
                            chunk,
                            &mut self.values,
                            &mut self.bindings,
                        ),
                        Page::Authoring => self.guide.content(ui, theme),
                        Page::About => {
                            ignore = self.update.ui(ui, &self.values.updates.ignored_version);
                            self.font_pack.ui(ui);
                        }
                    },
                );
                if let Some(error) = &draft.error {
                    ui.row()
                        .w_fill()
                        .px(16)
                        .items_center()
                        .gap(8.)
                        .children(|ui| {
                            let danger = ui.theme().danger;
                            ui.text(error).text_color(danger);
                            if ui.button("重试").small().ghost().clicked() {
                                draft.failed_patch = None;
                            }
                        });
                }
            });
        if let Some(version) = ignore {
            match noteboard_settings::patch(json!({ "updates": { "ignoredVersion": version } })) {
                Ok(values) => {
                    apply_typefaces(&self.values.typography, &values.typography, ui);
                    self.values = values;
                }
                Err(error) => draft.error = Some(error),
            }
        }
        if (close || !ui.input().down && ui.input().text.is_empty()) && draft.changed() {
            let patch = draft.patch();
            let already_reported = draft.failed_patch.as_ref() == Some(&patch);
            if !already_reported {
                match draft.commit(&patch) {
                    Ok(values) => {
                        apply_typefaces(&self.values.typography, &values.typography, ui);
                        self.values = values.clone();
                        draft.baseline = values.clone();
                        draft.values = values;
                        draft.error = None;
                        draft.failed_patch = None;
                    }
                    Err(error) => {
                        draft.error = Some(error);
                        draft.failed_patch = Some(patch);
                    }
                }
            }
            if close && !already_reported && draft.failed_patch.is_some() {
                ui.open_dialog(DIALOG);
                close = false;
            }
        }
        if close {
            ui.close_dialog(DIALOG);
            self.draft = None;
            ui.request_repaint();
        }
        if close || !export_mounted {
            self.pandoc.leave();
        }
        if close || !typography_mounted {
            self.typefaces.leave();
        }
    }
}

impl Draft {
    fn changed(&self) -> bool {
        let (a, b) = (&self.values, &self.baseline);
        a.appearance != b.appearance
            || a.typography != b.typography
            || a.editor != b.editor
            || a.file != b.file
            || a.export.pandoc_path != b.export.pandoc_path
    }

    fn patch(&self) -> Value {
        let previous = &self.baseline;
        let mut patch = Value::Object(Default::default());
        let old = serde_json::to_value(previous).expect("settings are serializable");
        let edited = serde_json::to_value(&self.values).expect("settings are serializable");
        for section in ["appearance", "typography", "editor", "file", "export"] {
            for (key, value) in edited[section].as_object().into_iter().flatten() {
                if old[section][key] != *value {
                    patch[section][key] = value.clone();
                }
            }
        }
        if self.values.typography.mono_font_family != previous.typography.mono_font_family {
            patch["typography"]["monoFontFamilySource"] = json!("user");
        }
        if self.values.typography.mono_font_family_zh != previous.typography.mono_font_family_zh {
            patch["typography"]["monoFontFamilyZhSource"] = json!("user");
        }
        patch
    }

    fn commit(&self, patch: &Value) -> Result<Settings, String> {
        if let Some(path) = patch["file"]["stagingDirectory"].as_str() {
            staging::prepare_change(path)?;
        }
        noteboard_settings::patch(patch.clone())
    }
}

fn choice(
    ui: &mut Ui<'_>,
    label: &str,
    value: &mut String,
    options: &[(&'static str, &'static str)],
    width: f32,
) {
    layout::row(ui, label, "", |ui| {
        let mut key = options
            .iter()
            .find(|option| option.0 == value)
            .map_or(options[0].0, |option| option.0);
        if ui
            .select(&mut key, options)
            .aria_label(label)
            .w(width)
            .changed()
        {
            *value = key.into();
        }
    });
}

fn theme_from_id(theme: &str) -> Option<ThemeName> {
    match theme {
        "chen-guang" => Some(ThemeName::ChenGuang),
        "mo-ye" => Some(ThemeName::MoYe),
        "hu-po" => Some(ThemeName::HuPo),
        _ => None,
    }
}

fn apply_typefaces(before: &TypographySettings, after: &TypographySettings, ui: &mut Ui<'_>) {
    fn families(value: &TypographySettings) -> [&str; 8] {
        [
            value.ui_font_family.trim(),
            value.ui_font_family_zh.trim(),
            value.mono_font_family.trim(),
            value.mono_font_family_zh.trim(),
            value.content_font_family.trim(),
            value.content_font_family_zh.trim(),
            value.explorer_font_family.trim(),
            value.explorer_font_family_zh.trim(),
        ]
    }
    if families(before) != families(after) {
        ui.set_fonts(font_set(after));
    }
}

fn font_set(config: &TypographySettings) -> FontSet {
    let mut fonts = FontSet::default();
    fonts.ui = font_names(&config.ui_font_family, &config.ui_font_family_zh);
    fonts.mono = font_names(&config.mono_font_family, &config.mono_font_family_zh);
    // Custom(0) paints note content, Custom(1) paints explorer rows.
    fonts.add(FontStack::proportional(font_names(
        &config.content_font_family,
        &config.content_font_family_zh,
    )));
    fonts.add(FontStack::proportional(font_names(
        &config.explorer_font_family,
        &config.explorer_font_family_zh,
    )));
    fonts
}

fn font_names(primary: &str, fallback: &str) -> Vec<FontSpec> {
    [primary, fallback]
        .into_iter()
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .flat_map(font_pack::specs)
        .collect()
}

pub(crate) fn version() -> &'static str {
    static VERSION: OnceLock<String> = OnceLock::new();
    VERSION.get_or_init(|| {
        let manifest: Value = serde_json::from_str(include_str!("../../../../../package.json"))
            .expect("valid NoteBoard package manifest");
        manifest["version"]
            .as_str()
            .expect("NoteBoard version")
            .to_owned()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use cpui::{App, Context, Offscreen, Theme};

    struct Pane {
        preferences: Preferences,
        show: bool,
        title_theme: ThemeName,
        size: f32,
        save_shortcut: bool,
    }

    impl App for Pane {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            self.title_theme = self.preferences.sync_theme(ui, ThemeName::ChenGuang);
            self.size = ui.theme().font_size;
            self.save_shortcut |= self.preferences.shortcut(ui, "file.save");
            if std::mem::take(&mut self.show) {
                self.preferences.open(ui);
            }
            self.preferences.ui(ui, self.title_theme);
        }
    }

    fn mounted(width: f32, height: f32, page: Page) -> (Context, impl FnMut(&mut Context)) {
        let mut pane = Pane {
            preferences: Preferences::with_values(Settings::default()),
            show: true,
            title_theme: ThemeName::ChenGuang,
            size: 0.,
            save_shortcut: false,
        };
        pane.preferences.navigation.select(page);
        let mut target = Offscreen::new(width, height, 1.).unwrap();
        (Context::new(Theme::light()), move |ctx: &mut Context| {
            for _ in 0..3 {
                ctx.frame(&mut target, &mut pane);
            }
        })
    }

    fn click(ctx: &mut Context, frames: &mut impl FnMut(&mut Context), x: f32, y: f32) {
        ctx.input.pointer = Some((x, y));
        ctx.input.pressed = true;
        ctx.input.down = true;
        frames(ctx);
        ctx.input.down = false;
        ctx.input.released = true;
        frames(ctx);
    }

    #[test]
    fn sidebar_and_wheel_share_one_scroll_area_across_shortcut_results() {
        use cpui::accesskit::Role;
        let (mut context, mut frames) = mounted(960., 720., Page::Appearance);
        let active = |ctx: &Context, label: &str| {
            ctx.accessibility()
                .nodes
                .iter()
                .any(|(_, node)| node.label() == Some(label) && node.value() == Some("当前分区"))
        };
        let button = |ctx: &Context, label: &str| {
            ctx.accessibility()
                .nodes
                .iter()
                .find_map(|(_, node)| {
                    (node.role() == Role::Button && node.label() == Some(label))
                        .then(|| node.bounds())
                        .flatten()
                })
                .unwrap_or_else(|| panic!("missing button {label}"))
        };
        frames(&mut context);
        assert!(active(&context, "外观主题"));
        let nav = button(&context, "快捷键");
        click(
            &mut context,
            &mut frames,
            nav.x0 as f32 + 12.,
            nav.y0 as f32 + 12.,
        );
        assert!(active(&context, "快捷键"));
        context.input.pointer = Some((530., 340.));
        context.input.scroll = 340.;
        frames(&mut context);
        // Save As follows the original seven-command page boundary.
        let save_as = button(&context, "Ctrl+Shift+S");
        assert!(save_as.y0 > 80. && save_as.y1 < 690.);
        assert!(active(&context, "快捷键"));
        context.input.scroll = 50_000.;
        frames(&mut context);
        assert!(active(&context, "关于"));
        context.input.scroll = -50_000.;
        frames(&mut context);
        assert!(active(&context, "外观主题"));
    }

    #[test]
    fn compact_shortcut_search_keeps_focus_as_results_shrink() {
        let (mut context, mut frames) = mounted(460., 480., Page::Shortcuts);
        frames(&mut context);
        let search = context
            .accessibility()
            .nodes
            .into_iter()
            .find(|(_, node)| node.label() == Some("搜索快捷键"))
            .unwrap()
            .1
            .bounds()
            .unwrap();
        click(
            &mut context,
            &mut frames,
            search.x0 as f32 + 12.,
            search.y0 as f32 + 10.,
        );
        for fragment in ["search.", "replaceAll"] {
            context.input.text = fragment.into();
            frames(&mut context);
        }
        let tree = context.accessibility();
        assert!(
            tree.nodes
                .iter()
                .any(|(_, node)| node.label() == Some("搜索快捷键")
                    && node.value() == Some("search.replaceAll"))
        );
        assert!(
            tree.nodes
                .iter()
                .any(|(_, node)| node.label() == Some("Ctrl+Alt+Enter"))
        );
        assert!(
            !tree
                .nodes
                .iter()
                .any(|(_, node)| node.label() == Some("Ctrl+Alt+P"))
        );
    }

    #[test]
    fn render_preferences() {
        let Some(dir) = std::env::var_os("NOTEBOARD_PREFERENCES_RENDER_DIR") else {
            return;
        };
        let dir = std::path::PathBuf::from(dir);
        std::fs::create_dir_all(&dir).unwrap();
        for (name, theme, width, height, size) in [
            ("light", "system", 960., 720., 13),
            ("dark", "mo-ye", 960., 720., 14),
            ("narrow", "hu-po", 560., 660., 18),
        ] {
            let mut values = Settings::default();
            values.appearance.theme_mode = theme.into();
            values.typography.ui_font_size = size;
            let mut pane = Pane {
                preferences: Preferences::with_values(values),
                show: true,
                title_theme: ThemeName::ChenGuang,
                size: 0.,
                save_shortcut: false,
            };
            let mut context = Context::new(Theme::light());
            let mut target =
                Offscreen::with_fonts(width, height, 1., &pane.preferences.fonts()).unwrap();
            let mut time = std::time::Instant::now();
            for page in [
                Page::Appearance,
                Page::Typography,
                Page::Editor,
                Page::Files,
                Page::Export,
                Page::Shortcuts,
                Page::Authoring,
                Page::About,
            ] {
                pane.preferences.navigation.select(page);
                for _ in 0..4 {
                    context.input.time = Some(time);
                    time += std::time::Duration::from_millis(180);
                    context.frame(&mut target, &mut pane);
                }
                let frame = target.snapshot();
                let rgba = frame
                    .pixels
                    .iter()
                    .flat_map(|pixel| {
                        let [a, r, g, b] = pixel.to_be_bytes();
                        [r, g, b, a]
                    })
                    .collect();
                image::RgbaImage::from_raw(frame.width, frame.height, rgba)
                    .unwrap()
                    .save(dir.join(format!("{name}-{page:?}.png")))
                    .unwrap();
            }
        }
    }

    #[test]
    fn window_setting_changes_reload_fonts_only_when_a_family_changes() {
        struct Receiver {
            existing: Preferences,
            incoming: Option<Settings>,
            font_revision: u64,
        }

        impl App for Receiver {
            fn ui(&mut self, ui: &mut Ui<'_>) {
                self.font_revision = ui.font_revision();
                if let Some(settings) = self.incoming.take() {
                    self.existing.accept_window_settings(settings, ui);
                }
            }
        }

        let mut values = Settings::default();
        let mut app = Receiver {
            existing: Preferences::with_values(values.clone()),
            incoming: None,
            font_revision: 0,
        };
        let mut context = Context::new(Theme::light());
        let mut target = Offscreen::with_fonts(320., 180., 1., &app.existing.fonts()).unwrap();
        context.frame(&mut target, &mut app);
        let initial = app.font_revision;
        values.typography.content_font_size += 2;
        values.revision += 1;
        app.incoming = Some(values.clone());
        context.frame(&mut target, &mut app);
        context.frame(&mut target, &mut app);
        assert_eq!(app.font_revision, initial);

        values.typography.content_font_family = "Times New Roman".into();
        values.revision += 1;
        app.incoming = Some(values);
        assert!(context.frame(&mut target, &mut app).repaint);
        context.frame(&mut target, &mut app);
        assert_ne!(app.font_revision, initial);
    }

    #[test]
    fn mounted_preferences_apply_theme_size_and_saved_shortcut() {
        let mut values = Settings::default();
        values.appearance.theme_mode = "hu-po".into();
        values.typography.ui_font_size = 17;
        values
            .shortcuts
            .overrides
            .insert("file.save".into(), vec!["Ctrl+Alt+S".into()]);
        let mut pane = Pane {
            preferences: Preferences::with_values(values),
            show: false,
            title_theme: ThemeName::ChenGuang,
            size: 0.,
            save_shortcut: false,
        };
        let mut context = Context::new(Theme::light());
        let mut target = Offscreen::new(740., 520., 1.).unwrap();
        context
            .input
            .shortcuts
            .push(shortcuts::parse("Ctrl+S").unwrap());
        context.frame(&mut target, &mut pane);
        assert!(pane.title_theme == ThemeName::HuPo);
        assert_eq!(pane.size, 17.);
        assert!(!pane.save_shortcut);
        context
            .input
            .shortcuts
            .push(shortcuts::parse("Ctrl+Alt+S").unwrap());
        context.frame(&mut target, &mut pane);
        assert!(pane.save_shortcut);
        pane.show = true;
        context.frame(&mut target, &mut pane);
        assert!(pane.preferences.draft.is_some());
    }
}
