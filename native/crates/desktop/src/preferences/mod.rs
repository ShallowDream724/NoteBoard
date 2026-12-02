use crate::palette::ThemeName;
use cpui::{Appearance, FontSet, FontSpec, Shortcut, Ui};
use noteboard_settings::{Settings, TypographySettings};
use serde_json::{Value, json};
use std::sync::OnceLock;

mod autosave;
mod update;

const DIALOG: &str = "preferences";
const SETTING_THEMES: [(&str, &str); 3] =
    [("chen-guang", "晨光"), ("hu-po", "琥珀"), ("mo-ye", "墨夜")];
const SAVE: &str = "file.save";
const OPEN: &str = "file.open";

pub(crate) struct Preferences {
    values: Settings,
    draft: Option<Draft>,
    page: Page,
    applied_theme: Option<ThemeConfig>,
    update: update::Updates,
    autosave: autosave::Autosave,
}

struct Draft {
    values: Settings,
    save: String,
    open: String,
    error: Option<String>,
}

#[derive(Clone, Copy, PartialEq)]
enum Page {
    Appearance,
    Files,
    Shortcuts,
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
        Self {
            values,
            draft: None,
            page: Page::Appearance,
            applied_theme: None,
            update: update::Updates::default(),
            autosave: autosave::Autosave::default(),
        }
    }

    pub(crate) fn values(&self) -> &Settings {
        &self.values
    }

    #[cfg(test)]
    pub(crate) fn set_large_file_threshold_for_test(&mut self, limit_mb: u32) {
        self.values.file.large_file_confirm_mb = limit_mb;
    }

    pub(crate) fn fonts(&self) -> FontSet {
        let config = &self.values.typography;
        let mut fonts = FontSet::default();
        fonts.ui = font_names(&config.ui_font_family, &config.ui_font_family_zh);
        fonts.mono = font_names(&config.mono_font_family, &config.mono_font_family_zh);
        fonts
    }

    pub(crate) fn open(&mut self, ui: &mut Ui<'_>) {
        self.draft = Some(Draft {
            values: self.values.clone(),
            save: binding(&self.values, SAVE, "Ctrl+S"),
            open: binding(&self.values, OPEN, "Ctrl+O"),
            error: None,
        });
        ui.open_dialog(DIALOG);
    }

    pub(crate) fn is_open(&self, ui: &Ui<'_>) -> bool {
        ui.is_dialog_open(DIALOG)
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

    pub(crate) fn shortcut(&self, ui: &Ui<'_>, id: &str, fallback: Shortcut) -> bool {
        match self.values.shortcuts.overrides.get(id) {
            None => ui.shortcut_pressed(fallback),
            Some(bindings) => bindings
                .iter()
                .filter_map(|key| shortcut(key))
                .any(|key| ui.shortcut_pressed(key)),
        }
    }

    pub(crate) fn take_update_close_request(&mut self) -> bool {
        self.update.take_close_request()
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

    pub(crate) fn ui(&mut self, ui: &mut Ui<'_>) {
        self.update.poll();
        let Some(draft) = self.draft.as_mut() else {
            return;
        };
        if !ui.is_dialog_open(DIALOG) {
            self.draft = None;
            return;
        }
        let mut save = false;
        let mut close = false;
        let mut ignore = None;
        ui.dialog(DIALOG).title("设置").children(|ui| {
            ui.row().gap(7.).children(|ui| {
                for (page, label) in [
                    (Page::Appearance, "外观"),
                    (Page::Files, "编辑与文件"),
                    (Page::Shortcuts, "快捷键"),
                    (Page::About, "关于"),
                ] {
                    if ui.button(label).outline().clicked() {
                        self.page = page;
                    }
                }
            });
            ui.column().gap(10.).children(|ui| match self.page {
                Page::Appearance => appearance_ui(ui, &mut draft.values),
                Page::Files => file_ui(ui, &mut draft.values),
                Page::Shortcuts => {
                    field(ui, "打开文件", &mut draft.open, "Ctrl+O");
                    field(ui, "保存文件", &mut draft.save, "Ctrl+S");
                    ui.text("留空恢复默认组合键。").muted();
                }
                Page::About => {
                    ignore = self
                        .update
                        .ui(ui, version(), &self.values.updates.ignored_version);
                }
            });
            if let Some(error) = &draft.error {
                let danger = ui.theme().danger;
                ui.text(error).text_color(danger);
            }
            ui.row().gap(8.).children(|ui| {
                close = ui.button("取消").ghost().clicked();
                save = ui.button("应用").primary().clicked();
            });
        });
        if let Some(version) = ignore {
            match noteboard_settings::patch(json!({ "updates": { "ignoredVersion": version } })) {
                Ok(values) => self.values = values,
                Err(error) => draft.error = Some(error),
            }
        }
        if save {
            match draft.commit(&self.values) {
                Ok(values) => {
                    self.values = values;
                    close = true;
                }
                Err(error) => draft.error = Some(error),
            }
        }
        if close {
            ui.close_dialog(DIALOG);
            self.draft = None;
            ui.request_repaint();
        }
    }
}

impl Draft {
    fn commit(&self, previous: &Settings) -> Result<Settings, String> {
        let mut patch = Value::Object(Default::default());
        let old = serde_json::to_value(previous).map_err(|error| error.to_string())?;
        let edited = serde_json::to_value(&self.values).map_err(|error| error.to_string())?;
        for section in ["appearance", "typography", "editor", "file"] {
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
        for (id, default, input) in [(OPEN, "Ctrl+O", &self.open), (SAVE, "Ctrl+S", &self.save)] {
            let input = input.trim();
            if binding(previous, id, default) == input {
                continue;
            }
            if !input.is_empty() && shortcut(input).is_none() {
                return Err(format!("无法识别快捷键 {input}。"));
            }
            patch["shortcuts"]["overrides"][id] = if input.is_empty() {
                Value::Null
            } else {
                json!([input])
            };
        }
        if patch.as_object().is_some_and(|fields| fields.is_empty()) {
            return Ok(previous.clone());
        }
        noteboard_settings::patch(patch)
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
    let typography: &mut TypographySettings = &mut settings.typography;
    ui.row().items_center().gap(12.).children(|ui| {
        ui.text("界面字号").w(102.);
        ui.slider(&mut typography.ui_font_size, 12..=18).w(195.);
        ui.text(format_args!("{}", typography.ui_font_size));
    });
    field(ui, "界面字体", &mut typography.ui_font_family, "系统默认");
    field(
        ui,
        "界面中文字体",
        &mut typography.ui_font_family_zh,
        "系统默认",
    );
    field(ui, "源码字体", &mut typography.mono_font_family, "系统默认");
    field(
        ui,
        "源码中文字体",
        &mut typography.mono_font_family_zh,
        "系统默认",
    );
    ui.text("字体在下次启动时生效。").muted();
}

fn file_ui(ui: &mut Ui<'_>, settings: &mut Settings) {
    let file = &mut settings.file;
    ui.checkbox(&mut file.restore_session, "启动时恢复上次会话");
    ui.checkbox(&mut settings.editor.soft_wrap, "源码自动换行");
    ui.checkbox(&mut file.auto_save_markdown, "自动保存笔记");
    ui.checkbox(&mut file.auto_save_other, "自动保存其他文本");
    ui.checkbox(&mut file.force_manual_save, "只在手动保存时写入文件");
    ui.row().items_center().gap(12.).children(|ui| {
        ui.text("大文件确认阈值");
        ui.slider(&mut file.large_file_confirm_mb, 1..=100).w(175.);
        ui.text(format_args!("{} MB", file.large_file_confirm_mb));
    });
}

fn choice(
    ui: &mut Ui<'_>,
    label: &str,
    value: &mut String,
    options: &[(&'static str, &'static str)],
) {
    ui.row().items_center().gap(12.).children(|ui| {
        ui.text(label).w(102.);
        let mut key = options
            .iter()
            .find(|option| option.0 == value)
            .map_or(options[0].0, |option| option.0);
        if ui.select(&mut key, options).w(195.).changed() {
            *value = key.into();
        }
    });
}

fn field(ui: &mut Ui<'_>, label: &str, value: &mut String, placeholder: &str) {
    ui.row().items_center().gap(12.).children(|ui| {
        ui.text(label).w(102.);
        ui.text_input(value)
            .aria_label(label)
            .max_length(128)
            .placeholder(placeholder)
            .w(290.);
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

fn binding(settings: &Settings, id: &str, default: &str) -> String {
    settings.shortcuts.overrides.get(id).map_or_else(
        || default.to_owned(),
        |keys| keys.first().cloned().unwrap_or_else(|| "已停用".into()),
    )
}

fn shortcut(key: &str) -> Option<Shortcut> {
    let normalized = key
        .replace('+', "-")
        .replace("ArrowLeft", "left")
        .replace("ArrowRight", "right")
        .replace("ArrowUp", "up")
        .replace("ArrowDown", "down");
    Shortcut::parse(&normalized)
}

fn font_names(primary: &str, fallback: &str) -> Vec<FontSpec> {
    [primary, fallback]
        .into_iter()
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .map(|name| FontSpec::Name(name.to_owned()))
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
            self.save_shortcut |= self.preferences.shortcut(ui, SAVE, Shortcut::command('s'));
            if std::mem::take(&mut self.show) {
                self.preferences.open(ui);
            }
            self.preferences.ui(ui);
        }
    }

    #[test]
    fn mounted_preferences_apply_theme_size_and_saved_shortcut() {
        let mut values = Settings::default();
        values.appearance.theme_mode = "hu-po".into();
        values.typography.ui_font_size = 17;
        values
            .shortcuts
            .overrides
            .insert(SAVE.into(), vec!["Ctrl+Alt+S".into()]);
        let mut pane = Pane {
            preferences: Preferences::with_values(values),
            show: false,
            title_theme: ThemeName::ChenGuang,
            size: 0.,
            save_shortcut: false,
        };
        let mut context = Context::new(Theme::light());
        let mut target = Offscreen::new(740., 520., 1.).unwrap();
        context.input.shortcuts.push(shortcut("Ctrl+S").unwrap());
        context.frame(&mut target, &mut pane);
        assert!(pane.title_theme == ThemeName::HuPo);
        assert_eq!(pane.size, 17.);
        assert!(!pane.save_shortcut);
        context
            .input
            .shortcuts
            .push(shortcut("Ctrl+Alt+S").unwrap());
        context.frame(&mut target, &mut pane);
        assert!(pane.save_shortcut);
        pane.show = true;
        context.frame(&mut target, &mut pane);
        assert!(pane.preferences.draft.is_some());
    }
}
