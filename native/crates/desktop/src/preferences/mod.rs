use crate::palette::ThemeName;
use cpui::{Appearance, FontSet, FontSpec, FontStack, Ui};
use noteboard_settings::{Settings, TypographySettings};
use serde_json::{Value, json};
use std::sync::OnceLock;

mod autosave;
mod font_pack;
mod fonts;
mod guide;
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
    page: Page,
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

#[derive(Clone, Copy, PartialEq)]
enum Page {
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

    fn with_values(values: Settings) -> Self {
        let bindings = Bindings::new(&values.shortcuts);
        Self {
            values,
            bindings,
            draft: None,
            page: Page::Appearance,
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
            self.page = Page::About;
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
        let body_height = (ui.window_size().1 - 140.).clamp(110., 465.);
        ui.dialog(DIALOG).title("NoteBoard 设置").children(|ui| {
            ui.row().gap(10.).children(|ui| {
                ui.scroll().w(105.).h(body_height).children(|ui| {
                    ui.column().w_fill().gap(4.).children(|ui| {
                        for (group, entries) in [
                            (
                                "外观",
                                &[
                                    (Page::Appearance, "外观主题"),
                                    (Page::Typography, "排版与字体"),
                                ][..],
                            ),
                            (
                                "工作方式",
                                &[
                                    (Page::Editor, "编辑器"),
                                    (Page::Shortcuts, "快捷键"),
                                    (Page::Files, "文件与保存"),
                                    (Page::Export, "导出"),
                                ][..],
                            ),
                            (
                                "应用",
                                &[(Page::Authoring, "AI 编写指南"), (Page::About, "关于")][..],
                            ),
                        ] {
                            ui.text(group).text_size(11).muted();
                            for &(page, label) in entries {
                                let button = ui.button(label).w_fill().small();
                                if (if self.page == page {
                                    button.outline()
                                } else {
                                    button.ghost()
                                })
                                .clicked()
                                {
                                    self.page = page;
                                }
                            }
                        }
                    });
                });
                ui.key(self.page as u8, |ui| {
                    ui.scroll().w_fill().h(body_height).children(|ui| {
                        ui.column().w_fill().gap(8.).children(|ui| match self.page {
                            Page::Appearance => appearance_ui(ui, &mut draft.values),
                            Page::Typography => {
                                pages::typography(ui, &mut draft.values.typography, &mut self.typefaces)
                            }
                            Page::Editor => pages::editor(ui, &mut draft.values.editor),
                            Page::Files => {
                                pages::files(ui, &mut draft.values.file);
                                self.staging
                                    .ui(ui, &mut draft.values.file.staging_directory);
                            }
                            Page::Export => {
                                self.pandoc.ui(ui, &mut draft.values.export.pandoc_path)
                            }
                            Page::Shortcuts => {
                                draft
                                    .shortcuts_editor
                                    .ui(ui, &mut self.values, &mut self.bindings)
                            }
                            Page::Authoring => self.guide.content(ui, theme),
                            Page::About => {
                                ignore = self.update.ui(
                                    ui,
                                    &self.values.updates.ignored_version,
                                );
                                self.font_pack.ui(ui);
                            }
                        });
                    })
                });
            });
            ui.row().w_fill().items_center().gap(8.).children(|ui| {
                if let Some(error) = &draft.error {
                    let danger = ui.theme().danger;
                    ui.text(error).text_color(danger);
                    if ui.button("重试").small().ghost().clicked() {
                        draft.failed_patch = None;
                    }
                }
                ui.spacer();
                close |= ui.button("关闭").ghost().clicked();
            });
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
        if close || self.page != Page::Export {
            self.pandoc.leave();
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

fn appearance_ui(ui: &mut Ui<'_>, settings: &mut Settings) {
    let mode = &mut settings.appearance.theme_mode;
    let themes = [
        ("system", "跟随系统"),
        SETTING_THEMES[0],
        SETTING_THEMES[1],
        SETTING_THEMES[2],
    ];
    choice(ui, "主题", mode, &themes);
    if mode == "system" {
        choice(
            ui,
            "系统浅色时",
            &mut settings.appearance.system_light_theme,
            &SETTING_THEMES,
        );
        choice(
            ui,
            "系统深色时",
            &mut settings.appearance.system_dark_theme,
            &SETTING_THEMES,
        );
    }
}

fn choice(
    ui: &mut Ui<'_>,
    label: &str,
    value: &mut String,
    options: &[(&'static str, &'static str)],
) {
    ui.row().items_center().gap(12.).children(|ui| {
        ui.text(label).w(88.);
        let mut key = options
            .iter()
            .find(|option| option.0 == value)
            .map_or(options[0].0, |option| option.0);
        if ui.select(&mut key, options).w(144.).changed() {
            *value = key.into();
        }
    });
}

fn field(ui: &mut Ui<'_>, label: &str, value: &mut String, placeholder: &str) {
    ui.row().items_center().gap(12.).children(|ui| {
        ui.text(label).w(88.);
        ui.text_input(value)
            .aria_label(label)
            .max_length(32767)
            .placeholder(placeholder)
            .w_fill();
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

fn version() -> &'static str {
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
