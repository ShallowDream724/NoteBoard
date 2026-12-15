use std::{
    collections::BTreeMap,
    sync::{Arc, OnceLock},
};

use super::layout;
use cpui::{IconName, Input, Key, KeyCode, Shortcut, Style, Ui};
use noteboard_settings::{
    Settings, ShortcutSettings,
    shortcuts::{self, Definition},
};
#[cfg(not(test))]
use serde_json::json;

const FILES: &[&str] = &[
    "workspace.quickOpen",
    "workspace.commandPalette",
    "window.new",
    "file.open",
    "file.openFolder",
    "file.save",
    "file.saveAs",
    "file.export",
    "file.print",
    "tab.close",
    "layout.explorer",
    "layout.outline",
    "search.find",
    "search.replace",
    "search.replaceAll",
];
const EXPLORER: &[&str] = &[
    "explorer.rename",
    "explorer.copyFiles",
    "explorer.cutFiles",
    "explorer.pasteFiles",
];
const EDITOR: &[&str] = &[
    "edit.undo",
    "edit.redo",
    "markdown.mode",
    "markdown.link",
    "markdown.bold",
    "markdown.italic",
    "markdown.underline",
    "markdown.strike",
    "markdown.highlight",
    "markdown.clearStyles",
    "markdown.heading0",
    "markdown.heading1",
    "markdown.heading2",
    "markdown.heading3",
    "markdown.heading4",
    "markdown.heading5",
    "markdown.heading6",
    "markdown.codeBlock",
    "markdown.bulletList",
    "markdown.orderedList",
    "markdown.taskList",
    "markdown.rule",
    "json.format",
    "json.minify",
    "json.validate",
];

fn registered(id: &str) -> bool {
    (cfg!(windows) || !matches!(id, "file.export" | "file.print"))
        && (FILES.contains(&id)
            || EXPLORER.contains(&id)
            || EDITOR.contains(&id)
            || crate::source::supports_shortcut(id))
}

type Map = BTreeMap<String, Vec<Shortcut>>;

#[derive(Clone, Default)]
pub(crate) struct Bindings(Arc<Map>);

impl Bindings {
    pub fn new(settings: &ShortcutSettings) -> Self {
        Self(Arc::new(
            settings
                .overrides
                .iter()
                .map(|(id, keys)| {
                    (
                        id.clone(),
                        keys.iter().filter_map(|key| parse(key)).collect(),
                    )
                })
                .collect(),
        ))
    }

    pub(crate) fn keys(&self, id: &str) -> &[Shortcut] {
        static DEFAULTS: OnceLock<Map> = OnceLock::new();
        let defaults = DEFAULTS.get_or_init(|| {
            shortcuts::definitions()
                .iter()
                .map(|definition| {
                    (
                        definition.id.clone(),
                        definition
                            .defaults
                            .iter()
                            .filter_map(|key| parse(key))
                            .collect(),
                    )
                })
                .collect()
        });
        self.0
            .get(id)
            .or_else(|| defaults.get(id))
            .map_or(&[], Vec::as_slice)
    }

    pub(crate) fn first(&self, id: &str) -> Option<Shortcut> {
        self.keys(id).first().copied()
    }

    pub(crate) fn pressed(&self, ui: &Ui<'_>, id: &str) -> bool {
        ui.input().preedit.is_empty()
            && self.keys(id).iter().any(|&key| {
                ui.shortcut_pressed(key)
                    || bare_function(key).is_some_and(|key| ui.key_pressed(key))
            })
    }

    pub(crate) fn matches(&self, input: &Input, id: &str) -> bool {
        input.preedit.is_empty() && self.matches_keys(&input.shortcuts, &input.keys, id)
    }

    pub(crate) fn matches_keys(&self, shortcuts: &[Shortcut], keys: &[Key], id: &str) -> bool {
        self.keys(id).iter().any(|&key| {
            shortcuts.contains(&key) || bare_function(key).is_some_and(|key| keys.contains(&key))
        })
    }
}

fn bare_function(shortcut: Shortcut) -> Option<Key> {
    if shortcut.mods != Default::default() {
        return None;
    }
    match shortcut.key {
        KeyCode::Named(
            key @ (Key::F1
            | Key::F2
            | Key::F3
            | Key::F4
            | Key::F5
            | Key::F6
            | Key::F7
            | Key::F8
            | Key::F9
            | Key::F10
            | Key::F11
            | Key::F12),
        ) => Some(key),
        _ => None,
    }
}

pub(super) fn parse(key: &str) -> Option<Shortcut> {
    let key = shortcuts::normalize_binding(key).ok()?.replace('+', "-");
    let key = key
        .replace("ArrowLeft", "left")
        .replace("ArrowRight", "right")
        .replace("ArrowUp", "up")
        .replace("ArrowDown", "down");
    Shortcut::parse(&key)
}

fn captured(key: Shortcut) -> Option<String> {
    if key.mods.cmd {
        return None;
    }
    let mut text = String::new();
    for (held, prefix) in [
        (key.mods.ctrl, "Ctrl+"),
        (key.mods.shift, "Shift+"),
        (key.mods.alt, "Alt+"),
    ] {
        if held {
            text.push_str(prefix);
        }
    }
    let suffix = match key.key {
        KeyCode::Named(Key::Left) => "ArrowLeft".to_owned(),
        KeyCode::Named(Key::Right) => "ArrowRight".to_owned(),
        KeyCode::Named(Key::Up) => "ArrowUp".to_owned(),
        KeyCode::Named(Key::Down) => "ArrowDown".to_owned(),
        KeyCode::Named(Key::Escape) => "Escape".to_owned(),
        _ => Shortcut::new(key.key).to_string(),
    };
    text.push_str(&suffix);
    (!matches!(text.as_str(), "Enter" | "Space" | "Tab" | "Escape")).then_some(text)
}

const PAGE_SIZE: usize = 7;
type Changes = BTreeMap<String, Option<Vec<String>>>;
struct Change {
    overrides: Changes,
    close_editor: bool,
}

#[derive(Default)]
pub(super) struct Editor {
    query: String,
    page: usize,
    manual: Option<String>,
    focus_manual: bool,
    close_editor: bool,
    editing: bool,
    feedback: Option<(String, bool)>,
}

impl Editor {
    pub fn ui(&mut self, ui: &mut Ui<'_>, current: &mut Settings, bindings: &mut Bindings) {
        let changes = ui.column().w_fill().gap(8).children(|ui| {
            let reset = self.search_bar(ui, &current.shortcuts);
            self.editing = false;
            let change = self.results(ui, &current.shortcuts).or(reset);
            if !self.editing
                && let Some((text, true)) = &self.feedback
            {
                let danger = ui.theme().danger;
                ui.text(text).text_sm().text_color(danger).w_fill();
            }
            change
        });
        if let Some(changes) = changes {
            match save(current, changes.overrides) {
                Ok(()) => {
                    *bindings = Bindings::new(&current.shortcuts);
                    self.feedback = Some(("已保存快捷键".to_owned(), false));
                    self.manual = None;
                    self.close_editor = changes.close_editor;
                }
                Err(error) => self.feedback = Some((error, true)),
            }
            ui.request_repaint();
        }
    }

    fn search_bar(&mut self, ui: &mut Ui<'_>, settings: &ShortcutSettings) -> Option<Change> {
        let mut query = self.query.clone();
        let reset = ui.row().items_center().gap(10).w_fill().children(|ui| {
            ui.text_input(&mut query)
                .placeholder("搜索命令、适用范围或组合键")
                .aria_label("搜索快捷键")
                .small()
                .w_fill();
            ui.button("恢复全部默认")
                .small()
                .ghost()
                .disabled(settings.overrides.is_empty())
                .clicked()
        });
        if query != self.query {
            self.query = query;
            self.page = 0;
            self.feedback = None;
        }
        reset.then(|| Change {
            overrides: settings
                .overrides
                .keys()
                .cloned()
                .map(|id| (id, None))
                .collect(),
            close_editor: false,
        })
    }

    fn results(&mut self, ui: &mut Ui<'_>, settings: &ShortcutSettings) -> Option<Change> {
        let matches: Vec<_> = shortcuts::definitions()
            .iter()
            .filter(|item| registered(&item.id) && search(item, settings, &self.query))
            .collect();
        self.pager(ui, matches.len());
        if matches.is_empty() {
            layout::hint(ui, "找不到匹配的命令，试试命令名称或组合键。");
            return None;
        }
        let mut changes = None;
        ui.column().w_fill().gap(0).children(|ui| {
            for definition in matches.iter().skip(self.page * PAGE_SIZE).take(PAGE_SIZE) {
                layout::divider(ui);
                ui.key(&definition.id, |ui| {
                    if let Some(change) = self.row(ui, definition, settings) {
                        changes = Some(change);
                    }
                });
            }
        });
        changes
    }

    fn pager(&mut self, ui: &mut Ui<'_>, total: usize) {
        let pages = total.div_ceil(PAGE_SIZE).max(1);
        self.page = self.page.min(pages - 1);
        ui.row().w_fill().gap(8).items_center().children(|ui| {
            ui.text(format!("{total} 条命令")).text_sm().muted();
            if let Some((text, false)) = &self.feedback {
                ui.text(text).text_sm().muted();
            }
            ui.spacer();
            if pages > 1 {
                if ui
                    .button("上一页")
                    .icon(IconName::ChevronLeft)
                    .icon_only()
                    .small()
                    .ghost()
                    .tooltip("上一页")
                    .disabled(self.page == 0)
                    .clicked()
                {
                    self.page -= 1;
                }
                ui.text(format!("{} / {pages}", self.page + 1))
                    .muted()
                    .text_sm();
                if ui
                    .button("下一页")
                    .icon(IconName::ChevronRight)
                    .icon_only()
                    .small()
                    .ghost()
                    .tooltip("下一页")
                    .disabled(self.page + 1 >= pages)
                    .clicked()
                {
                    self.page += 1;
                }
            }
        });
    }

    fn row(
        &mut self,
        ui: &mut Ui<'_>,
        definition: &Definition,
        settings: &ShortcutSettings,
    ) -> Option<Change> {
        let id = &definition.id;
        let existing = settings.overrides.get(id);
        let keys = existing.unwrap_or(&definition.defaults);
        let width = layout::content_width(ui);
        let size = ui.theme().font_size;
        let narrow = width < size * 27.;
        let row = if narrow {
            Style::column().gap(6)
        } else {
            Style::row().items_center().gap(12)
        };
        let mut operation = None;
        ui.container(row.w_fill().py(8)).children(|ui| {
            let label = ui.column().gap(3);
            let label = if narrow {
                label.w_fill()
            } else {
                label.w((width * 0.34).min(14. * size))
            };
            label.children(|ui| {
                ui.text(&definition.label).w_fill();
                ui.text(scope(definition)).text_sm().muted();
            });
            let controls = ui.row().items_center().gap(5).flex_wrap().w_fill();
            let controls = if narrow {
                controls
            } else {
                controls.justify_end()
            };
            controls.children(|ui| {
                if keys.is_empty() {
                    ui.text("已停用").text_sm().muted();
                }
                for (index, binding) in keys.iter().enumerate() {
                    ui.key(index, |ui| {
                        if let Some(change) = self.edit(ui, definition, keys, index, binding) {
                            operation = Some((Some(change), true));
                        }
                    });
                }
                if keys.len() < 4
                    && let Some(change) = self.edit(ui, definition, keys, keys.len(), "添加组合键")
                {
                    operation = Some((Some(change), true));
                }
                if !keys.is_empty()
                    && ui
                        .button("停用")
                        .small()
                        .ghost()
                        .tooltip(format!("停用{}的所有组合键", definition.label))
                        .clicked()
                {
                    operation = Some((Some(vec![]), false));
                }
                if existing.is_some() && ui.button("恢复默认").small().ghost().clicked() {
                    operation = Some((None, false));
                }
            });
        });
        operation.map(|(change, close_editor)| Change {
            overrides: BTreeMap::from([(id.clone(), change)]),
            close_editor,
        })
    }

    fn edit(
        &mut self,
        ui: &mut Ui<'_>,
        definition: &Definition,
        keys: &[String],
        index: usize,
        label: &str,
    ) -> Option<Vec<String>> {
        let button = ui.button(label).small();
        let anchor = if index == keys.len() {
            let add = button
                .icon(IconName::Plus)
                .ghost()
                .tooltip(format!("为{}添加组合键", definition.label));
            if keys.is_empty() {
                add
            } else {
                add.icon_only()
            }
        } else {
            button
                .outline()
                .tooltip(format!("编辑{}的组合键", definition.label))
        }
        .response();
        let opened = anchor.clicked();
        if opened {
            self.manual = None;
            self.feedback = None;
            self.close_editor = false;
        }
        ui.popover(&anchor)
            .w(290.0)
            .children(|ui| {
                if std::mem::take(&mut self.close_editor) {
                    ui.close_popover();
                    return None;
                }
                self.editing = true;
                let mut submitted = None;
                let mut remove = false;
                let mut close = false;
                ui.column().w_fill().gap(10).children(|ui| {
                    ui.text(&definition.label).font_semibold().w_fill();
                    if let Some(manual) = &mut self.manual {
                        let input = ui
                            .text_input(manual)
                            .aria_label("手动输入组合键")
                            .placeholder("Ctrl+Shift+K")
                            .w_fill()
                            .small()
                            .response();
                        if std::mem::take(&mut self.focus_manual) {
                            ui.focus(&input);
                        }
                        if input.submitted() && ui.input().preedit.is_empty() {
                            submitted = Some(manual.clone());
                        }
                    } else {
                        layout::hint(ui, "按下新组合键即可保存，按 Esc 取消。");
                        if !opened && ui.input().preedit.is_empty() {
                            let combination = ui.input().shortcuts.last().copied();
                            if combination == Some(Shortcut::new(Key::Tab)) {
                                close = true;
                            } else {
                                submitted = combination.and_then(captured);
                            }
                        }
                    }
                    if let Some((error, true)) = &self.feedback {
                        let danger = ui.theme().danger;
                        ui.text(error).text_sm().text_color(danger).w_fill();
                    }
                    ui.row()
                        .w_fill()
                        .items_center()
                        .flex_wrap()
                        .gap(5)
                        .children(|ui| {
                            if let Some(manual) = &self.manual {
                                if ui.button("确认组合键").primary().small().clicked() {
                                    submitted = Some(manual.clone());
                                }
                            } else if ui.button("手动输入").small().outline().clicked() {
                                self.manual = Some(String::new());
                                self.focus_manual = true;
                                self.feedback = None;
                            }
                            if index < keys.len() {
                                remove = ui.button("移除组合键").small().ghost().clicked();
                            }
                            close |= ui.button("取消").small().ghost().clicked();
                        });
                });
                if close {
                    self.manual = None;
                    self.feedback = None;
                    ui.close_popover();
                    return None;
                }
                let mut updated = keys.to_vec();
                if remove {
                    updated.remove(index);
                    return Some(updated);
                }
                let result = submitted.map(|text| {
                    let normalized = shortcuts::normalize_binding(&text)?;
                    if parse(&normalized).is_none() {
                        return Err("当前窗口无法识别这个按键");
                    }
                    Ok(normalized)
                })?;
                match result {
                    Ok(normalized) if index < keys.len() => updated[index] = normalized,
                    Ok(normalized) => updated.push(normalized),
                    Err(error) => {
                        self.feedback = Some((error.to_owned(), true));
                        ui.request_repaint();
                        return None;
                    }
                }
                Some(updated)
            })
            .flatten()
    }
}

fn scope(definition: &Definition) -> &'static str {
    let contexts = &definition.contexts;
    if contexts.iter().any(|context| context == "app") {
        "全局"
    } else if contexts.iter().any(|context| context == "search") {
        "查找替换"
    } else if definition.id.starts_with("explorer.") {
        "文件树"
    } else if contexts.iter().any(|context| context == "markdown") {
        "笔记和源码"
    } else {
        "源码"
    }
}

fn search(definition: &Definition, settings: &ShortcutSettings, query: &str) -> bool {
    let keys = settings
        .overrides
        .get(&definition.id)
        .unwrap_or(&definition.defaults);
    let metadata = format!(
        "{} {} {} {} {}",
        definition.id,
        definition.label,
        definition.group,
        scope(definition),
        keys.join(" ")
    )
    .to_lowercase();
    query
        .split_whitespace()
        .all(|term| metadata.contains(&term.to_lowercase()))
}

fn save(current: &mut Settings, changes: Changes) -> Result<(), String> {
    // Win32 and the legacy host share leaf patches. A reset deletes the leaf,
    // while an empty array intentionally suppresses every default alias.
    #[cfg(not(test))]
    let updated = noteboard_settings::patch(json!({ "shortcuts": { "overrides": changes } }))?;
    #[cfg(test)]
    let updated = {
        let mut next = current.clone();
        for (id, keys) in changes {
            if let Some(keys) = keys {
                next.shortcuts.overrides.insert(id, keys);
            } else {
                next.shortcuts.overrides.remove(&id);
            }
        }
        shortcuts::validate_overrides(&next.shortcuts.overrides)?;
        next
    };
    current.shortcuts = updated.shortcuts;
    current.revision = updated.revision;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use cpui::{App, Context, Offscreen, Theme};

    #[derive(Default)]
    struct Panel {
        settings: Settings,
        bindings: Bindings,
        editor: Editor,
        opened: bool,
        visible: bool,
    }

    impl App for Panel {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            if !self.opened {
                self.opened = true;
                ui.open_dialog("shortcut-settings-test");
            }
            ui.dialog("shortcut-settings-test")
                .title("快捷键")
                .children(|ui| {
                    self.editor.ui(ui, &mut self.settings, &mut self.bindings);
                });
            self.visible = ui.is_dialog_open("shortcut-settings-test");
        }
    }

    #[test]
    fn shortcut_editor_preserves_other_aliases_and_keeps_settings_open_on_cancel() {
        use cpui::accesskit::Role;
        let mut app = Panel::default();
        app.editor.query = "search.replaceall".into();
        let mut context = Context::new(Theme::light());
        let mut target = Offscreen::new(950.0, 710.0, 1.0).unwrap();
        for _ in 0..3 {
            context.frame(&mut target, &mut app);
        }
        let click =
            |label: &str, context: &mut Context, target: &mut Offscreen, app: &mut Panel| {
                let access = context.accessibility();
                let rect = access
                    .nodes
                    .iter()
                    .find_map(|(_, node)| {
                        (node.role() == Role::Button && node.label() == Some(label))
                            .then(|| node.bounds())
                            .flatten()
                    })
                    .unwrap_or_else(|| panic!("missing {label}"));
                context.input.pointer = Some((
                    ((rect.x0 + rect.x1) * 0.5) as f32,
                    ((rect.y0 + rect.y1) * 0.5) as f32,
                ));
                context.input.pressed = true;
                context.input.down = true;
                context.frame(target, app);
                context.input.down = false;
                context.input.released = true;
                context.frame(target, app);
                context.frame(target, app);
            };
        click("Ctrl+Alt+Enter", &mut context, &mut target, &mut app);
        context.input.preedit = "中".into();
        context.input.shortcuts.push(Shortcut::command(Key::F7));
        context.frame(&mut target, &mut app);
        assert!(app.settings.shortcuts.overrides.is_empty());
        context.input.preedit.clear();
        context.input.shortcuts.push(Shortcut::command(Key::F7));
        context.frame(&mut target, &mut app);
        assert_eq!(
            app.settings.shortcuts.overrides["search.replaceAll"],
            ["Ctrl+F7", "Ctrl+Enter", "Alt+Enter"]
        );

        click("Ctrl+F7", &mut context, &mut target, &mut app);
        context.input.keys.push(Key::Escape);
        context.frame(&mut target, &mut app);
        assert!(app.visible);
        click("停用", &mut context, &mut target, &mut app);
        assert!(app.settings.shortcuts.overrides["search.replaceAll"].is_empty());
        click("恢复默认", &mut context, &mut target, &mut app);
        assert!(
            !app.settings
                .shortcuts
                .overrides
                .contains_key("search.replaceAll")
        );
    }
}
